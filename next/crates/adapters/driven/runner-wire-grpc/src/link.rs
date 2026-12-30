//! The runner's one way to the daemon's door: the record of its run, read anew for each attempt, and a channel kept while the record
//! stays as it was.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bearer_token::Token;
use file_system::Fs;
use local_dial::pinned_channel;
use local_record::Keepalive;
use runner_wire::{AskError, DoorRecord};
use tonic::transport::Channel;

/// How long a connection to the door may take to make. It is shorter than the time a call is waited for, so that a daemon that is away is
/// not reached (and the report waits) rather than a call that was given up (a try of the report that is counted). [inferred]
pub(crate) const CONNECT_WITHIN: Duration = Duration::from_secs(5);

/// How a connection that stops answering without closing is found: every few seconds, idle or not. [inferred]
const KEEPALIVE: Duration = Duration::from_secs(5);

/// A channel kept for the record it was made from.
struct Kept {
    endpoint: String,
    cert: Vec<u8>,
    key: [u8; 32],
    channel: Channel,
}

/// The door of one run, as its record says.
pub(crate) struct Link {
    fs: Arc<dyn Fs>,
    record: PathBuf,
    worker: String,
    session: String,
    kept: Mutex<Option<Kept>>,
}

impl Link {
    pub(crate) fn new(
        fs: Arc<dyn Fs>,
        record: PathBuf,
        (worker, session): (String, String),
    ) -> Link {
        Link {
            fs,
            record,
            worker,
            session,
            kept: Mutex::new(None),
        }
    }

    pub(crate) fn worker(&self) -> &str {
        &self.worker
    }

    pub(crate) fn record(&self) -> &std::path::Path {
        &self.record
    }

    fn kept(&self) -> MutexGuard<'_, Option<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The record as it is now: none (the daemon has not written it, or it is cut) is the daemon being away.
    fn read(&self) -> Result<DoorRecord, AskError> {
        let bytes = self
            .fs
            .read(&self.record)
            .map_err(|_| AskError::DaemonAway)?;
        let record = DoorRecord::decode(&bytes).ok_or(AskError::DaemonAway)?;
        if record.worker != self.worker || record.session != self.session {
            return Err(AskError::Connection {
                why: "the record of the run's door names another worker or session".to_owned(),
            });
        }
        Ok(record)
    }

    /// The channel for the record as it is now, and the key to present on it: the one kept while the record is the same, a new one when
    /// it changed.
    pub(crate) async fn channel(&self) -> Result<(Channel, Token), AskError> {
        let record = self.read()?;
        let key = *record.key.as_bytes();
        if let Some(kept) = self.kept().as_ref() {
            if kept.endpoint == record.endpoint && kept.cert == record.cert.der() && kept.key == key
            {
                return Ok((kept.channel.clone(), record.key));
            }
        }
        let channel = pinned_channel(
            &record.endpoint,
            &record.cert,
            CONNECT_WITHIN,
            Keepalive::new(KEEPALIVE, KEEPALIVE),
        )
        .await
        .map_err(|_| AskError::DaemonAway)?;
        *self.kept() = Some(Kept {
            endpoint: record.endpoint,
            cert: record.cert.der().to_vec(),
            key,
            channel: channel.clone(),
        });
        Ok((channel, record.key))
    }

    /// A connection that failed is made again at the next attempt, from the record as it is then.
    pub(crate) fn forget(&self) {
        *self.kept() = None;
    }
}
