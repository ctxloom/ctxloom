//! The line a process holds to the daemon: ONE runtime and ONE pinned TLS
//! channel per (endpoint, certificate), reused by every call the process
//! makes (a hook's health probe, each of its facts, its context call, its
//! ack).
//!
//! Without it each call built a runtime and a thread of its own and dialed a
//! fresh channel, so a hook that flushed a hold paid a TLS handshake per
//! record. A channel lives on the runtime that dialed it, so the runtime is
//! the line's, kept for the process; a caller's future may be driven on any
//! runtime (a channel is polled from wherever it is awaited), and
//! [`HookLine::block_on`] drives it on the line's own.
//!
//! A dropped connection is not the line's to repair: tonic's channel
//! reconnects on the next call. That is the one re-dial a drop costs. A dial
//! that FAILS is never cached, so the next call dials again; a certificate
//! that differs from the cached one is a different channel.

use std::future::Future;
use std::sync::OnceLock;
use std::time::Duration;

use local_record::PublicCert;
use tokio::runtime::{Builder, Runtime};
use tonic::transport::Channel;

/// The most channels a line keeps: a hook speaks to one daemon, a longer
/// lived process to a few across restarts. The oldest is dropped past it.
const KEPT: usize = 4;

/// Dials one channel: the endpoint URL, the certificate pinned, the bound on
/// the connection. Its error is said as text.
type Dialer = Box<
    dyn Fn(
            String,
            PublicCert,
            Duration,
        ) -> std::pin::Pin<Box<dyn Future<Output = Result<Channel, String>> + Send>>
        + Send
        + Sync,
>;

/// A channel kept, and what it was dialed for.
struct Dialed {
    endpoint: String,
    cert: PublicCert,
    channel: Channel,
}

/// A process's runtime and its channels to the daemon.
pub struct HookLine {
    runtime: Runtime,
    kept: tokio::sync::Mutex<Vec<Dialed>>,
    dial: Dialer,
}

impl HookLine {
    /// The process's own line, made on first use: its runtime is one worker
    /// thread.
    pub fn process() -> &'static HookLine {
        static LINE: OnceLock<HookLine> = OnceLock::new();
        LINE.get_or_init(|| HookLine::dialing(Box::new(pinned)))
    }

    /// A line that dials with `dial`.
    fn dialing(dial: Dialer) -> HookLine {
        HookLine {
            runtime: Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("hook-line")
                .enable_time()
                .enable_io()
                .build()
                .expect("a one-worker runtime builds"),
            kept: tokio::sync::Mutex::new(Vec::new()),
            dial,
        }
    }

    /// The channel to `endpoint` pinning `cert` alone, dialed once and then
    /// shared; a dial is bounded by `within`.
    pub async fn channel(
        &self,
        endpoint: &str,
        cert: &PublicCert,
        within: Duration,
    ) -> Result<Channel, String> {
        // Held across the dial: callers racing for the first channel dial
        // once, and the others take the one dialed.
        let mut kept = self.kept.lock().await;
        if let Some(found) = kept
            .iter()
            .find(|d| d.endpoint == endpoint && d.cert == *cert)
        {
            return Ok(found.channel.clone());
        }
        let channel = (self.dial)(endpoint.to_string(), cert.clone(), within).await?;
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push(Dialed {
            endpoint: endpoint.to_string(),
            cert: cert.clone(),
            channel: channel.clone(),
        });
        Ok(channel)
    }

    /// `future`, driven to its end on the line's runtime. Not callable from
    /// inside a runtime's thread (as any blocking wait is not); callers that
    /// may be there use a thread of their own.
    pub fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.runtime.handle().block_on(future)
    }
}

/// The line's dial: `local_dial`'s pinned channel.
fn pinned(
    endpoint: String,
    cert: PublicCert,
    within: Duration,
) -> std::pin::Pin<Box<dyn Future<Output = Result<Channel, String>> + Send>> {
    Box::pin(async move {
        local_dial::pinned_channel(&endpoint, &cert, within, local_record::Keepalive::default())
            .await
            .map_err(|e| e.to_string())
    })
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
