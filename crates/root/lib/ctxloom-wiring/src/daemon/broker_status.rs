//! What `daemon status` says of the supervisor's broker: read from the files
//! the supervisor keeps (its pid, its record, its give-up), never by asking
//! the broker, so a status of a broker that is wedged still answers.

use ctxloom_compose::daemon::files::DaemonFiles;
use serde::Serialize;

/// The broker as the supervisor's files say it is. Its json is this struct,
/// under `broker` beside `daemons`; no token is ever in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BrokerStatus {
    /// `starting`, `ready`, `restarting` or `gave-up`.
    pub state: &'static str,
    /// The nats-server's process id, while there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process: Option<u32>,
    /// The pinned nats-server version, once it has answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Where it listens, once it has answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// For a give-up, the diagnostic's code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// For a give-up, why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl BrokerStatus {
    /// The broker of a home whose supervisor holds its lock (`supervised`),
    /// from its files; `alive` says whether a pid is a running process.
    /// None where no supervisor supervises or the supervisor has no broker.
    pub(crate) fn of(
        files: &DaemonFiles,
        supervised: bool,
        alive: &dyn Fn(u32) -> bool,
    ) -> Option<BrokerStatus> {
        if !supervised {
            return None;
        }
        let says =
            |state,
             process,
             record: Option<ctxloom_compose::daemon::broker_files::BrokerRecord>| {
                BrokerStatus {
                    state,
                    process,
                    version: record.as_ref().map(|record| record.version.clone()),
                    url: record.map(|record| record.url),
                    code: None,
                    why: None,
                }
            };
        if let Some(gave_up) = files.broker_gave_up() {
            return Some(BrokerStatus {
                code: Some(gave_up.code),
                why: Some(gave_up.why),
                ..says("gave-up", None, None)
            });
        }
        let process = files.broker_pid().filter(|pid| alive(*pid));
        match (process, files.broker_record()) {
            (Some(pid), Some(record)) => Some(says("ready", Some(pid), Some(record))),
            (Some(pid), None) => Some(says("starting", Some(pid), None)),
            (None, Some(record)) => Some(says("restarting", None, Some(record))),
            (None, None) => None,
        }
    }

    /// The line `daemon status` says of it.
    pub(crate) fn text(&self) -> String {
        let pid = self.process.map(|pid| format!("pid {pid}"));
        let version = self
            .version
            .as_ref()
            .map(|version| format!("nats-server {version}"));
        let words = |parts: &[Option<String>]| {
            parts
                .iter()
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self.state {
            "ready" => format!(
                "broker: ready ({}) at {}\n",
                words(&[pid, version]),
                self.url.as_deref().unwrap_or_default()
            ),
            "starting" => format!("broker: starting ({})\n", words(&[pid])),
            "restarting" => "broker: restarting after it went down (its address is kept)\n".to_string(),
            _ => format!(
                "broker: gave up ({}): {}; the daemon serves without a live broker until its next supervisor\n",
                self.code.as_deref().unwrap_or_default(),
                self.why.as_deref().unwrap_or_default()
            ),
        }
    }
}

#[cfg(test)]
#[path = "broker_status.test.rs"]
mod tests;
