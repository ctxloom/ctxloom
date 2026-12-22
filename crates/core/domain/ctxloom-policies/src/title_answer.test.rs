//! What a titler's answer owes the session it titles.

use angzarr_embedded::markup::PolicyContext;
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use runs::{TitleAnswered, RUN_DOMAIN};
use sessions::SessionCommand;

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::CommandBookExt as _;
use runs::{EnqueueRun, LaunchSpec, RecordTurnConcluded, RunCommand, RunMode, TitlePurpose};
use sessions::SessionEvent;

use super::{suggestion, TitleAnswer};
use crate::domain::{TitleAnswerPolicy as _, TitleAnswerPolicyCommand, TitleAnswerPolicyRefusal};
use crate::message_turn::tests::{enqueue, fact_book, run_cover, session_text, World};
use crate::testing::sent_as;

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
                aggregate: RUN_DOMAIN.to_string(),
                root: Some(Uuid::from_bytes(RUN)),
                edition: None,
            }),
            sequence: Some(Sequence::at(0)),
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

/// The policy sends the suggestion for `TitleAnswered`. (That it answers no other event of the
/// run is the generated adapter's: the proto lists the one event.)
#[test]
fn the_policy_answers_title_answered() {
    let outputs = TitleAnswer
        .title_answered(&answered("A title", &target()), &ctx())
        .unwrap();
    let sent = sent_as::<SessionCommand, _>(outputs);
    let (root, command) = &sent[0];
    assert_eq!(root, &Uuid::from_bytes(TARGET));
    match command {
        SessionCommand::SuggestTitle(suggest) => assert_eq!(suggest.title, "A title"),
        other => panic!("not a suggestion: {other:?}"),
    }
}

/// A titler's answer reaches its session as ONE suggested title, through this policy alone: the
/// run records the answer, the policy offers it, the session sets the title, and a resend of the
/// answer's fact, or of the whole answer, sets nothing more.
#[test]
fn a_titlers_answer_is_one_title_on_its_session_through_the_policy_path_alone() {
    let mut world = World::new();
    world.mint(None);
    world.handle_run(CommandBook::command_of(
        run_cover(1),
        &RunCommand::from(EnqueueRun {
            mode: RunMode::OneShot,
            face: None,
            spec: Some(LaunchSpec {
                title: Some(TitlePurpose {
                    session: session_text(),
                    project_id: "calm-otter".to_string(),
                    retitle: String::new(),
                    attempt: 1,
                    inputs: String::new(),
                }),
                ..LaunchSpec::default()
            }),
            ..enqueue()
        }),
    ));
    let completed = || RecordTurnConcluded {
        turn: 1,
        message_ids: Vec::new(),
        outcome: runs::RecordTurnConcludedOutcome::Completed(runs::RecordTurnConcludedCompleted {
            answer: "Fixing the build".to_string(),
            ..Default::default()
        }),
    };
    world.record_run(fact_book(run_cover(1), completed(), "answer:1"));
    world.record_run(fact_book(run_cover(1), completed(), "answer:1"));
    let titles: Vec<_> = world
        .session_events()
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::TitleSet(set) => Some(set),
            _ => None,
        })
        .collect();
    assert_eq!(titles.len(), 1, "one title: {titles:?}");
    assert_eq!(titles[0].title, "Fixing the build");
    assert!(titles[0].generated);
}

/// D8: a suggestion refused because its session was purged is nothing to do, not a bug.
#[test]
fn a_suggestion_for_a_purged_session_is_dropped() {
    let refusal = TitleAnswerPolicyRefusal::NoSession(sessions::domain::NoSession::default());
    let refused = angzarr_embedded::markup::Refused::new(
        CommandBook::default(),
        angzarr_embedded::Any::default(),
        EventRef::default(),
        Default::default(),
    );
    let command = TitleAnswerPolicyCommand::SuggestTitle(sessions::SuggestTitle::default());
    assert!(TitleAnswer.refused(command, refusal, &refused).is_ok());
}
