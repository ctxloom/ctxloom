//! The setup reads as the API says them (step 10c U5): doctor's report as
//! its messages, and back. The daemon says its
//! answers in these; the CLI reads them back into the reports it has
//! always printed, so the JSON and the text are unchanged.

use daemon_proto::v1;
use doctor_checks::{Check, Report, Status};

/// A row's verdict as the API says it: its JSON word.
pub fn status_word(status: Status) -> &'static str {
    match status {
        Status::Ok => "ok",
        Status::Warn => "warn",
        Status::Fail => "fail",
        Status::Info => "info",
    }
}

/// The verdict the API's `word` says; a word no verdict has is a stated
/// limit (`info`), never a pass.
pub fn status_of(word: &str) -> Status {
    match word {
        "ok" => Status::Ok,
        "warn" => Status::Warn,
        "fail" => Status::Fail,
        _ => Status::Info,
    }
}

/// Doctor's report as the API says it.
pub fn checks(report: &Report) -> Vec<v1::DoctorCheck> {
    report
        .checks
        .iter()
        .map(|check| v1::DoctorCheck {
            check: check.check.clone(),
            name: check.name.clone(),
            status: status_word(check.status).to_string(),
            detail: check.detail.clone(),
            remedy: check.remedy.clone(),
        })
        .collect()
}

/// The report the API's `checks` say.
pub fn report(checks: &[v1::DoctorCheck]) -> Report {
    Report {
        checks: checks
            .iter()
            .map(|check| Check {
                check: check.check.clone(),
                name: check.name.clone(),
                status: status_of(&check.status),
                detail: check.detail.clone(),
                remedy: check.remedy.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
#[path = "wire.test.rs"]
mod tests;
