//! The title policy: what the titler is asked, and what its answer sends.

use daemon_board::TitleOwed;

use crate::{launch_title, session_cover, title_prompt};

const SESSION: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";

/// The titler is asked for a title of the session's prompt and its own launch is titled after the
/// session's name.
#[test]
fn the_titler_is_asked_for_a_title_of_the_prompt_and_is_launched_titled() {
    let owed = TitleOwed {
        session: SESSION.to_string(),
        project_id: "calm-otter".to_string(),
        harp: "amber-swift-owl".to_string(),
        project_dir: "/work".to_string(),
        prompt: "fix the build".to_string(),
        retitle: String::new(),
        attempt: 1,
        needs_change_since: None,
    };
    let asked = title_prompt(&owed);
    assert!(asked.contains("fix the build"));
    assert!(asked.contains("title"));
    assert_eq!(launch_title(&owed), "title: amber-swift-owl");
}

/// A failed titler records its failure on its session keyed by retitle and attempt, so another
/// attempt is another key and the same attempt resent is the same.
#[test]
fn a_failed_titler_records_its_failure_on_its_session_keyed_by_the_attempt() {
    let purpose = runs::TitlePurpose {
        session: SESSION.to_string(),
        project_id: "calm-otter".to_string(),
        retitle: "r1".to_string(),
        attempt: 2,
        inputs: String::new(),
    };
    let why = crate::TitleFailure {
        reason: "no credential".to_string(),
        kind: sessions::TitleFailureKind::NeedsChange,
        inputs: "agent=small".to_string(),
    };
    let failed = crate::title_failed(&purpose, &why).unwrap();
    assert_eq!(failed.external_id, format!("title-failed:{SESSION}:r1:2"));
    assert_eq!(failed.cover, session_cover(SESSION).unwrap());
    assert_eq!(failed.project_id, "calm-otter");
    assert_eq!(failed.fact.retitle, "r1");
    assert_eq!(failed.fact.reason, "no credential");
    assert_eq!(failed.fact.attempt, 2);
    assert_eq!(failed.fact.kind, sessions::TitleFailureKind::NeedsChange);
    assert_eq!(failed.fact.inputs, "agent=small");
    // Another attempt is another key; the same attempt resent is the same.
    let again = crate::title_failed(
        &runs::TitlePurpose {
            attempt: 3,
            ..purpose.clone()
        },
        &why,
    )
    .unwrap();
    assert_ne!(again.external_id, failed.external_id);
    let bad = runs::TitlePurpose {
        session: "not-a-uuid".to_string(),
        ..purpose
    };
    assert!(crate::title_failed(&bad, &why).is_none());
}

/// The titler's run for an attempt is keyed by session, retitle and attempt.
#[test]
fn the_titler_run_of_an_attempt_is_keyed_by_session_retitle_and_attempt() {
    let owed = TitleOwed {
        session: SESSION.to_string(),
        project_id: "calm-otter".to_string(),
        harp: "amber-swift-owl".to_string(),
        project_dir: "/work".to_string(),
        prompt: "x".to_string(),
        retitle: "r1".to_string(),
        attempt: 2,
        needs_change_since: None,
    };
    assert_eq!(
        crate::title_run_key(&owed),
        format!("title-run:{SESSION}:r1:2")
    );
}
