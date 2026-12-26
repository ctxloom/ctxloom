//! The user daemon's discovery file (daemon design D18, D27, slice 2 T12,
//! S5): where the one daemon of a user serves, so a client and a hook find
//! it, pin it and present the user bearer. It lives under the ctxloom HOME
//! (`<home>/.ctxloom/daemon/`), never under `XDG_RUNTIME_DIR`, so a test's
//! temporary home never reaches the developer's daemon. Its mode is 0600 in
//! the 0700 daemon directory (on Windows, the profile's inherited ACL, M8):
//! it holds the USER bearer, so what it keeps out is other users. Every
//! process of the user can read it (the separation model: one principal).
//!
//! The file is a [`local_record::Record`] (JSON, written by `local-instance`)
//! whose extra fields are the binary's stamp and the home the daemon serves
//! ([`DaemonExtra`]). A daemon older than that wrote it as one
//! `ctxloom.v1.Discovery` in protobuf's binary encoding
//! (`proto/ctxloom/daemon/discovery/v1/discovery.proto`); [`Discovery::load`] still reads that
//! shape, so a daemon already running when its client is upgraded is found.
//! [`Discovery::decode`] answers `None` for anything it cannot read (the
//! daemon is then treated as absent); [`Discovery::load`] says why: a
//! protobuf file's `format` is a tidemark version, so one newer than this
//! build reads is a typed [`DiscoveryError::Version`], never a silent
//! absence.

use std::fmt;
use std::sync::OnceLock;

use prost::Message;
use tidemark::{MigrateError, Registry, Version};
use tidemark_prost::Decoders;

use local_record::{parse_endpoint, EndpointError, Fields, PublicCert, Record, RecordExtra};

use engine_ports::Token;

/// The daemon's directory under the ctxloom home.
pub const DAEMON_DIR: &str = "daemon";

/// The single-instance lock: whoever holds it serves, one daemon per OS
/// account (D18; the platform's file lock).
pub const DAEMON_LOCK_FILE: &str = "daemon.lock";

/// The discovery file the serving daemon writes, 0600.
pub const DISCOVERY_FILE: &str = "daemon.discovery";

/// The file's own format (`Discovery.format`).
pub const DISCOVERY_FORMAT: Version = 1;

/// How long the daemon's own certificate is valid (D27: about a month), from
/// the moment it is minted; it is minted again at each daemon start.
pub const DAEMON_CERT_LIFETIME_SECONDS: i64 = 30 * 86_400;

/// Why bytes hold no discovery.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DiscoveryError {
    /// The file's format is a version this build does not read:
    /// `TooNew` (a newer daemon wrote it) or `TooOld` (unstamped, or
    /// before the oldest this build carries up).
    Version(MigrateError),
    /// Not a discovery at all: not the message, an endpoint that is not
    /// one, a garbled certificate or bearer, no stamp, no home.
    Unreadable,
}

/// What the daemon's record carries beside the transport's own fields.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DaemonExtra {
    /// The binary's full versionator stamp (M3), never the package version.
    pub stamp: String,
    /// The ctxloom home the daemon serves: a client on another is refused.
    pub home: String,
}

impl RecordExtra for DaemonExtra {
    fn to_fields(&self) -> Fields {
        Fields::from([
            ("stamp".to_string(), self.stamp.clone()),
            ("home".to_string(), self.home.clone()),
        ])
    }

    fn from_fields(fields: &Fields) -> Option<DaemonExtra> {
        let named = |key: &str| fields.get(key).filter(|v| !v.is_empty()).cloned();
        Some(DaemonExtra {
            stamp: named("stamp")?,
            home: named("home")?,
        })
    }
}

/// What a serving daemon advertises. Its `Debug` withholds the bearer.
#[derive(Clone, PartialEq, Eq)]
pub struct Discovery {
    /// The binary's full versionator stamp (M3), never the package version.
    pub stamp: String,
    /// The daemon's process id.
    pub pid: u32,
    /// Its listener, `https://<host>:<port>`.
    pub endpoint: String,
    /// The certificate the listener presents: a client's sole trust root.
    pub cert: PublicCert,
    /// The user bearer (T12), minted at the daemon's start.
    pub bearer: Token,
    /// The ctxloom home the daemon serves: a client on another is refused.
    pub home: String,
}

