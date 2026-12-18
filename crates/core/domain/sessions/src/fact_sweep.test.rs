//! The session facts that record nothing on a state they cannot meet. A fact on a stream no mint
//! created, and one naming an incarnation or a message the session never held, cannot have been
//! recorded by anything: each is a coded `Bug`. A repeat, a stale or a raced fact is a true
//! duplicate and stays a silent nothing.

use crate::aggregate::tests::{mint, Session};
use crate::{
    Delivery, MintSession, RecordChildLaunchFailed, RecordIncarnationEnded, RecordRemovalStepDone,
    RecordRunEnqueued, RecordTitleFailed, RecordTurnRefused, SendMessage, SessionRef,
    TitleFailureKind,
};

const OWNER: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
const CHILD: &str = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";
const NO_SESSION: &str = "sessions-fact-on-no-session";
const NEVER_OWED: &str = "sessions-incarnation-never-owed";
const NEVER_SENT: &str = "sessions-message-never-sent";

fn ref_of(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

fn title_failed(attempt: u32) -> RecordTitleFailed {
    RecordTitleFailed {
        retitle: String::new(),
        reason: "runs-no-credential".to_string(),
        attempt,
        kind: TitleFailureKind::Retryable,
        inputs: String::new(),
    }
}

fn step_done() -> RecordRemovalStepDone {
    RecordRemovalStepDone {
        request_id: "r1".to_string(),
        step: 0,
    }
}

fn launch_failed() -> RecordChildLaunchFailed {
    RecordChildLaunchFailed {
        child: Some(ref_of(CHILD)),
        notice: None,
        child_harp: String::new(),
    }
}

fn incarnation_ended(incarnation: u32) -> RecordIncarnationEnded {
    RecordIncarnationEnded {
        incarnation,
        cause: "runner-exit".to_string(),
        unfinished: Vec::new(),
        unfinished_messages: Vec::new(),
        failure: None,
    }
}

fn turn_refused(message_id: &str) -> RecordTurnRefused {
    RecordTurnRefused {
        message_id: message_id.to_string(),
        run: "run".to_string(),
        reason: "RunIsEnded".to_string(),
        delivery: Delivery::Wake,
        sender: None,
        undeliverable: false,
        retry: false,
    }
}

fn enqueued(incarnation: u32) -> RecordRunEnqueued {
    RecordRunEnqueued { incarnation }
}

fn child() -> Session {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(ref_of(OWNER)),
            depth: 1,
            ..mint(crate::aggregate::tests::HARP)
        })
        .unwrap();
    session
}

fn send(id: &str) -> SendMessage {
    SendMessage {
        message_id: id.to_string(),
        delivery: Delivery::Wake,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
        sender_turn: None,
        notice_of: None,
    }
}

/// A titler's failure, a removal's step, a launch's compensation, a run's end, a refused turn and
/// a run's enqueue name a session: on a stream no mint created each is a `Bug`.
#[test]
fn a_fact_on_a_stream_no_mint_created_is_a_bug() {
    Session::new().bug(title_failed(1), "title-failed:s:1");
    Session::new().bug(step_done(), "removal:r1:0");
    Session::new().bug(launch_failed(), "launch-failed:o:c");
    Session::new().bug(incarnation_ended(1), "end:s:1");
    Session::new().bug(turn_refused("m1"), "turn-refused:s:m1:1");
    Session::new().bug(enqueued(1), "run-enqueued:s:1");
    assert_eq!(NO_SESSION, "sessions-fact-on-no-session");
}

/// A run's end or enqueue names an incarnation the session owed: one it never owed has no run,
/// so nothing can have recorded it, and it is a `Bug`.
#[test]
fn an_incarnation_the_session_never_owed_is_a_bug() {
    child().bug_coded(incarnation_ended(9), "end:s:9", NEVER_OWED);
    child().bug_coded(enqueued(9), "run-enqueued:s:9", NEVER_OWED);
}

/// A refused turn names a message the session was sent: a message it never took has no turn on
/// any run, so its refusal is a `Bug`.
#[test]
fn a_refused_turn_of_a_message_never_sent_is_a_bug() {
    child().bug_coded(turn_refused("ghost"), "turn-refused:s:ghost:1", NEVER_SENT);
}

/// A failure of an attempt that is not the next one (a resend, a raced earlier one) is a true
/// duplicate: it records nothing.
#[test]
fn a_stale_title_failure_is_a_duplicate() {
    let mut session = child();
    assert_eq!(session.fact(title_failed(1), "title-failed:s:1").len(), 1);
    assert!(session
        .fact(title_failed(1), "title-failed:s:1:again")
        .is_empty());
    assert!(session.fact(title_failed(3), "title-failed:s:3").is_empty());
}

/// A removal's step with no removal open (a redelivery after the last step closed it) is a true
/// duplicate.
#[test]
fn a_removal_step_with_no_removal_open_is_a_duplicate() {
    assert!(child().fact(step_done(), "removal:r1:0").is_empty());
}

/// A compensation for a child the owner no longer holds (already released) is a true duplicate.
#[test]
fn a_launch_failure_of_a_child_not_held_is_a_duplicate() {
    assert!(child()
        .fact(launch_failed(), "launch-failed:o:c")
        .is_empty());
}

/// The end of an incarnation that is not the open one (it already ended) is a true duplicate.
#[test]
fn the_end_of_an_incarnation_already_ended_is_a_duplicate() {
    let mut session = child();
    assert!(!session.fact(incarnation_ended(1), "end:s:1").is_empty());
    assert!(session
        .fact(incarnation_ended(1), "end:s:1:again")
        .is_empty());
}

/// A refusal of a message the session already holds for its next run is a true duplicate.
#[test]
fn a_refusal_of_a_message_already_held_is_a_duplicate() {
    let mut session = child();
    session.run(send("m1")).unwrap();
    assert!(
        session
            .state()
            .unhanded
            .iter()
            .any(|m| m.message_id == "m1"),
        "held: it has no run to take it"
    );
    assert!(session
        .fact(turn_refused("m1"), "turn-refused:s:m1:1")
        .is_empty());
}

/// The enqueue of an incarnation already ended, or already seen, is a true duplicate: the run
/// ended before the policy told the session, or the policy delivered twice.
#[test]
fn an_enqueue_already_seen_or_of_an_ended_incarnation_is_a_duplicate() {
    let mut session = child();
    assert_eq!(session.fact(enqueued(1), "run-enqueued:s:1").len(), 1);
    assert!(session
        .fact(enqueued(1), "run-enqueued:s:1:again")
        .is_empty());
    let mut ended = child();
    ended.fact(incarnation_ended(1), "end:s:1");
    assert!(ended.fact(enqueued(1), "run-enqueued:s:1").is_empty());
}
