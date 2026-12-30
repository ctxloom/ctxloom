//! The bytes of one connection carried over the chunks of an `Attach` call, the same on both ends: the end that is called and the end
//! that calls each hold a [`Carrying`], put the [`Carrying::near`] side under HTTP/2 (a client of it on the daemon, a server on the
//! runner), send [`Carrying::outbound`] as their stream and feed what the other sends to [`Carrying::start`]. Nothing here knows what
//! the bytes are.

use futures::{Stream, StreamExt as _};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_stream::wrappers::ReceiverStream;
use tonic::Status;

use crate::wire::Chunk;

/// The most that one chunk holds. [inferred]
pub const CHUNK: usize = 64 * 1024;

/// How many chunks wait to be sent before the connection's writer waits: the bound that keeps a slow peer from filling the memory. [inferred]
const DEPTH: usize = 8;

/// One carried connection: its two tasks end with it, and stop with it when it is dropped.
pub struct Carrying {
    reader: JoinHandle<()>,
    writer: Option<JoinHandle<()>>,
    far_write: Option<tokio::io::WriteHalf<DuplexStream>>,
    ended: watch::Receiver<bool>,
}

impl Carrying {
    /// A connection: the side that HTTP/2 uses, the stream to send to the other end, and the carrier itself. What the other end sends
    /// is given to [`Carrying::start`] when it is there.
    pub fn open() -> (DuplexStream, ReceiverStream<Chunk>, Carrying) {
        let (near, far) = tokio::io::duplex(2 * CHUNK);
        let (mut far_read, far_write) = tokio::io::split(far);
        let (out, outbound) = mpsc::channel::<Chunk>(DEPTH);
        let (done, ended) = watch::channel(false);
        let reader = tokio::spawn(async move {
            let mut buffer = vec![0_u8; CHUNK];
            loop {
                tokio::select! {
                    () = out.closed() => break,
                    read = far_read.read(&mut buffer) => match read {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let chunk = Chunk { data: buffer[..n].to_vec() };
                            if out.send(chunk).await.is_err() {
                                break;
                            }
                        }
                    },
                }
            }
            let _ = done.send(true);
        });
        (
            near,
            ReceiverStream::new(outbound),
            Carrying {
                reader,
                writer: None,
                far_write: Some(far_write),
                ended,
            },
        )
    }

    /// What the other end sends, written into the connection in the order it came. When it ends or breaks the connection reads its end.
    pub fn start<S>(&mut self, inbound: S)
    where
        S: Stream<Item = Result<Chunk, Status>> + Send + Unpin + 'static,
    {
        let Some(mut far_write) = self.far_write.take() else {
            return;
        };
        self.writer = Some(tokio::spawn(async move {
            let mut inbound = inbound;
            while let Some(Ok(chunk)) = inbound.next().await {
                if far_write.write_all(&chunk.data).await.is_err() {
                    break;
                }
            }
            let _ = far_write.shutdown().await;
        }));
    }

    /// A future that is ready once the connection's sending side has ended: the peer closed, or the call that carries it was dropped.
    /// It owns what it needs, so it outlives the carrier.
    pub fn ended(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let mut ended = self.ended.clone();
        async move {
            let _ = ended.wait_for(|over| *over).await;
        }
    }
}

impl Drop for Carrying {
    fn drop(&mut self) {
        self.reader.abort();
        if let Some(writer) = &self.writer {
            writer.abort();
        }
    }
}