impl Discovery {
    /// The record this discovery is: the daemon's own endpoint as a
    /// [`local_record::Dial`], or why it is none.
    pub fn to_record(&self) -> Result<Record<DaemonExtra>, EndpointError> {
        Ok(Record {
            pid: self.pid,
            endpoint: parse_endpoint(&self.endpoint)?,
            cert: self.cert.clone(),
            bearer: self.bearer.clone(),
            extra: DaemonExtra {
                stamp: self.stamp.clone(),
                home: self.home.clone(),
            },
        })
    }

    /// The discovery a record is.
    pub fn from_record(record: Record<DaemonExtra>) -> Discovery {
        Discovery {
            stamp: record.extra.stamp,
            pid: record.pid,
            endpoint: record.endpoint.url(),
            cert: record.cert,
            bearer: record.bearer,
            home: record.extra.home,
        }
    }

    /// The discovery `bytes` hold; `None` when they hold none (not a record,
    /// not the older message, another format, an endpoint that is not one, an
    /// empty or garbled certificate, a bearer that is not 64 hex, no stamp,
    /// no home).
    pub fn decode(bytes: &[u8]) -> Option<Discovery> {
        Discovery::load(bytes).ok()
    }

    /// The discovery `bytes` hold, or why they hold none.
    pub fn load(bytes: &[u8]) -> Result<Discovery, DiscoveryError> {
        // An empty file is no message at all, not an unstamped one.
        if bytes.is_empty() {
            return Err(DiscoveryError::Unreadable);
        }
        match Record::<DaemonExtra>::decode(bytes) {
            Some(record) => Ok(Discovery::from_record(record)),
            None => Discovery::load_protobuf(bytes),
        }
    }

    /// The upcaster: the older daemon's file, one `ctxloom.v1.Discovery`.
    fn load_protobuf(bytes: &[u8]) -> Result<Discovery, DiscoveryError> {
        // The format is a field of the message itself: read it first, then
        // let the registry say whether this build reads that version.
        let stamped = daemon_proto::discovery::v1::Discovery::decode(bytes)
            .map_err(|_| DiscoveryError::Unreadable)?
            .format;
        let (registry, decoders) = registry();
        let wire = match tidemark_prost::load(registry, decoders, bytes, stamped) {
            Ok(loaded) => loaded.object,
            Err(error @ (MigrateError::TooNew { .. } | MigrateError::TooOld { .. })) => {
                return Err(DiscoveryError::Version(error));
            }
            Err(_) => return Err(DiscoveryError::Unreadable),
        };
        if wire.stamp.is_empty() || wire.home.is_empty() {
            return Err(DiscoveryError::Unreadable);
        }
        let unreadable = || DiscoveryError::Unreadable;
        Ok(Discovery {
            stamp: wire.stamp,
            pid: wire.pid,
            endpoint: parse_endpoint(&wire.endpoint)
                .map_err(|_| unreadable())?
                .url(),
            cert: PublicCert::from_der(wire.certificate).map_err(|_| unreadable())?,
            bearer: Token::from_text(&wire.bearer).map_err(|_| unreadable())?,
            home: wire.home,
        })
    }
}

/// The file's versions: the one registry its bytes are read through, by the
/// `format` they carry. One exists (1); a step is added beside it when the
/// message changes.
fn registry() -> &'static (Registry<daemon_proto::discovery::v1::Discovery>, Decoders) {
    static REGISTRY: OnceLock<(Registry<daemon_proto::discovery::v1::Discovery>, Decoders)> =
        OnceLock::new();
    REGISTRY.get_or_init(|| {
        (
            Registry::builder(DISCOVERY_FORMAT, DISCOVERY_FORMAT)
                .build()
                .unwrap_or_else(|e| panic!("the Discovery versions do not chain: {e}")),
            Decoders::new().at::<daemon_proto::discovery::v1::Discovery>(DISCOVERY_FORMAT),
        )
    })
}

impl fmt::Debug for Discovery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Discovery")
            .field("stamp", &self.stamp)
            .field("pid", &self.pid)
            .field("endpoint", &self.endpoint)
            .field("cert", &self.cert)
            .field("bearer", &"<redacted>")
            .field("home", &self.home)
            .finish()
    }
}

#[cfg(test)]
#[path = "discovery.test.rs"]
mod tests;
