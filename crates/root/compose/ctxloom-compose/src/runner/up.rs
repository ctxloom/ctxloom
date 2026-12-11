//! What a runner sends up its link: each record a fact is written as
//! ([`runner_core::written`]), as the runner protocol's `Record` of it.

use daemon_proto::runner::RecordRequest;
use runner_core::Written;
use runs_application::Identity;

/// The `Record` of `written` by the runner of `who`.
pub fn record_of(written: &Written, who: &Identity) -> RecordRequest {
    let _ = (written, who);
    RecordRequest::default()
}

#[cfg(test)]
#[path = "up.test.rs"]
mod tests;
