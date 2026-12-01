//! The title policy: what the titler is asked, and what its answer sends.

use daemon_board::{TitleDue, TitleOwed};

use crate::{launch_title, session_cover, title_prompt, title_written};

const SESSION: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
const RUN: &str = "0d0d0d0d-0d0d-0d0d-0d0d-0d0d0d0d0d0d";

fn due(answer: &str) -> TitleDue {
    TitleDue {
        run: RUN.to_string(),
        session: SESSION.to_string(),
        project_id: "calm-otter".to_string(),
        answer: answer.to_string(),
    }
}

#[test]
fn the_titler_is_asked_for_a_title_of_the_prompt_and_is_launched_titled() {
    let owed = TitleOwed {
        session: SESSION.to_string(),
        project_id: "calm-otter".to_string(),
        harp: "amber-swift-owl".to_string(),
        project_dir: "/work".to_string(),
        prompt: "fix the build".to_string(),
        retitle: String::new(),
    };
    let asked = title_prompt(&owed);
    assert!(asked.contains("fix the build"));
    assert!(asked.contains("title"));
    assert_eq!(launch_title(&owed), "title: amber-swift-owl");
}

#[test]
fn title_written_suggests_keyed_by_run_and_records_written_applied() {
    let (suggest, written) = title_written(&due("Fixing the build")).unwrap();
    let suggest = suggest.expect("a usable answer is suggested");
    assert_eq!(suggest.key, format!("generated-title:{RUN}"));
    assert_eq!(suggest.project_id, "calm-otter");
    assert_eq!(suggest.cover, session_cover(SESSION).unwrap());
    assert_eq!(suggest.command.title, "Fixing the build");
    assert_eq!(suggest.command.run, RUN);
    assert_eq!(written.external_id, format!("title-written:{RUN}"));
    assert_eq!(written.cover.domain, runs::RUN_DOMAIN);
    assert!(written.fact.applied);
}

#[test]
fn an_unusable_answer_records_written_not_applied_and_suggests_nothing() {
    for answer in ["", "  \n ", "\"\""] {
        let (suggest, written) = title_written(&due(answer)).unwrap();
        assert!(suggest.is_none(), "{answer:?}");
        assert!(!written.fact.applied);
    }
}

#[test]
fn a_run_or_session_named_by_no_uuid_is_dealt_with_by_nothing() {
    let mut bad = due("A title");
    bad.run = "not-a-uuid".to_string();
    assert!(title_written(&bad).is_none());
    let mut bad = due("A title");
    bad.session = "not-a-uuid".to_string();
    assert!(title_written(&bad).is_none());
}
