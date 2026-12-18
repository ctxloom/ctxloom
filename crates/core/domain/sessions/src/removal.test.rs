//! A session's removal (O2), decided and folded on the session's own stream.
//! Races are forced by calling the transitions in the order the race would.

use crate::aggregate::tests::{Session, HARP};
use crate::{
    OpenRemoval, RecordRemovalStepDone, RemovalEvidence, RemovalStep, RemoveSession, SessionEvent,
    SessionState,
};

/// Evidence of a session whose removal nothing refuses.
fn removable(harp: &str) -> RemovalEvidence {
    RemovalEvidence {
        harp: harp.to_string(),
        ended: true,
        not_ended: String::new(),
        kept: false,
        retained: String::new(),
        spared: 0,
        skipped: 0,
    }
}

/// A session whose first incarnation ended: nothing is open, so a removal may be intended.
fn finished() -> Session {
    let mut session = Session::minted();
    session.fact(
        crate::RecordIncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
            unfinished: Vec::new(),
            unfinished_messages: Vec::new(),
            failure: None,
        },
        "end:1",
    );
    session
}

fn remove(evidence: RemovalEvidence, even_if_live: bool) -> RemoveSession {
    RemoveSession {
        harp: evidence.harp.clone(),
        even_if_live,
        evidence,
    }
}

/// Record a removal's step done as the daemon does: a fact keyed
/// `{request_id}:{step}`. How many events it recorded.
fn step_done(session: &mut Session, request_id: &str, step: u32) -> usize {
    let fact = RecordRemovalStepDone {
        request_id: request_id.to_string(),
        step,
    };
    session
        .fact(fact, &format!("removal:{request_id}:{step}"))
        .len()
}

fn open(session: &Session) -> Option<u32> {
    session.state().removal.map(|removal| removal.done)
}

/// A removal is a command of the session's own stream: its steps listed in
/// its intent under its request id (the command's id), kept open until each
/// is recorded done in order, and gone with the last.
#[test]
fn test_a_removal_is_intended_with_its_steps_and_open_until_each_is_done() {
    let mut session = finished();
    let events = session.run(remove(removable(HARP), false)).unwrap();
    let [SessionEvent::SessionRemovalIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(intended.harp, HARP);
    assert_eq!(
        intended.steps,
        ["worktrees", "trash", "purge_trash", "purge"].map(String::from)
    );
    assert!(!intended.request_id.is_empty(), "the command's own id");
    let id = intended.request_id.clone();
    assert_eq!(open(&session), Some(0));
    assert_eq!(step_done(&mut session, &id, 1), 0, "not the next step");
    assert_eq!(step_done(&mut session, &id, 0), 1);
    assert_eq!(open(&session), Some(1));
    assert_eq!(step_done(&mut session, "another", 1), 0, "no such removal");
    for step in 1..4 {
        assert_eq!(step_done(&mut session, &id, step), 1, "step {step}");
    }
    assert_eq!(open(&session), None, "a removal done is dropped");
}

/// A removal still open is not judged again: a second command records
/// nothing, so a retry resumes the first.
#[test]
fn test_a_removal_open_is_not_intended_twice() {
    let mut session = finished();
    session.run(remove(removable(HARP), false)).unwrap();
    let stale = RemovalEvidence {
        kept: true,
        ..removable(HARP)
    };
    assert!(session.run(remove(stale, false)).unwrap().is_empty());
    assert_eq!(open(&session), Some(0));
}

/// A removal of a session that was never minted is refused as no session.
#[test]
fn test_a_removal_of_no_session_is_refused() {
    let mut session = Session::new();
    let refused = session.run(remove(removable(HARP), false)).unwrap_err();
    assert_eq!(refused.0, "sessions-no-session");
}

/// The removal is judged on its evidence, in today's order: the lock (unless
/// --even-if-live), keep, the retention, then the worktrees.
#[test]
fn test_a_removal_is_refused_on_its_evidence() {
    let mut session = finished();
    let live = RemovalEvidence {
        ended: false,
        not_ended: "its run is open".to_string(),
        ..removable(HARP)
    };
    let code = |session: &mut Session, evidence, even_if_live| {
        session.run(remove(evidence, even_if_live)).unwrap_err().0
    };
    assert_eq!(
        code(&mut session, live.clone(), false),
        "sessions-session-live"
    );
    let kept = RemovalEvidence {
        kept: true,
        ..live.clone()
    };
    assert_eq!(
        code(&mut session, kept, true),
        "sessions-session-kept",
        "--even-if-live passes the lock, never keep"
    );
    let retained = RemovalEvidence {
        retained: "it ended an hour ago".to_string(),
        ..removable(HARP)
    };
    assert_eq!(
        code(&mut session, retained, false),
        "sessions-within-retention"
    );
    let spared = RemovalEvidence {
        spared: 1,
        ..removable(HARP)
    };
    assert_eq!(code(&mut session, spared, false), "sessions-keeps-session");
    assert_eq!(open(&session), None, "nothing refused is intended");
    let anyway = session.run(remove(live, true)).unwrap();
    assert_eq!(anyway.len(), 1, "--even-if-live removes it anyway");
}

/// The open removal round-trips through the state's wire message.
#[test]
fn test_the_open_removal_round_trips_through_the_wire() {
    let session = SessionState {
        removal: Some(OpenRemoval {
            request_id: "r-1".to_string(),
            harp: HARP.to_string(),
            steps: vec!["trash".to_string()],
            done: 1,
        }),
        ..SessionState::default()
    };
    let wire = sessions_proto::state::v1::SessionState::from(session.clone());
    assert_eq!(wire.removal.as_ref().map(|open| open.done), Some(1));
    assert_eq!(SessionState::try_from(wire).unwrap(), session);
}

/// Pins: the word each removal step is recorded under in the intent, and the
/// order: the purge is last because it destroys the stream the record is on.
#[test]
fn test_each_removal_step_is_recorded_under_its_stored_word() {
    let words: Vec<(RemovalStep, &str)> = RemovalStep::ALL
        .iter()
        .map(|step| (*step, step.word()))
        .collect();
    assert_eq!(
        words,
        [
            (RemovalStep::Worktrees, "worktrees"),
            (RemovalStep::Trash, "trash"),
            (RemovalStep::PurgeTrash, "purge_trash"),
            (RemovalStep::PurgeStreams, "purge"),
        ]
    );
    assert!(RemovalStep::ALL[..3].iter().all(|step| step.is_recorded()));
    assert!(!RemovalStep::PurgeStreams.is_recorded());
}

/// The session's own stream refuses a removal while an incarnation is open, whatever the evidence
/// the daemon gathered said (a resume may have committed since it read the board), unless the
/// removal is the explicit override.
#[test]
fn test_a_removal_is_refused_while_the_sessions_incarnation_is_open() {
    let mut session = Session::minted();
    let (code, _) = session.run(remove(removable(HARP), false)).unwrap_err();
    assert_eq!(code, "sessions-session-live");
    assert!(session.state().removal.is_none());
    session.run(remove(removable(HARP), true)).unwrap();
    assert!(session.state().removal.is_some());
}
