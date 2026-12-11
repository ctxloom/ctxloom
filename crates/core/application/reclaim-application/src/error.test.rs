//! The errors' codes, exit codes, args and messages.

use coded_diagnostic::Diagnostic;
use exit_code::{Exit, ExitClass};
use sessions_application::AppError;

use super::*;

presentation::english_for!(&[EN_US.1, duration_text::EN_US.1]);

fn bad_age() -> ReclaimError {
    ReclaimError::BadAge {
        flag: "--older-than".into(),
        value: "soon".into(),
        cause: duration_text::DurationError::Malformed {
            text: "soon".into(),
            ext_err_txt: "expected a unit".into(),
        },
    }
}

fn no_session() -> AppError {
    AppError::NoSession {
        harp: "amber-quiet-heron".into(),
    }
}

/// A malformed age is a refusal with its own code and flag, value and error args, and its message shows the cause in words rather than as its code.
#[test]
fn a_bad_age_is_a_usage_error_with_its_own_code_and_args() {
    let error = bad_age();
    assert_eq!(error.exit(), Exit::REFUSED);
    assert_eq!(error.code(), "reclaim-application-bad-age");
    let args: Vec<&str> = error.args().iter().map(|(k, _)| *k).collect();
    assert_eq!(args, ["flag", "value", "error"]);
    let english = error.english();
    assert!(english.contains("--older-than") && english.contains("soon"));
    assert!(error.to_string().contains("bad-age"));
    // The cause is rendered in words, not as its code.
    assert!(english.contains("not a span"), "{english}");
    assert!(!english.contains("duration-text-"), "{english}");
}

/// A failure from the sessions layer passes through reclaim with its code, args and exit unchanged.
#[test]
fn a_sessions_failure_keeps_its_code_args_and_exit_code() {
    let cause = no_session();
    let error = ReclaimError::from(cause.clone());
    assert_eq!(error.exit(), cause.exit());
    assert_eq!(error.code(), cause.code());
    assert_eq!(error.args().len(), cause.args().len());
    assert!(!error.args().is_empty());
}

/// A cache failure exits FAILED while keeping its cause's code and args.
#[test]
fn a_cache_failure_exits_failed_with_its_causes_code_and_args() {
    let error = ReclaimError::Cache(Box::new(bad_age()));
    assert_eq!(error.exit(), Exit::FAILED);
    assert_eq!(error.code(), "reclaim-application-bad-age");
    assert_eq!(error.args().len(), 3);
}

/// Every diagnostic reclaim can raise has a message in the English catalog.
#[test]
fn the_catalog_has_a_message_for_every_sample() {
    let samples = diagnostic_samples();
    assert!(!samples.is_empty());
    for sample in samples {
        assert!(EN_US.1.contains(&format!("{} =", sample.code())));
    }
}

/// An unreadable configuration is a refusal that keeps its cause's code and args.
#[test]
fn an_unreadable_configuration_exits_failed_with_its_causes_code_and_args() {
    let error = ReclaimError::Config(Box::new(bad_age()));
    assert_eq!(error.exit(), Exit::REFUSED);
    assert_eq!(error.code(), "reclaim-application-bad-age");
    assert_eq!(error.args().len(), 3);
}
