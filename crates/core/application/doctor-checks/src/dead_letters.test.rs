//! `dead-letters`: what doctor says of the letters the kernel kept.

use crate::checks::Status;
use crate::dead_letters::{dead_letters, DeadLetterFinding, CHECK, SHOWN};

fn finding(component: &str, session: Option<&str>, why: &str) -> DeadLetterFinding {
    DeadLetterFinding {
        component: component.to_string(),
        stream: "sessions/0192".to_string(),
        session: session.map(str::to_string),
        why: why.to_string(),
    }
}

/// With no letter the row is OK and offers no remedy.
#[test]
fn no_letter_is_ok() {
    let row = dead_letters(&Ok(Vec::new()));
    assert_eq!(row.check, CHECK);
    assert_eq!(row.status, Status::Ok);
    assert!(row.detail.contains("no dead letter"), "{}", row.detail);
    assert!(row.remedy.is_empty());
}

/// A letter is a warning naming the component, the session's harp and the why.
#[test]
fn a_letter_warns_naming_component_session_and_why() {
    let row = dead_letters(&Ok(vec![finding(
        "session-index",
        Some("brisk-copper-moth"),
        "ANGZARR_REASON_UNHANDLED_HANDLER_ERROR",
    )]));
    assert_eq!(row.status, Status::Warn);
    for said in [
        "1 dead letter",
        "session-index",
        "brisk-copper-moth",
        "ANGZARR_REASON_UNHANDLED_HANDLER_ERROR",
    ] {
        assert!(row.detail.contains(said), "{said}: {}", row.detail);
    }
    assert!(!row.remedy.is_empty());
}

/// A letter of a stream that is no session is named by its stream.
#[test]
fn a_letter_without_a_session_is_named_by_its_stream() {
    let row = dead_letters(&Ok(vec![finding("runs-index", None, "why")]));
    assert!(row.detail.contains("sessions/0192"), "{}", row.detail);
}

/// Past [`SHOWN`] letters the line says how many more there are.
#[test]
fn many_letters_are_capped_and_the_rest_counted() {
    let letters: Vec<_> = (0..SHOWN + 3)
        .map(|n| finding(&format!("component-{n}"), None, "why"))
        .collect();
    let row = dead_letters(&Ok(letters));
    assert!(row.detail.contains(&format!("{} dead letter", SHOWN + 3)));
    assert!(row.detail.contains("and 3 more"), "{}", row.detail);
    assert!(!row.detail.contains(&format!("component-{SHOWN}")));
}

/// A survey that cannot be read is a warning saying why, not silence.
#[test]
fn an_unreadable_survey_warns() {
    let row = dead_letters(&Err("store busy".to_string()));
    assert_eq!(row.status, Status::Warn);
    assert!(row.detail.contains("store busy"), "{}", row.detail);
}
