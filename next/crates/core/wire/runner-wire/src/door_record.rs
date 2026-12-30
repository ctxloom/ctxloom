//! What a run's runner reads to find the daemon's door and to be admitted at it: the door's address, the one certificate to trust,
//! and the key of this run, which names its worker. The daemon writes one such file for each run that lives, for its owner alone, and
//! again at each start (the address and the certificate are new then); the runner reads it afresh for each attempt. The file is a
//! secret: no `Debug` shows the key.

use bearer_token::Token;
use local_record::{parse_endpoint, Fields, PublicCert, Record, RecordExtra};

/// The worker and the run that a key was made for: the consumer's own fields of the record.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Names {
    worker: String,
    session: String,
    run: String,
}

impl RecordExtra for Names {
    fn to_fields(&self) -> Fields {
        Fields::from([
            ("worker".to_owned(), self.worker.clone()),
            ("session".to_owned(), self.session.clone()),
            ("run".to_owned(), self.run.clone()),
        ])
    }

    fn from_fields(fields: &Fields) -> Option<Names> {
        // A run of a worker names the worker; a run of the new core names its session, and a worker only where there is one. A record
        // that names neither is none.
        let run = fields.get("run")?;
        let worker = fields.get("worker").cloned().unwrap_or_default();
        let session = fields.get("session").cloned().unwrap_or_default();
        (!run.is_empty() && !(worker.is_empty() && session.is_empty())).then(|| Names {
            worker,
            session,
            run: run.clone(),
        })
    }
}

/// The record of one run's door.
#[derive(Clone, PartialEq, Eq)]
pub struct DoorRecord {
    /// The worker whose run it is, or none (a one-off request has no worker).
    pub worker: String,
    /// The session whose run it is, or none (the old core has no session).
    pub session: String,
    pub run: String,
    /// `https://127.0.0.1:port`.
    pub endpoint: String,
    pub cert: PublicCert,
    pub key: Token,
    /// The daemon's process number, as the record has it.
    pub pid: u32,
}

impl DoorRecord {
    /// The file's bytes: a secret, to be written for the owner alone.
    pub fn encode(&self) -> Option<Vec<u8>> {
        Some(
            Record {
                pid: self.pid,
                endpoint: parse_endpoint(&self.endpoint).ok()?,
                cert: self.cert.clone(),
                bearer: self.key.clone(),
                extra: Names {
                    worker: self.worker.clone(),
                    session: self.session.clone(),
                    run: self.run.clone(),
                },
            }
            .encode(),
        )
    }

    /// The record the bytes hold, or none: a file that is cut, or of another form, is no record.
    pub fn decode(bytes: &[u8]) -> Option<DoorRecord> {
        let record: Record<Names> = Record::decode(bytes)?;
        Some(DoorRecord {
            worker: record.extra.worker,
            session: record.extra.session,
            run: record.extra.run,
            endpoint: record.endpoint.url(),
            cert: record.cert,
            key: record.bearer,
            pid: record.pid,
        })
    }
}

impl std::fmt::Debug for DoorRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DoorRecord")
            .field("worker", &self.worker)
            .field("run", &self.run)
            .field("endpoint", &self.endpoint)
            .field("key", &"<redacted>")
            .finish()
    }
}
