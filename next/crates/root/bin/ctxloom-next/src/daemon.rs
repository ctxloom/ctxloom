//! The daemon, for now only this: it connects to the bus, says "serving, protocol 1" there and at a health check, goes on
//! serving when it has nothing to do, and ends cleanly when it is told to. No store, no events.
//!
//! - On the bus it answers a request on [`HELLO`] with [`serving_text`]. [inferred] The subject is this crate's choice.
//! - It is a local TLS server (`local-serve`): a loopback port of the system's choosing, a certificate of its own, a key
//!   of its own. Where it is, the certificate and the key are in its record (`Places::daemon_record`), written for its
//!   owner alone once it serves. The standard `grpc.health.v1` service is beside whatever else it serves, open to a caller
//!   with no key and reporting nothing but "serving".
//! - A bus that is away does not end the daemon: its client goes on trying, and the health check says serving.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bearer_token::Token;
use file_system::Fs;
use futures::StreamExt;
use local_record::Record;
use local_serve::{DigestVerifier, LocalServer};
use local_tls::CertNames;
use seat_bus::{client_options, endpoint_in, os_entropy, KeyFile, Keys};
use seat_host::Places;
use seat_ports::{Moment, PersonKeeper, PROTOCOL};
use tokio::signal::unix::{signal, SignalKind};

use crate::error::{boxed, Failure, NextError};
use crate::keeper::InterimKeeper;
use crate::seams::Seams;

/// The subject on which the daemon answers that it serves.
pub const HELLO: &str = "ctxloom.daemon.hello";

/// The moment at which the daemon is bound and has not yet said where: a scenario holds it here to keep a daemon from serving.
pub const STARTING: Moment = Moment::new("daemon-starting");

/// The moment at which the daemon has written its record: it serves.
pub const SERVING: Moment = Moment::new("daemon-serving");

/// How long a certificate of the daemon holds. [inferred] A year: the daemon makes a new one at each start.
const CERT_LIFETIME: Duration = Duration::from_secs(366 * 24 * 60 * 60);

/// How long the calls that are open are given to end when the daemon is told to end.
const GRACE: Duration = Duration::from_secs(5);

/// What the daemon says: that it serves, and the protocol it speaks.
pub fn serving_text() -> String {
    format!("serving, protocol {PROTOCOL}")
}

/// How often a daemon whose bus has not been started yet looks for its address.
const LOOK_FOR_BUS: Duration = Duration::from_millis(250);

/// The address of the bus once the supervisor has written it.
async fn bus_address(fs: &dyn Fs, places: &Places) -> String {
    loop {
        if let Some(url) = endpoint_in(fs, &places.bus_dir()) {
            return url;
        }
        tokio::time::sleep(LOOK_FOR_BUS).await;
    }
}

/// Answers every request on [`HELLO`] until the client is closed.
async fn answer_hello(client: async_nats::Client) -> Result<(), Failure> {
    let failed = |e: &dyn std::fmt::Display| {
        boxed(NextError::DaemonFailed {
            why: format!("the bus: {e}"),
        })
    };
    let mut asked = client.subscribe(HELLO).await.map_err(|e| failed(&e))?;
    while let Some(message) = asked.next().await {
        if let Some(reply) = message.reply {
            let _ = client.publish(reply, serving_text().into()).await;
        }
    }
    Ok(())
}

/// Serves the daemon's calls on a loopback port of the system's choosing, and writes where, which certificate and which
/// key to the daemon's record, for its owner alone.
async fn serve_local(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    person: Arc<dyn PersonKeeper>,
) -> Result<LocalServer, Failure> {
    let failed = |why: String| boxed(NextError::DaemonFailed { why });
    // A certificate's window is the real time's: whoever dials checks it against the clock of the machine, whatever clock
    // the program runs on.
    let identity = local_tls::mint(
        &CertNames::dialing(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        SystemTime::now(),
        CERT_LIFETIME,
    )
    .map_err(|e| failed(e.to_string()))?;
    let cert = identity.public().clone();
    let entropy = os_entropy(Arc::clone(fs))().map_err(|e| failed(format!("its key: {e}")))?;
    let key = Token::from_bytes(entropy);
    // Every call but the health check passes the key's gate (local-serve's one gate) before a service sees it, so a
    // service added here checks no key of its own. The person's service is the one added: the agent's has a door of its own
    // under the run's key, and no call of the one is in the other.
    let server = LocalServer::builder(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        identity,
        DigestVerifier::new(key.digest()),
    )
    .add_service(door_grpc::person_door(person))
    .serve()
    .await
    .map_err(|e| failed(e.to_string()))?;
    seams.moments.reached(STARTING);
    let endpoint = local_record::parse_endpoint(&format!("https://{}", server.local_addr()))
        .map_err(|e| failed(e.to_string()))?;
    let record = Record {
        pid: std::process::id(),
        endpoint,
        cert,
        bearer: key,
        extra: (),
    };
    // Written whole or not at all: whoever waits for the file finds a record that reads.
    let record = bearer_token::Zeroizing::new(record.encode());
    places
        .write_private(fs.as_ref(), &places.daemon_record(), &record)
        .map_err(boxed)?;
    Ok(server)
}

/// Serves until told to end by a signal, and ends cleanly.
pub async fn serve(fs: Arc<dyn Fs>, places: &Places, seams: &Seams) -> Result<(), Failure> {
    let signals = |e: std::io::Error| {
        boxed(NextError::DaemonFailed {
            why: format!("the signals: {e}"),
        })
    };
    let mut term = signal(SignalKind::terminate()).map_err(signals)?;
    let mut int = signal(SignalKind::interrupt()).map_err(signals)?;
    let person = Arc::new(InterimKeeper::new(Arc::clone(&fs), places.root()));
    let server = serve_local(&fs, places, seams, person).await?;
    seams.moments.reached(SERVING);
    let keys = KeyFile::new(Arc::clone(&fs), &places.bus_key());
    let work = async {
        let url = bus_address(fs.as_ref(), places).await;
        let key: Token = keys.shared().map_err(boxed)?;
        // Connects in the background and goes on trying: a bus that is away is not the end of the daemon.
        let client = client_options(&key).connect(&url).await.map_err(|e| {
            boxed(NextError::DaemonFailed {
                why: format!("the bus: {e}"),
            })
        })?;
        answer_hello(client).await
    };
    let outcome = tokio::select! {
        result = work => result,
        _ = term.recv() => Ok(()),
        _ = int.recv() => Ok(()),
    };
    // The record goes first: nobody is told of a daemon that is ending.
    let _ = fs.remove_file(&places.daemon_record());
    server
        .stop_within(GRACE)
        .await
        .map_err(|e| boxed(NextError::DaemonFailed { why: e.to_string() }))?;
    outcome
}
