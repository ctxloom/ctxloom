//! What a titler's answer owes the session it titles.

use angzarr_embedded::markup::{pack_message, Commands, Policy, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Uuid};
use angzarr_embedded::{Payload as _, Timestamp};
use runs::{TitleAnswered, RUN_DOMAIN};
use sessions::{SessionAggregate, SessionCommand};

use super::{suggestion, TitleAnswer};

const TARGET: [u8; 16] = [7; 16];
const RUN: [u8; 16] = [3; 16];

fn answered(answer: &str, target: &str) -> TitleAnswered {
    TitleAnswered {
        target: target.to_string(),
        project_id: "p-1".to_string(),
        retitle: String::new(),
        attempt: 1,
        answer: answer.to_string(),
    }
}

fn target() -> String {
    Uuid::from_bytes(TARGET).to_string()
}

fn ctx() -> PolicyContext {
    PolicyContext::new(
        EventRef {
            stream: Some(Cover {
                domain: RUN_DOMAIN.to_string(),
                root: Some(Uuid::from_bytes(RUN)),
                edition: None,
            }),
            sequence: 0,
        },
        Uuid::from_bytes([1; 16]),
        Timestamp::default(),
    )
}

/// A usable answer is offered to the titled session, citing the titler run that gave it.
#[test]
fn a_usable_answer_is_offered_to_the_titled_session_citing_its_run() {
    let (to, suggest) = suggestion("run-1", &answered("Fixing the build", &target())).unwrap();
    assert_eq!(to, Uuid::from_bytes(TARGET));
    assert_eq!(suggest.title, "Fixing the build");
    assert_eq!(suggest.run, "run-1");
}

/// An answer that yields no title, or a target that names no session, offers nothing.
#[test]
fn an_unusable_answer_or_target_offers_nothing() {
    assert!(suggestion("r", &answered("  \n ", &target())).is_none());
    assert!(suggestion("r", &answered("Title", "not-a-session")).is_none());
}

/// The policy sends the suggestion for `TitleAnswered` and nothing for any other event of the run.
#[test]
fn the_policy_answers_title_answered_and_no_other_event() {
    let sent: Option<Commands<SessionAggregate>> = TitleAnswer
        .on_event(&pack_message(&answered("A title", &target())), &ctx())
        .unwrap();
    let commands = sent.expect("a suggestion");
    let (root, any) = &commands.orders()[0];
    assert_eq!(root, &Uuid::from_bytes(TARGET));
    match SessionCommand::from_any(any).unwrap() {
        SessionCommand::SuggestTitle(suggest) => assert_eq!(suggest.title, "A title"),
        other => panic!("not a suggestion: {other:?}"),
    }
    let other = pack_message(&runs::RunNoticed::default());
    let none: Option<Commands<SessionAggregate>> = TitleAnswer.on_event(&other, &ctx()).unwrap();
    assert!(none.is_none());
}
