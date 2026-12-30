//! The runners that are attached: each opened one `Attach` call at the door, and what runs inside it is an HTTP/2 connection in which the
//! RUNNER is the server. The daemon is its client: [`Attached::runner`] gives the channel of a worker's runner, by which angzarr's own
//! generated client reaches the coordinator that the runner serves. Which worker it is the key's, never the call's.
//!
//! - *A second attachment of the same worker replaces the first*, which ends (a runner that was started again, or that found its
//!   connection cut and made another).
//! - *A cut attachment leaves nothing*: the entry goes with its connection (unless another has replaced it), and a call on its channel
//!   fails as one that did not arrive.
//! - *One channel for each worker*: a call held by one runner holds nobody else's.

use std::collections::BTreeMap;
use std::future::{ready, Ready};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::StreamExt as _;
use hyper_util::rt::TokioIo;
use runner_wire::wire::Chunk;
use runner_wire::Carrying;
use tokio::io::DuplexStream;
use tonic::codegen::{Context, Poll, Service};
use tonic::transport::{Channel, Endpoint, Uri};

/// What the daemon holds of the runners that are attached, by worker.
#[derive(Clone)]
pub struct Attached {
    held: Arc<Mutex<BTreeMap<String, Entry>>>,
    count: Arc<AtomicU64>,
    changes: Arc<tokio::sync::watch::Sender<u64>>,
    /// Told the name of a runner that has gone, once its attachment is no more.
    on_detach: Arc<std::sync::OnceLock<Detached>>,
}

/// What is done when a runner has gone.
pub type Detached = Arc<dyn Fn(&str) + Send + Sync>;

struct Entry {
    /// The root of the run's stream whose runner this is: what a command of the daemon names.
    root: Vec<u8>,
    /// Which attachment this is, so that the end of an old one does not remove its successor.
    number: u64,
    channel: Channel,
    _carrying: Carrying,
}

impl Default for Attached {
    fn default() -> Attached {
        Attached {
            held: Arc::default(),
            count: Arc::default(),
            changes: Arc::new(tokio::sync::watch::channel(0).0),
            on_detach: Arc::default(),
        }
    }
}

impl Attached {
    pub fn new() -> Attached {
        Attached::default()
    }

    /// Returns the number of the attachment of `worker` once there is one numbered `after` or later (numbers grow; the first is 1). For a
    /// test that must not poll for a runner that attaches.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn attachment_after(&self, worker: &str, after: u64) -> u64 {
        let mut changes = self.changes.subscribe();
        loop {
            let number = self
                .held()
                .get(worker)
                .map(|entry| entry.number)
                .filter(|number| *number >= after);
            if let Some(number) = number {
                return number;
            }
            if changes.changed().await.is_err() {
                return 0;
            }
        }
    }

    /// What is done when a runner has gone: set once.
    pub fn on_detach(&self, then: Detached) {
        let _ = self.on_detach.set(then);
    }

    /// The channel to the runner that serves the run whose stream has `root`, if it is attached now.
    pub fn runner_of_run(&self, root: &[u8]) -> Option<Channel> {
        self.held()
            .values()
            .find(|entry| entry.root == root)
            .map(|entry| entry.channel.clone())
    }

    /// Returns once `worker` has no attachment. For a test that must not poll for a runner that goes.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn until_gone(&self, worker: &str) {
        let mut changes = self.changes.subscribe();
        loop {
            if self.held().get(worker).is_none() {
                return;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// The number of `worker`'s attachment now, if it has one.
    pub fn attachment(&self, worker: &str) -> Option<u64> {
        self.held().get(worker).map(|entry| entry.number)
    }

    /// The channel to the runner of `worker`, if one is attached now.
    pub fn runner(&self, worker: &str) -> Option<Channel> {
        self.held().get(worker).map(|entry| entry.channel.clone())
    }

    fn held(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Entry>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `worker`'s runner is attached by `inbound`; the answer is the stream to send back. An earlier attachment of the worker ends.
    pub(crate) fn attach<S>(
        &self,
        worker: &str,
        run: &str,
        inbound: S,
    ) -> impl futures::Stream<Item = Result<Chunk, tonic::Status>> + Send + 'static
    where
        S: futures::Stream<Item = Result<Chunk, tonic::Status>> + Send + Unpin + 'static,
    {
        let (near, outbound, mut carrying) = Carrying::open();
        carrying.start(inbound);
        let ended = carrying.ended();
        let channel = Endpoint::from_static("http://attached.runner")
            .connect_with_connector_lazy(Once(Arc::new(Mutex::new(Some(near)))));
        let number = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut held = self.held();
            // The old entry is dropped here: its carrying stops, and the old runner's call ends.
            held.insert(
                worker.to_owned(),
                Entry {
                    root: worker_rules::run_root(run).to_vec(),
                    number,
                    channel,
                    _carrying: carrying,
                },
            );
        }
        self.changes.send_modify(|n| *n += 1);
        let me = self.clone();
        let worker = worker.to_owned();
        tokio::spawn(async move {
            ended.await;
            let mut held = me.held();
            if held.get(&worker).is_some_and(|e| e.number == number) {
                held.remove(&worker);
                drop(held);
                me.changes.send_modify(|n| *n += 1);
                if let Some(then) = me.on_detach.get() {
                    then(&worker);
                }
            }
        });
        outbound.map(Ok)
    }
}

/// The connection, once: HTTP/2 over it is made the first time the channel is used, and a second connection is not to be had. A channel
/// whose connection broke fails its calls, and the runner attaches again.
#[derive(Clone)]
struct Once(Arc<Mutex<Option<DuplexStream>>>);

impl Service<Uri> for Once {
    type Response = TokioIo<DuplexStream>;
    type Error = std::io::Error;
    type Future = Ready<Result<TokioIo<DuplexStream>, std::io::Error>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Uri) -> Self::Future {
        let taken = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        ready(
            taken
                .map(TokioIo::new)
                .ok_or_else(|| std::io::Error::other("the attachment is over")),
        )
    }
}
