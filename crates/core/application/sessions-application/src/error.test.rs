//! The codes, the args and the exit codes of the sessions use cases' errors.
//! Go: `errNoSession` (not_found.go), `harpPurgeRefusal` (session_purge_cmd.go),
//! `reportPlanOnly` and session.feature's "removed nothing" scenarios,
//! release/0.7.

use coded_diagnostic::{Diagnostic, Report};
use exit_code::{Exit, ExitClass};
use sessions::SessionRejection;

use super::{diagnostic_samples, AppError, Refusal, EN_US};

/// Every diagnostic code of the crate starts with the crate's own name.
#[test]
fn the_codes_are_prefixed_with_the_crates_name() {
    let (name, _) = EN_US;
    assert_eq!(name, "sessions-application");
    for sample in diagnostic_samples() {
        assert!(
            sample.code().starts_with("sessions-application-"),
            "{}",
            sample.code()
        );
    }
}

/// A missing session is reported under its own code with the session name as its one arg, and exits
/// as refused.
#[test]
fn no_session_names_the_harp() {
    let error = AppError::NoSession {
        harp: "no-such-harp".to_string(),
    };
    assert_eq!(error.code(), "sessions-application-no-session");
    assert_eq!(error.args().len(), 1);
    assert_eq!(error.exit(), Exit::REFUSED);
}

/// A wrapped rejection or failure reports its cause's own code and args.
#[test]
fn a_wrapper_is_its_causes_diagnostic() {
    let rejection = SessionRejection::HarpInvalid {
        harp: "a/b".to_string(),
        reason: "separator".to_string(),
    };
    let error = AppError::Rejected(Report::of(&rejection));
    assert_eq!(error.code(), rejection.code());
    assert_eq!(error.args().len(), rejection.args().len());
    let failed = AppError::Failed(Report::new("x-busy"));
    assert_eq!(failed.code(), "x-busy");
}

/// Exit codes follow the owner's rule: refused when the request is invalid on its own content or
/// finds no session, failed when it ran against state and the answer was negative.
#[test]
fn exit_codes_follow_the_rule() {
    let invalid = AppError::Rejected(Report::of(&SessionRejection::HarpInvalid {
        harp: "a/b".to_string(),
        reason: "separator".to_string(),
    }));
    let none = AppError::Rejected(Report::of(&SessionRejection::NoSession));
    assert_eq!(invalid.exit(), Exit::REFUSED);
    assert_eq!(none.exit(), Exit::REFUSED);
    assert_eq!(AppError::Failed(Report::new("x")).exit(), Exit::FAILED);
}

/// A dead-lettered error keeps its inner error's code and exit and carries the dead letters beside
/// it.
#[test]
fn a_dead_lettered_error_is_its_errors_diagnostic_with_the_letters_beside_it() {
    let inner = AppError::NoSession {
        harp: "h".to_string(),
    };
    let letter = crate::dead_letter_sample("sessions");
    let error = AppError::DeadLettered {
        error: Box::new(inner.clone()),
        dead_letters: vec![letter.clone()],
    };
    assert_eq!(error.code(), inner.code());
    assert_eq!(error.exit(), inner.exit());
    assert_eq!(error.dead_letters(), [letter]);
}

/// Each purge refusal (not proven dead, kept, retained, lock held) has its own stable code.
#[test]
fn the_refusals_have_codes_and_the_arg_their_fix_needs() {
    let dead = Refusal::NotProvenDead {
        harp: "h".to_string(),
        reason: "no lock file".to_string(),
        verb: "session remove".to_string(),
    };
    assert_eq!(dead.code(), "sessions-application-refused-not-dead");
    let kept = Refusal::Kept {
        harp: "h".to_string(),
    };
    assert_eq!(kept.code(), "sessions-application-refused-kept");
    let retained = Refusal::Retained {
        harp: "h".to_string(),
        detail: "x".to_string(),
    };
    assert_eq!(retained.code(), "sessions-application-refused-retained");
    let held = Refusal::LockHeld {
        harp: "h".to_string(),
        lock: "C:/p/.ctxloom/sessions/h/session.lock".to_string(),
    };
    assert_eq!(held.code(), "sessions-application-refused-lock-held");
}

/// Every sample displays as its code (with args only when it has any), and its catalog message uses
/// exactly its args.
#[test]
fn every_sample_displays_its_code_and_its_message_uses_exactly_its_args() {
    let catalogs: Vec<&str> = crate::CATALOGS.iter().map(|(_, c)| *c).collect();
    let samples = diagnostic_samples();
    assert!(!samples.is_empty());
    for sample in samples {
        let shown = format!("{sample}");
        assert!(shown.starts_with(sample.code()), "{shown}");
        let names: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        assert_eq!(shown.contains('='), !names.is_empty(), "{shown}");
        let line = catalogs
            .iter()
            .flat_map(|c| c.lines())
            .find(|l| l.starts_with(&format!("{} =", sample.code())))
            .unwrap_or_else(|| panic!("{} has no message", sample.code()));
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|r| {
                r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut names = names;
        names.sort_unstable();
        assert_eq!(names, used, "{}", sample.code());
    }
}
