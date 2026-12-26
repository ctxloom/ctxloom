//! The daemon, for now only this: it connects to the bus, says "serving, protocol 1" there and at a health check, goes on
//! serving when it has nothing to do, and ends cleanly when it is told to. No store, no events.
//!
//! - On the bus it answers a request on [`HELLO`] with [`serving_text`]. [inferred] The subject is this crate's choice.
//! - At a health check: the standard `grpc.health.v1` service, on a loopback port it writes to the health address file.
//!   [inferred] Plain, not TLS: the TLS identity of the family (`local-tls`) would bring a new outside library
//!   (rcgen) into this workspace, which is for the owner to decide; the check reports nothing but "serving".
//! - A bus that is away does not end the daemon: its client goes on trying, and the health check says serving.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bearer_token::Token;
use file_system::{Fs, Perms};
use futures::StreamExt;
use seat_bus::{client_options, endpoint_in, KeyFile, Keys};
use seat_ports::PROTOCOL;
use tokio::signal::unix::{signal, SignalKind};
use tokio_stream::wrappers::TcpListenerStream;

use crate::supervise::Places;

/// The subject on which the daemon answers that it serves.
pub const HELLO: &str = "ctxloom.daemon.hello";

/// What the daemon says: that it serves, and the protocol it speaks.
pub fn serving_text() -> String {
    format!("serving, protocol {PROTOCOL}")
}

/// How often a daemon whose bus has not been started yet looks for its address.
const LOOK_FOR_BUS: Duration = Duration::from_millis(250);

/// The address of the bus once the supervisor has written it.
async fn bus_address(fs: &dyn Fs, dir: &Path) -> String {
    loop {
        if let Some(url) = endpoint_in(fs, dir) {
            return url;
        }
        tokio::time::sleep(LOOK_FOR_BUS).await;
    }
}

/// Answers every request on [`HELLO`] until the client is closed.
async fn answer_hello(client: async_nats::Client) -> Result<(), String> {
    let mut asked = client
        .subscribe(HELLO)
        .await
        .map_err(|e| format!("the bus: {e}"))?;
    while let Some(message) = asked.next().await {
        if let Some(reply) = message.reply {
            let _ = client.publish(reply, serving_text().into()).await;
        }
    }
    Ok(())
}

/// Serves the health check on a loopback port of the system's choosing, and writes where.
async fn serve_health(
    fs: &dyn Fs,
    places: &Places,
    ended: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<tokio::task::JoinHandle<Result<(), tonic::transport::Error>>, String> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| format!("the health check: {e}"))?;
    let addr: SocketAddr = listener
        .local_addr()
        .map_err(|e| format!("the health check: {e}"))?;
    let (reporter, service) = tonic_health::server::health_reporter();
    // The one service of the standard: the canonical "is it up" probe; no service of our own beside it.
    reporter
        .set_service_status("", tonic_health::ServingStatus::Serving)
        .await;
    let path = places.health_addr();
    if let Some(dir) = path.parent() {
        fs.create_dir_all(dir, os::Mode::from_bits(0o700))
            .map_err(|e| format!("the health address: {e}"))?;
    }
    fs.write_atomic(
        &path,
        addr.to_string().as_bytes(),
        Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .map_err(|e| format!("the health address: {e}"))?;
    Ok(tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(service)
            .serve_with_incoming_shutdown(TcpListenerStream::new(listener), ended),
    ))
}

/// Serves until told to end by a signal, and ends cleanly.
pub async fn serve(fs: Arc<dyn Fs>, data: &Path) -> Result<(), String> {
    let places = Places::new(data);
    let mut term = signal(SignalKind::terminate()).map_err(|e| format!("the signals: {e}"))?;
    let mut int = signal(SignalKind::interrupt()).map_err(|e| format!("the signals: {e}"))?;
    let (end, ended) = tokio::sync::oneshot::channel::<()>();
    let health = serve_health(fs.as_ref(), &places, async {
        let _ = ended.await;
    })
    .await?;
    let keys = KeyFile::new(Arc::clone(&fs), &places.bus_key());
    let work = async {
        let url = bus_address(fs.as_ref(), &places.bus_dir()).await;
        let key: Token = keys.shared().map_err(|e| e.to_string())?;
        // Connects in the background and goes on trying: a bus that is away is not the end of the daemon.
        let client = client_options(&key)
            .connect(&url)
            .await
            .map_err(|e| format!("the bus: {e}"))?;
        answer_hello(client).await
    };
    tokio::select! {
        result = work => result?,
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
    let _ = end.send(());
    let _ = health.await;
    let _ = fs.remove_file(&places.health_addr());
    Ok(())
}
