use angzarr_embedded::angzarr_bus::Unstarted;
use angzarr_embedded::{KernelError, Malformed};
use coded_diagnostic::Diagnostic as _;

use super::scoped;
use crate::{fixtures, logger};

/// What a daemon's log holds after `emit` ran under its subscriber at `spec`: the file's lines,
/// each an envelope.
fn logged(spec: Option<&str>, emit: impl FnOnce()) -> Vec<serde_json::Value> {
    let root = fixtures::root();
    let log = root.root().join("home/.ctxloom/daemon/daemon.log");
    let say = logger(fixtures::fs(), log.clone());
    {
        let _installed = scoped(say, spec);
        emit();
    }
    let text = fixtures::fs().read_to_string(&log).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str(line).expect("each line is an envelope"))
        .collect()
}

fn message(line: &serde_json::Value) -> &str {
    line["value"]["message"].as_str().expect("a message")
}

/// A subscription angzarr could not start is one line of the daemon's log, the line angzarr's own
/// logging makes, carrying its code: ctxloom adds no second line of its own.
#[test]
fn test_a_failing_receiver_is_one_line_of_the_log_carrying_angzarrs_code() {
    let unstarted = Unstarted::CursorOverflowed {
        subscription: "child-mint".to_string(),
    };
    let lines = logged(None, || angzarr_embedded::log::unstarted(&unstarted));
    assert_eq!(lines.len(), 1, "{lines:?}");
    let said = message(&lines[0]);
    assert!(said.starts_with("ERROR "), "{said}");
    assert!(said.contains("a bus subscription not started"), "{said}");
    assert!(said.contains("child-mint"), "{said}");
    assert!(said.contains(&unstarted.code().to_string()), "{said}");
    assert!(!said.contains('\u{1b}'), "no ANSI: {said:?}");
    assert!(lines[0]["value"]["at"].is_u64(), "stamped: {lines:?}");
}

/// A serve that ended on a failure is one line too, under angzarr's own target.
#[test]
fn test_a_serve_that_ended_on_a_failure_is_one_line_with_its_code() {
    let failure = KernelError::Malformed(Malformed::UnknownAggregate {
        aggregate: "x".to_string(),
    });
    let lines = logged(None, || {
        angzarr_embedded::log::serve_failed("a, b", &failure)
    });
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        message(&lines[0]).contains(&failure.code().to_string()),
        "{lines:?}"
    );
}

/// `RUST_LOG`'s words set the level: `off` says nothing, a word that is no filter leaves the
/// default (warn and above, so an error is said).
#[test]
fn test_the_level_is_the_words_of_rust_log_and_a_bad_one_leaves_the_default() {
    let unstarted = Unstarted::CursorOverflowed {
        subscription: "s".to_string(),
    };
    let said = |spec| logged(spec, || angzarr_embedded::log::unstarted(&unstarted)).len();
    assert_eq!(said(Some("off")), 0);
    assert_eq!(said(Some("angzarr_embedded=error")), 1);
    assert_eq!(said(Some("=[nonsense")), 1);
}
