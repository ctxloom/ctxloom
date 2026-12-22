//! Why a command's run did not answer: each error's code (the crate's own
//! prefix), its exit, and its catalog message.

use coded_diagnostic::{Arg, Diagnostic, Report};
use exit_code::{Exit, ExitClass};
use run_ports::LockError;

use crate::{diagnostic_samples, RunControlError, EN_US};

/// Each error has an en-US catalog line under this crate's prefix that uses exactly the args
/// the error carries, so no message names a missing arg or drops one.
#[test]
fn every_diagnostic_has_a_message_using_exactly_its_args() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "run-control");
    for sample in diagnostic_samples() {
        let code = sample.code();
        assert!(code.starts_with("run-control-"), "{code} is prefixed");
        let line = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{code} =")))
            .unwrap_or_else(|| panic!("{code} has no message"));
        let mut args: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        args.sort_unstable();
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|rest| {
                rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(args, used, "{code}");
    }
}

/// A run a signal stopped (ruling 114) exits as a shell reports a process that
/// signal ended, says which signal it was, and its code is this crate's (it
/// moved here from run-application, so its code moved with it).
#[test]
fn a_run_stopped_by_a_signal_exits_with_its_status_and_names_it() {
    let stopped = RunControlError::Stopped {
        signal: "SIGHUP".to_string(),
        status: 129,
    };
    assert_eq!(stopped.exit(), Exit::signal(1));
    assert_eq!(stopped.code(), "run-control-stopped");
    assert!(matches!(&stopped.args()[..], [("signal", Arg::Str(s))] if s == "SIGHUP"));
}

/// The client's own errors report codes under the run-control prefix, so a user can tell which
/// layer failed.
#[test]
fn the_errors_the_client_makes_take_this_crates_prefix() {
    assert_eq!(
        RunControlError::EmptyAnswer.code(),
        "run-control-empty-answer"
    );
    assert_eq!(
        RunControlError::NotStarted {
            detail: String::new()
        }
        .code(),
        "run-control-not-started"
    );
    assert_eq!(
        RunControlError::Lock(LockError::Held(Report::new("file-lock-timeout"))).code(),
        "run-control-lock"
    );
}

/// A hosted run's diagnostic is the daemon's own code, whatever its prefix,
/// and its exit is the one the daemon said.
#[test]
fn a_hosted_end_keeps_the_codes_and_exit_the_daemon_said() {
    let hosted = RunControlError::Hosted(Box::new(crate::HostedEnd {
        report: Report::new("run-application-session").arg("reason", "x"),
        exit: Exit::REFUSED,
        refusals: vec![Report::new("runs-no-prompt")],
    }));
    assert_eq!(hosted.code(), "run-application-session");
    assert_eq!(hosted.exit(), Exit::REFUSED);
    assert_eq!(crate::EndedBy::refusals(&hosted).len(), 1);
    assert!(crate::EndedBy::refusals(&RunControlError::EmptyAnswer).is_empty());
}

/// An empty answer or a run that never started exits as a failure, not a refusal.
#[test]
fn what_went_wrong_in_the_client_is_failed() {
    for failed in [
        RunControlError::EmptyAnswer,
        RunControlError::NotStarted {
            detail: String::new(),
        },
    ] {
        assert_eq!(failed.exit(), Exit::FAILED, "{failed:?}");
    }
}

/// Ruling 152: a lock another process holds declines the run (the session or
/// run is live: 20); a lock file that cannot be made is a failure (32).
#[test]
fn a_lock_held_elsewhere_is_refused_and_one_that_cannot_be_made_failed() {
    let held = RunControlError::Lock(LockError::Held(Report::new("file-lock-timeout")));
    assert_eq!(held.exit(), Exit::REFUSED);
    let failed = RunControlError::Lock(LockError::Failed(Report::new("file-lock-io")));
    assert_eq!(failed.exit(), Exit::FAILED);
    assert_eq!(held.code(), failed.code(), "one diagnostic, two kinds");
}

/// `error` as the en-US catalog says it.
fn said(error: &RunControlError) -> String {
    struct Said<'a>(&'a RunControlError);
    impl std::fmt::Display for Said<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            coded_diagnostic::catalog::render(EN_US.1, self.0, f)
        }
    }
    Said(error).to_string()
}

/// A lock failure's report keeps its args too, for either kind of lock error.
#[test]
fn a_lock_failure_carries_its_causes_args() {
    let held = RunControlError::Lock(LockError::Held(
        Report::new("file-lock-timeout").arg("path", "/run/x.lock"),
    ));
    assert!(said(&held).contains("path=/run/x.lock"), "{}", said(&held));
    let failed = RunControlError::Lock(LockError::Failed(
        Report::new("file-lock-io").arg("path", "/run/y.lock"),
    ));
    assert!(
        said(&failed).contains("path=/run/y.lock"),
        "{}",
        said(&failed)
    );
}

/// The engine-killed message names the signal by number and name; an unknown
/// number shows alone.
#[test]
fn an_engine_killed_is_said_with_the_signal_named() {
    assert_eq!(
        said(&RunControlError::EngineKilled { signal: 9 }),
        "the run's engine was killed by signal 9 (SIGKILL)"
    );
    assert_eq!(
        said(&RunControlError::EngineKilled { signal: 200 }),
        "the run's engine was killed by signal 200"
    );
}
