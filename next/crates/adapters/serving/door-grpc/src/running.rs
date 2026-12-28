use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bearer_token::{Token, Zeroizing};
use door_proto::agent::v1::agent_door_server::AgentDoorServer;
use file_system::{Fs, Perms};
use local_record::{PublicCert, Record};
use local_serve::{DigestVerifier, Limits, LocalServer};
use local_tls::CertNames;
use os::Mode;
use worker_ports::{DoorAddress, DoorKeeper};

use crate::door::Door;
use crate::error::DoorGrpcError;

/// How long one call may take, an ask waiting for an answer included. A call that goes on longer is
/// cut, and the client repeats it under its call id. [inferred]
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// How long the door's certificate holds: far past any run's life, since the door is one run's. [inferred]
pub const CERT_LIFETIME: Duration = Duration::from_secs(366 * 24 * 60 * 60);

/// What a door is opened with. The entropy is a secret: it is the key.
#[derive(Clone)]
pub struct DoorSetup {
    /// 32 bytes from the program's own source of randomness; they make the run's key.
    pub entropy: [u8; 32],
    /// The moment from the program's clock: the certificate's window begins before it.
    pub now: SystemTime,
    pub request_timeout: Duration,
}

impl DoorSetup {
    pub fn new(entropy: [u8; 32], now: SystemTime) -> Self {
        Self {
            entropy,
            now,
            request_timeout: REQUEST_TIMEOUT,
        }
    }
}

impl std::fmt::Debug for DoorSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DoorSetup")
            .field("entropy", &"<redacted>")
            .field("now", &self.now)
            .field("request_timeout", &self.request_timeout)
            .finish()
    }
}

/// One run's door, serving. Dropping it stops it at once, calls and all.
pub struct RunningDoor {
    server: LocalServer,
    token: Token,
    cert: PublicCert,
}

/// Opens one run's door on a loopback port the system gives: a certificate of its own, the key
/// from `setup.entropy`, and `keeper` to answer what the runner cannot answer alone.
pub async fn open(
    keeper: Arc<dyn DoorKeeper>,
    setup: DoorSetup,
) -> Result<RunningDoor, DoorGrpcError> {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let identity = local_tls::mint(&CertNames::dialing(loopback), setup.now, CERT_LIFETIME)
        .map_err(|e| DoorGrpcError::CannotMint {
            ext_err_txt: e.to_string(),
        })?;
    let cert = identity.public().clone();
    let token = Token::from_bytes(setup.entropy);
    let limits = Limits {
        request_timeout: setup.request_timeout,
        ..Limits::default()
    };
    // The gate is local-serve's: it reads the header on every method before a service sees the call.
    // Do not check the key in a service: one gate, one answer.
    // Server reflection (the standard) is not registered; see the crate's docs.
    let server = LocalServer::builder(
        SocketAddr::new(loopback, 0),
        identity,
        DigestVerifier::new(token.digest()),
    )
    .limits(limits)
    .add_service(
        AgentDoorServer::new(Door::new(keeper))
            .max_decoding_message_size(door_proto::MAX_MESSAGE)
            .max_encoding_message_size(door_proto::MAX_MESSAGE),
    )
    .serve()
    .await
    .map_err(|e| DoorGrpcError::CannotServe {
        ext_err_txt: e.to_string(),
    })?;
    Ok(RunningDoor {
        server,
        token,
        cert,
    })
}

impl RunningDoor {
    /// Where the door is, and its key as text (a secret: it is in no `Debug`).
    pub fn address(&self) -> DoorAddress {
        DoorAddress::new(
            format!("https://{}", self.server.local_addr()),
            self.token.to_text().as_str(),
        )
    }

    /// The record that tells a client where the door is, which certificate to trust and the key to
    /// show: the bytes of the file whose path the agent is given. A secret, wiped when dropped.
    pub fn record(&self) -> Zeroizing<Vec<u8>> {
        let endpoint =
            local_record::parse_endpoint(&format!("https://{}", self.server.local_addr()))
                .expect("the address a server is bound to is a loopback endpoint");
        Zeroizing::new(
            Record {
                pid: std::process::id(),
                endpoint,
                cert: self.cert.clone(),
                bearer: self.token.clone(),
                extra: (),
            }
            .encode(),
        )
    }

    /// Writes [`RunningDoor::record`] to `path`, for its owner alone.
    pub fn write_record(&self, fs: &dyn Fs, path: &Path) -> Result<(), DoorGrpcError> {
        fs.write_atomic(path, &self.record(), Perms::Exact(Mode::PRIVATE_FILE))
            .map_err(|e| DoorGrpcError::CannotWriteRecord {
                path: path.display().to_string(),
                ext_err_txt: e.to_string(),
            })
    }

    /// Stops accepting at once, gives the calls open `grace`, and ends the rest.
    pub async fn stop_within(self, grace: Duration) -> Result<(), DoorGrpcError> {
        self.server
            .stop_within(grace)
            .await
            .map_err(|e| DoorGrpcError::CannotStop {
                ext_err_txt: e.to_string(),
            })
    }
}

impl std::fmt::Debug for RunningDoor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunningDoor")
            .field("addr", &self.server.local_addr())
            .field("key", &"<redacted>")
            .finish()
    }
}
