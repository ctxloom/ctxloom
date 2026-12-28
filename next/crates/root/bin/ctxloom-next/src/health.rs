//! The daemon seen from outside: whether it serves. It serves the standard `grpc.health.v1` service on the same local
//! TLS server as its other calls, so a client dials it as it dials them: at the address in the daemon's record, trusting
//! the certificate there and no other.

use std::path::Path;
use std::time::{Duration, SystemTime};

use file_system::Fs;
use local_record::{Keepalive, Record};
use tonic_health::pb::health_check_response::ServingStatus;
use tonic_health::pb::health_client::HealthClient;
use tonic_health::pb::HealthCheckRequest;
use worker_host::Places;

/// How long a look at the daemon waits for its answer.
const LOOK: Duration = Duration::from_secs(2);

/// A daemon that serves.
#[derive(Clone, Debug)]
pub struct Daemon {
    pub pid: u32,
    pub endpoint: String,
    /// When it began to serve: when its record was written.
    pub since: SystemTime,
}

/// The record the daemon wrote when it began to serve, if there is one that reads. It may be that of a daemon that has
/// since died: only a call to it says.
pub fn record_of(fs: &dyn Fs, places: &Places) -> Option<Record> {
    Record::decode(&fs.read(&places.daemon_record()).ok()?)
}

/// Whether the daemon at `record` answers its health check with "serving".
pub async fn answers(record: &Record) -> bool {
    let endpoint = record.endpoint.url();
    let Ok(channel) =
        local_dial::pinned_channel(&endpoint, &record.cert, LOOK, Keepalive::default()).await
    else {
        return false;
    };
    let mut client = HealthClient::new(channel);
    let asked = client.check(HealthCheckRequest {
        service: String::new(),
    });
    tokio::time::timeout(LOOK, asked)
        .await
        .is_ok_and(|answer| answer.is_ok_and(|a| a.into_inner().status() == ServingStatus::Serving))
}

/// The daemon of `places`, if one serves now.
pub async fn serving(fs: &dyn Fs, places: &Places) -> Option<Daemon> {
    let record = record_of(fs, places)?;
    if !answers(&record).await {
        return None;
    }
    Some(Daemon {
        pid: record.pid,
        endpoint: record.endpoint.url(),
        since: modified(fs, &places.daemon_record())?,
    })
}

fn modified(fs: &dyn Fs, path: &Path) -> Option<SystemTime> {
    fs.metadata(path).ok().map(|meta| meta.modified)
}
