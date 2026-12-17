//! The daemon's link to the broker its supervisor runs (`daemon.broker: on`):
//! it reads the supervisor's broker record ONCE, at its start, connects an
//! async-nats client with the record's token, and builds the angzarr NATS
//! transport over it with ctxloom's own stream and prefix names (angzarr is
//! a library ctxloom initialises: it reads no address, file or environment
//! of its own).
//!
//! The supervisor keeps the broker on one address and token for its whole
//! life, so the client's own reconnect recovers a restarted broker with no
//! re-reading. Nothing is published or subscribed, and no stream is made:
//! until angzarr's catch-up from the store lands, the stream would be
//! subscribers' history. With the switch off, or no record, there is no link
//! and the daemon is as it was.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use angzarr_bus_nats::{NatsTransport, Settings};
use ctxloom_compose::daemon::files::DaemonFiles;

/// ctxloom's JetStream stream on the broker: its own name, so another
/// angzarr application on one broker cannot collide with it.
pub(crate) const STREAM: &str = "CTXLOOM";

/// ctxloom's subject prefix: every event is under `ctxloom.>`.
pub(crate) const PREFIX: &str = "ctxloom";

/// The daemon's client of its broker, and the transport built over it.
pub(crate) struct BrokerConnection {
    client: async_nats::Client,
    transport: NatsTransport,
    url: String,
    /// Seconds since the epoch of the first connection; zero until then.
    since: Arc<AtomicI64>,
}

impl BrokerConnection {
    /// The transport angzarr is handed when the App is built.
    #[cfg(test)]
    pub(crate) fn transport(&self) -> &NatsTransport {
        &self.transport
    }
}

impl daemon_api::BrokerLinks for BrokerConnection {
    fn link(&self) -> Option<daemon_proto::v1::BrokerLink> {
        let since = self.since.load(Ordering::SeqCst);
        Some(daemon_proto::v1::BrokerLink {
            url: self.url.clone(),
            connected: self.client.connection_state() == async_nats::connection::State::Connected,
            since: (since != 0).then(|| {
                angzarr_embedded::Timestamp {
                    seconds: since,
                    nanos: 0,
                }
                .into()
            }),
            // What the transport was built with, so status says what a
            // publish would use.
            stream: self.transport.settings().stream.clone(),
            prefix: self.transport.settings().prefix.clone(),
        })
    }
}

/// The link of a home whose switch is `on`: none when it is off or the
/// supervisor has written no record. The connection is made without waiting
/// for the broker (the client keeps trying), so a broker that is not there,
/// or does not take the token, is a link that is not connected, never a
/// failed start.
pub(crate) async fn connect(files: &DaemonFiles, on: bool) -> Option<Arc<BrokerConnection>> {
    if !on {
        return None;
    }
    let record = files.broker_record()?;
    let since = Arc::new(AtomicI64::new(0));
    let noted = Arc::clone(&since);
    let client = async_nats::ConnectOptions::with_token(record.token)
        .retry_on_initial_connect()
        .event_callback(move |event| {
            let noted = Arc::clone(&noted);
            async move {
                if matches!(event, async_nats::Event::Connected) {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |at| i64::try_from(at.as_secs()).unwrap_or(0));
                    // The first connection's time stands.
                    let _ = noted.compare_exchange(0, now, Ordering::SeqCst, Ordering::SeqCst);
                }
            }
        })
        .connect(record.url.as_str())
        .await
        .ok()?;
    let transport = NatsTransport::new(
        client.clone(),
        Settings {
            stream: STREAM.to_string(),
            prefix: PREFIX.to_string(),
            ..Settings::default()
        },
        Arc::new(crate::app_codec::app_codec()),
    );
    Some(Arc::new(BrokerConnection {
        client,
        transport,
        url: record.url,
        since,
    }))
}

#[cfg(test)]
#[path = "broker_link.test.rs"]
mod tests;
