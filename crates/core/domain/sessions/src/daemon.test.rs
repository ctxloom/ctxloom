//! The daemon's model on the session (D28): close, messages, clear and the
//! owner link. Each test is NEW-DESIGN, naming the decision it holds. Races
//! (two policies, a redelivery) are forced by calling the transitions in the
//! order the race would, never by waiting.

use crate::aggregate::tests::{mint, Session, HARP};
use crate::{
    AgentLaunch, Child, ChildAdmitted, ChildReleased, ClearChild, ClearRequested, CloseIntended,
    CloseSession, CodedNotice, CodedNoticeArg, Delivery, EndChild, ForgetChild, IncarnationOwed,
    LaunchChild, MessageSent, MintChild, MintSession, RecordChildLaunchFailed,
    RecordIncarnationEnded, RecordTurnRefused, RefusedTurn, ReleaseCause, SendMessage,
    SessionClosed, SessionEvent, SessionRef, SetKept, TargetTrust,
};
use crate::{Face, SenderTurn};
use crate::{IdleEvidence, CAUSE_IDLE};

/// The stream the harness addresses: root `[7; 16]`, as text.
const ME: &str = "07070707-0707-0707-0707-070707070707";
const OWNER: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
const STRANGER: &str = "0b0b0b0b-0b0b-0b0b-0b0b-0b0b0b0b0b0b";
const CHILD: &str = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";

fn at(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

/// A child session: minted for `OWNER`, at depth 1.
fn child() -> Session {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(at(OWNER)),
            depth: 1,
            ..mint(HARP)
        })
        .unwrap();
    session
}

/// A child whose first run the session has seen enqueued: a message sent to it
/// goes to that run.
fn running_child() -> Session {
    let mut session = child();
    session.fact(enqueued(1), "run-enqueued:s:1");
    session
}

fn close(requester: Option<&str>) -> CloseSession {
    CloseSession {
        cause: "done".to_string(),
        requester: requester.map(at),
        idle: None,
    }
}

/// The daemon's idle close of the session minted at incarnation 1.
fn idle_close(incarnation: u32) -> CloseSession {
    CloseSession {
        cause: CAUSE_IDLE.to_string(),
        requester: None,
        idle: Some(IdleEvidence {
            idle_since: angzarr_embedded::Timestamp {
                seconds: 50,
                nanos: 0,
            },
            period_seconds: 3600,
            incarnation,
            owner_ended: false,
        }),
    }
}

fn every_delivery() -> Vec<Delivery> {
    vec![
        Delivery::Wake,
        Delivery::Steer,
        Delivery::Interrupt,
        Delivery::Urgent,
    ]
}

fn send(id: &str, delivery: Delivery, requester: Option<&str>) -> SendMessage {
    SendMessage {
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        requester: requester.map(at),
        in_reply_to: None,
        record_unwakeable: false,
        sender_turn: None,
        notice_of: None,
    }
}

fn clear(requester: Option<&str>) -> ClearChild {
    ClearChild {
        clear_id: "c1".to_string(),
        requester: requester.map(at),
    }
}

fn launch(child: &str, requester: Option<&str>) -> LaunchChild {
    LaunchChild {
        child_project_id: "calm-otter".to_string(),
        child_session: child.to_string(),
        child_root: format!("/work/proj/wt-{child}"),
        trust: TargetTrust {
            same_project: true,
            trusted: false,
        },
        delegation_limit: 4,
        requester: requester.map(at),
        runtime: "host".to_string(),
        workspace: "none".to_string(),
        harp: "brisk-wren".to_string(),
        output_dir: "/out".to_string(),
        launch: Some(sealed_launch()),
    }
}

/// The sealed launch a caller's `LaunchChild` carries once the daemon has
/// sealed its environment: no value in it is plain.
fn sealed_launch() -> AgentLaunch {
    AgentLaunch {
        owner: Some(at(OWNER)),
        harp: "brisk-wren".to_string(),
        engine: "claude-code".to_string(),
        agent: "reviewer".to_string(),
        prompt: "port it".to_string(),
        env: vec![crate::ChildEnvEntry {
            name: "ANTHROPIC_API_KEY".to_string(),
            sealed: b"sealed-to-the-projects-key".to_vec(),
            plain: String::new(),
        }],
        settings_places: vec![crate::ChildEnvEntry {
            name: "CLAUDE_CONFIG_DIR".to_string(),
            plain: "/home/alice/.claude".to_string(),
            sealed: Vec::new(),
        }],
        title: Some("port it".to_string()),
        runtime: "host".to_string(),
        workspace: "none".to_string(),
        grant: Some(crate::owned_child_grant()),
        ..AgentLaunch::default()
    }
}

fn ended(incarnation: u32) -> RecordIncarnationEnded {
    RecordIncarnationEnded {
        incarnation,
        cause: "runner-exit".to_string(),
        unfinished: Vec::new(),
        unfinished_messages: Vec::new(),
        failure: None,
    }
}

// ----------------------------------------------------------------- close

/// An idle close on its evidence records the close with cause `idle`, and the
/// evidence on the event so the log shows why.
#[test]
fn test_idle_evidence_closes_with_cause_idle_and_records_the_evidence() {
    let mut session = Session::minted();
    let events = session.run(idle_close(1)).unwrap();
    let [SessionEvent::SessionClosed(closed)] = events.as_slice() else {
        panic!("one close, got {events:?}");
    };
    assert_eq!(closed.cause, "idle");
    assert_eq!(closed.idle_since.map(|at| at.seconds), Some(50));
    assert_eq!(closed.idle_period_seconds, Some(3600));
    assert!(session.state().closed);
    assert_eq!(session.state().closed_cause, "idle");
}

/// An idle close of a closed session records nothing, as every close.
#[test]
fn test_an_idle_close_of_a_closed_session_records_nothing() {
    let mut session = Session::minted();
    session.run(close(None)).unwrap();
    assert!(session.run(idle_close(1)).unwrap().is_empty());
    assert_eq!(session.state().closed_cause, "done");
}

/// The pin is the aggregate's own state: a kept session refuses an idle close
/// however the runner came to send it, and stays open.
#[test]
fn test_a_kept_session_refuses_an_idle_close() {
    let mut session = Session::minted();
    session.run(SetKept { kept: true }).unwrap();
    let (code, args) = session.run(idle_close(1)).unwrap_err();
    assert_eq!(code, "sessions-session-kept");
    assert_eq!(args["harp"], HARP);
    assert!(!session.state().closed);
}

/// Only an idle close is refused by the pin: the human's close of a kept
/// session still closes it.
#[test]
fn test_a_kept_session_is_still_closed_by_the_user() {
    let mut session = Session::minted();
    session.run(SetKept { kept: true }).unwrap();
    assert_eq!(session.run(close(None)).unwrap().len(), 1);
}

/// Stale evidence loses: the session moved to another incarnation after the
/// daemon looked, so it was not idle and the close records nothing.
#[test]
fn test_stale_idle_evidence_records_nothing() {
    let mut session = Session::minted();
    assert!(session.run(idle_close(0)).unwrap().is_empty());
    assert!(!session.state().closed);
    assert!(session.run(idle_close(2)).unwrap().is_empty());
    assert!(!session.state().closed);
}

/// An old `SessionClosed`, written before the evidence fields, still folds:
/// the optional fields are additive and read as absent.
#[test]
fn test_a_session_closed_without_idle_fields_still_folds() {
    let old = SessionClosed {
        cause: "done".to_string(),
        harp: HARP.to_string(),
        ..SessionClosed::default()
    };
    let mut session = Session::minted();
    session.given([SessionEvent::SessionClosed(old)]);
    assert!(session.state().closed);
}

/// K1: a close is terminal, recorded once with its cause.
#[test]
fn a_close_records_the_session_closed_and_a_second_records_nothing() {
    let mut session = Session::minted();
    let events = session.run(close(None)).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::SessionClosed(SessionClosed {
            cause: "done".to_string(),
            requester: None,
            children: Vec::new(),
            open_incarnation: Some(1),
            harp: HARP.to_string(),
            owner: None,
            project_id: "calm-otter".to_string(),
            idle_since: None,
            idle_period_seconds: None,
        })]
    );
    let state = session.state();
    assert!(state.closed);
    assert_eq!(state.closed_cause, "done");
    assert!(session.run(close(None)).unwrap().is_empty());
}

/// A close records who asked, so the owner that closed its own child is not
/// told of it: the owner's address on the event and in the state, and the
/// user's (no requester) as none.
#[test]
fn a_close_records_who_asked_for_it() {
    let mut owned = child();
    let events = owned.run(close(Some(OWNER))).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::SessionClosed(SessionClosed {
            cause: "done".to_string(),
            requester: Some(at(OWNER)),
            children: Vec::new(),
            open_incarnation: Some(1),
            harp: HARP.to_string(),
            owner: Some(at(OWNER)),
            project_id: "calm-otter".to_string(),
            idle_since: None,
            idle_period_seconds: None,
        })]
    );
    assert_eq!(owned.state().closed_by, Some(at(OWNER)));
    let mut user = Session::minted();
    user.run(close(None)).unwrap();
    assert_eq!(user.state().closed_by, None);
}

/// A close of a stream with no session is refused.
#[test]
fn a_close_of_a_stream_holding_no_session_is_refused() {
    let mut session = Session::new();
    let (code, _) = session.run(close(None)).unwrap_err();
    assert_eq!(code, "sessions-no-session");
}

/// S-f, D25: the child's owner may close it; any other session may not; the
/// user (no session requester) may.
#[test]
fn a_child_is_closed_by_its_owner_or_the_user_and_by_no_other_session() {
    let mut refused = child();
    let (code, args) = refused.run(close(Some(STRANGER))).unwrap_err();
    assert_eq!(code, "sessions-not-owner");
    assert_eq!(args["requester"], STRANGER);
    assert!(!refused.state().closed);

    let mut by_owner = child();
    assert_eq!(by_owner.run(close(Some(OWNER))).unwrap().len(), 1);
    let mut by_user = child();
    assert_eq!(by_user.run(close(None)).unwrap().len(), 1);
}

/// S-f: a top-level session has no owner, so no session requester may close
/// it, itself included (the human closes it).
#[test]
fn a_top_level_session_is_closed_by_the_user_alone() {
    let mut session = Session::minted();
    let (code, _) = session.run(close(Some(ME))).unwrap_err();
    assert_eq!(code, "sessions-not-owner");
}

/// K1: nothing is sent, cleared or launched on a closed session.
#[test]
fn a_closed_session_takes_no_message_clear_or_child() {
    let mut session = Session::minted();
    session.run(close(None)).unwrap();
    for (code, refused) in [
        (
            "sessions-session-closed",
            session.run(send("m1", Delivery::Wake, None)).unwrap_err(),
        ),
        (
            "sessions-session-closed",
            session.run(clear(None)).unwrap_err(),
        ),
        (
            "sessions-owner-closed",
            session.run(launch(CHILD, None)).unwrap_err(),
        ),
    ] {
        assert_eq!(refused.0, code);
        assert_eq!(refused.1["harp"], HARP);
    }
}

// --------------------------------------------------------- stop (S-f)

// ------------------------------------------------------------- messages

/// D12, D28: one message type; it records its id, delivery, text and sender.
#[test]
fn a_message_records_its_id_delivery_text_and_sender() {
    let mut session = running_child();
    let events = session
        .run(send("m1", Delivery::Wake, Some(OWNER)))
        .unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::MessageSent(MessageSent {
            message_id: "m1".to_string(),
            delivery: Delivery::Wake,
            text: "text of m1".to_string(),
            sender: Some(at(OWNER)),
            in_reply_to: None,
            // A minted child has its first incarnation open.
            run: 1,
            face: Face::Driven,
            engine: "claude-code".to_string(),
            sender_turn: None,
            settled: false,
            requested: None,
        })]
    );
}

/// The turn the daemon stamped on a send is recorded with the message, and a
/// send with none records none.
#[test]
fn a_message_records_the_turn_its_sender_was_in() {
    let mut session = child();
    let stamped = SendMessage {
        sender_turn: Some(SenderTurn {
            incarnation: 2,
            turn: 7,
        }),
        ..send("m1", Delivery::Wake, Some(OWNER))
    };
    let events = session.run(stamped).unwrap();
    let [SessionEvent::MessageSent(sent)] = events.as_slice() else {
        panic!("one MessageSent expected: {events:?}");
    };
    assert_eq!(
        sent.sender_turn,
        Some(SenderTurn {
            incarnation: 2,
            turn: 7
        })
    );
}

/// A message `OWNER` sent in `turn` of its incarnation 1, as the daemon
/// stamps it, or with no stamp.
fn heard(id: &str, turn: Option<u64>) -> SessionEvent {
    SessionEvent::MessageSent(MessageSent {
        message_id: id.to_string(),
        delivery: Delivery::Wake,
        text: "done".to_string(),
        sender: Some(at(OWNER)),
        in_reply_to: None,
        run: 1,
        face: Face::Driven,
        engine: "claude-code".to_string(),
        sender_turn: turn.map(|turn| SenderTurn {
            incarnation: 1,
            turn,
        }),
        settled: false,
        requested: None,
    })
}

/// A notice (a daemon wake) of `OWNER`'s `turn` of incarnation 1.
fn notice_of(id: &str, turn: u64) -> SendMessage {
    SendMessage {
        notice_of: Some(crate::ChildTurn {
            session: OWNER.to_string(),
            incarnation: 1,
            turn,
        }),
        record_unwakeable: true,
        ..send(id, Delivery::Wake, None)
    }
}

/// A notice of a turn that already sent the session a message is recorded as
/// nothing: that message told it.
#[test]
fn a_notice_of_a_turn_that_sent_the_session_a_message_records_nothing() {
    let mut session = child();
    session.given([heard("r1", Some(3))]);
    assert_eq!(session.run(notice_of("notice:1", 3)).unwrap(), vec![]);
}

/// A turn that sent nothing, another turn's message, an unstamped message
/// and a message of another sender each leave the notice recorded: the
/// session is told the child went quiet.
#[test]
fn a_notice_of_a_turn_that_sent_it_nothing_is_recorded() {
    let mut silent = child();
    assert_eq!(silent.run(notice_of("notice:1", 3)).unwrap().len(), 1);
    let mut other_turn = child();
    other_turn.given([heard("r1", Some(4))]);
    assert_eq!(other_turn.run(notice_of("notice:1", 3)).unwrap().len(), 1);
    let mut unstamped = child();
    unstamped.given([heard("r1", None)]);
    assert_eq!(unstamped.run(notice_of("notice:1", 3)).unwrap().len(), 1);
}

/// A notice with no turn named (a run's end, a title failure) is recorded
/// whatever the session has heard.
#[test]
fn a_notice_naming_no_turn_is_recorded_whatever_the_session_heard() {
    let mut session = child();
    session.given([heard("r1", Some(3))]);
    let plain = SendMessage {
        record_unwakeable: true,
        ..send("notice:run", Delivery::Wake, None)
    };
    assert_eq!(session.run(plain).unwrap().len(), 1);
}

/// A notice that is recorded and sent again, under its key, is a DUPLICATE.
#[test]
fn a_notice_sent_again_records_once() {
    let mut session = child();
    let notice = notice_of("notice:1", 3);
    let first = session.keyed(&notice, "notice:1").unwrap();
    assert_eq!(first.map(|events| events.len()), Some(1));
    assert_eq!(session.keyed(&notice, "notice:1").unwrap(), None);
}

/// A message to a session whose open incarnation's run it has seen enqueued
/// records that run; one to an idle session, or to a run not yet enqueued,
/// records `run: 0` (and the idle one owes the next incarnation).
#[test]
fn a_message_records_the_incarnation_open_when_it_was_decided() {
    let mut session = child();
    session.fact(ended(1), "end:s:1");
    let events = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.run == 0),
        "{events:?}"
    );
    assert!(
        matches!(&events[1], SessionEvent::IncarnationOwed(_)),
        "{events:?}"
    );
    // Incarnations 2 and 3 are owed in turn; message each time one is open.
    session.fact(ended(2), "end:s:2");
    session.run(send("m2", Delivery::Wake, None)).unwrap();
    session.fact(ended(3), "end:s:3");
    let events = session.run(send("m3", Delivery::Wake, None)).unwrap();
    assert_eq!(session.state().open_incarnation, Some(4));
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.run == 0),
        "{events:?}"
    );
    // Once the session has seen incarnation 4's run enqueued, a message names it.
    session.fact(enqueued(4), "run-enqueued:s:4");
    let events = session.run(send("m4", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.run == 4),
        "{events:?}"
    );
}

/// A primary records `TERMINAL`; a session with an owner records `DRIVEN`.
#[test]
fn a_message_records_the_face_of_its_addressee() {
    let mut primary = Session::minted_on("claude-code");
    let events = primary.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.face == Face::Terminal),
        "{events:?}"
    );
    let events = child().run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.face == Face::Driven),
        "{events:?}"
    );
}

/// D11, S-f: a steer, an urgent and an interrupt act on the target's running
/// turn, so only the owner and the user send them.
#[test]
fn a_steer_urgent_or_interrupt_from_a_session_that_is_not_the_owner_is_refused() {
    for delivery in [Delivery::Steer, Delivery::Urgent, Delivery::Interrupt] {
        let mut session = child();
        let (code, _) = session
            .run(send("m1", delivery, Some(STRANGER)))
            .unwrap_err();
        assert_eq!(code, "sessions-not-owner", "{delivery:?}");
        let mut top = Session::minted();
        let (code, _) = top.run(send("m1", delivery, Some(OWNER))).unwrap_err();
        assert_eq!(code, "sessions-not-owner", "{delivery:?}");
    }
}

/// The owner and the user may send each mode.
#[test]
fn the_owner_and_the_user_may_steer_urgent_and_interrupt() {
    for delivery in [Delivery::Steer, Delivery::Urgent, Delivery::Interrupt] {
        let mut session = child();
        assert!(session.run(send("m1", delivery, Some(OWNER))).is_ok());
        let mut session = child();
        assert!(session.run(send("m1", delivery, None)).is_ok());
    }
}

/// A WAKE may come from any session, recording its sender.
#[test]
fn a_wake_from_any_session_is_recorded_with_its_sender() {
    let mut session = child();
    let woken = session
        .run(send("m2", Delivery::Wake, Some(STRANGER)))
        .unwrap();
    assert!(
        matches!(
            woken.first(),
            Some(SessionEvent::MessageSent(sent))
                if sent.delivery == Delivery::Wake && sent.sender == Some(at(STRANGER))
        ),
        "{woken:?}"
    );
}

/// A message to a stream with no session is refused.
#[test]
fn a_message_to_a_stream_holding_no_session_is_refused() {
    let mut session = Session::new();
    let (code, _) = session.run(send("m1", Delivery::Wake, None)).unwrap_err();
    assert_eq!(code, "sessions-no-session");
}

/// A delivery the session's engine cannot honour exactly is recorded as the nearest less urgent
/// kind it can (opencode has no urgent: a steer), with what was asked kept beside it; one it can
/// honour is recorded as asked, with nothing beside it.
#[test]
fn a_delivery_the_engine_cannot_honour_is_recorded_as_the_nearest_it_can() {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(at(OWNER)),
            depth: 1,
            engine: "opencode".to_string(),
            ..mint(HARP)
        })
        .unwrap();
    let events = session.run(send("m1", Delivery::Urgent, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m)
            if m.delivery == Delivery::Steer && m.requested == Some(Delivery::Urgent)),
        "{events:?}"
    );
    let events = session.run(send("m2", Delivery::Interrupt, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m)
            if m.delivery == Delivery::Interrupt && m.requested.is_none()),
        "{events:?}"
    );
}

/// An engine with no child adapter takes not even a wake, so a delivery to it has nothing to be
/// lowered to and is refused, naming the mode, the engine and what it takes.
#[test]
fn a_delivery_to_an_engine_that_takes_nothing_is_refused() {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(at(OWNER)),
            depth: 1,
            engine: "mock".to_string(),
            ..mint(HARP)
        })
        .unwrap();
    let (code, args) = session.run(send("m1", Delivery::Urgent, None)).unwrap_err();
    assert_eq!(code, "sessions-delivery-unsupported");
    assert_eq!(args["delivery"], "urgent");
    assert_eq!(args["engine"], "mock");
}

/// The degrade is one function over the neutral order wake < steer < urgent < interrupt: the
/// nearest less urgent kind taken, never a more urgent one, none when not even a wake is taken.
#[test]
fn a_delivery_is_lowered_to_the_nearest_less_urgent_kind_taken_and_never_raised() {
    use crate::degraded;
    use Delivery::{Interrupt, Steer, Urgent, Wake};
    let cases: [(Delivery, &[Delivery], Option<Delivery>); 11] = [
        (Urgent, &[Wake, Steer, Interrupt], Some(Steer)),
        (Steer, &[Wake, Interrupt], Some(Wake)),
        (Urgent, &[Wake, Interrupt], Some(Wake)),
        (Interrupt, &[Wake, Steer, Urgent], Some(Urgent)),
        (Interrupt, &[Wake, Steer], Some(Steer)),
        (Interrupt, &[Wake], Some(Wake)),
        (
            Interrupt,
            &[Wake, Steer, Urgent, Interrupt],
            Some(Interrupt),
        ),
        (Wake, &[Wake], Some(Wake)),
        (Steer, &[Wake, Interrupt, Urgent], Some(Wake)),
        (Urgent, &[], None),
        (Wake, &[Steer], None),
    ];
    for (asked, takes, expected) in cases {
        assert_eq!(degraded(asked, takes), expected, "{asked:?} on {takes:?}");
    }
}

/// What each hosted engine does with each kind sent to it: claude-code takes all four as asked;
/// opencode, with no urgent, takes an urgent as a steer and the rest as asked.
#[test]
fn each_engine_lowers_each_kind_to_the_nearest_it_takes() {
    use crate::{degraded, engine_deliveries};
    let every = [
        Delivery::Wake,
        Delivery::Steer,
        Delivery::Urgent,
        Delivery::Interrupt,
    ];
    for (engine, urgent) in [
        ("claude-code", Delivery::Urgent),
        ("opencode", Delivery::Steer),
    ] {
        let takes = engine_deliveries(engine);
        for asked in every {
            let expected = if asked == Delivery::Urgent {
                urgent
            } else {
                asked
            };
            assert_eq!(degraded(asked, takes), Some(expected), "{engine} {asked:?}");
        }
    }
}

/// OD-58: a child on an engine with a child adapter (claude-code, opencode)
/// takes what the adapter does; one on any other engine nothing. A primary
/// takes a wake only while a watch of it is open (the terminal wake, owner
/// ruling 2026-11-18), never the rest.
#[test]
fn the_deliveries_a_session_takes() {
    use crate::{takes, SessionState};
    let mut child = SessionState {
        engine: "claude-code".to_string(),
        owner: Some(at(OWNER)),
        ..SessionState::default()
    };
    assert_eq!(
        takes(&child),
        [
            Delivery::Wake,
            Delivery::Steer,
            Delivery::Urgent,
            Delivery::Interrupt
        ]
    );
    child.engine = "opencode".to_string();
    assert_eq!(
        takes(&child),
        [Delivery::Wake, Delivery::Steer, Delivery::Interrupt],
        "opencode has no urgent"
    );
    child.engine = "mock".to_string();
    assert!(takes(&child).is_empty(), "no child adapter");
    let mut primary = SessionState {
        engine: "claude-code".to_string(),
        ..SessionState::default()
    };
    assert_eq!(
        takes(&primary),
        [Delivery::Wake, Delivery::Steer, Delivery::Urgent],
        "claude's terminal: no interrupt"
    );
    primary.engine = "opencode".to_string();
    assert_eq!(
        takes(&primary),
        [Delivery::Wake],
        "opencode's terminal takes a wake only"
    );
    primary.engine = String::new();
    assert!(takes(&primary).is_empty(), "no engine");
}

/// The daemon's own notice (`SendMessage.record_unwakeable`) reaches every
/// primary, and a child only as its engine takes a wake.
#[test]
fn a_daemons_notice_is_told_to_every_primary_and_to_a_child_that_takes_a_wake() {
    use crate::{told_by_the_daemon, SessionState};
    let primary = SessionState {
        engine: "claude-code".to_string(),
        ..SessionState::default()
    };
    assert_eq!(told_by_the_daemon(&primary), [Delivery::Wake]);
    let mut child = SessionState {
        engine: "claude-code".to_string(),
        owner: Some(at(OWNER)),
        ..SessionState::default()
    };
    assert_eq!(told_by_the_daemon(&child), crate::takes(&child));
    child.engine = "mock".to_string();
    assert!(told_by_the_daemon(&child).is_empty(), "no child adapter");
}

/// A primary the mint named no engine takes nothing: every delivery is
/// refused as not wakeable.
#[test]
fn a_primary_with_no_engine_takes_no_delivery() {
    let mut unwakeable = Session::minted_on("");
    for delivery in every_delivery() {
        let (code, args) = unwakeable.run(send("m1", delivery, None)).unwrap_err();
        assert_eq!(code, "sessions-not-wakeable", "{delivery:?}");
        assert_eq!(args["harp"], HARP);
    }
}

/// A primary takes a wake whatever its engine (claude-code
/// or opencode): its run's feed holds the turn until a client attaches, so
/// acceptance does not wait on one. What else it takes is its terminal's: claude's takes a steer
/// and an urgent too (each a priority on its socket), and no interrupt, which is recorded as an
/// urgent with what was asked beside it (so the sender is told); opencode's terminal takes a wake
/// only, so the rest are lowered to it.
#[test]
fn a_primary_takes_a_wake_with_no_watch_open() {
    for engine in ["claude-code", "opencode"] {
        let mut unwatched = Session::minted_on(engine);
        let events = unwatched.run(send("m1", Delivery::Wake, None)).unwrap();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::MessageSent(m) if m.message_id == "m1")),
            "{engine}: {events:?}"
        );
    }
    let lowered = |engine: &str, asked: Delivery| {
        let mut primary = Session::minted_on(engine);
        match &primary.run(send("m", asked, None)).unwrap()[0] {
            SessionEvent::MessageSent(m) => (m.delivery, m.requested),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        lowered("claude-code", Delivery::Steer),
        (Delivery::Steer, None)
    );
    assert_eq!(
        lowered("claude-code", Delivery::Urgent),
        (Delivery::Urgent, None)
    );
    assert_eq!(
        lowered("claude-code", Delivery::Interrupt),
        (Delivery::Urgent, Some(Delivery::Interrupt)),
        "a terminal offers no interrupt"
    );
    assert_eq!(
        lowered("opencode", Delivery::Steer),
        (Delivery::Wake, Some(Delivery::Steer))
    );
}

/// A daemon's notice (`record_unwakeable`) to a primary that names no engine
/// is recorded as pending with no run owed.
#[test]
fn a_daemon_notice_to_an_engineless_primary_is_recorded_without_a_run() {
    let mut unwatched = Session::minted_on("");
    let notice = SendMessage {
        record_unwakeable: true,
        ..send("notice:1", Delivery::Wake, None)
    };
    let events = unwatched.run(notice).unwrap();
    assert_eq!(events.len(), 1, "no incarnation owed: {events:?}");
    assert!(matches!(&events[0], SessionEvent::MessageSent(m) if m.message_id == "notice:1"));
}

/// The no-wake path is the daemon's notices' alone, and a wake's only: the
/// flag on any other delivery, or its absence, leaves the refusal.
#[test]
fn record_unwakeable_reaches_only_a_wake_and_only_when_set() {
    let mut unwatched = Session::minted_on("");
    for delivery in [Delivery::Steer, Delivery::Urgent, Delivery::Interrupt] {
        let flagged = SendMessage {
            record_unwakeable: true,
            ..send("m1", delivery, None)
        };
        let (code, _) = unwatched.run(flagged).unwrap_err();
        assert_eq!(code, "sessions-not-wakeable", "{delivery:?}");
    }
    let (code, _) = unwatched
        .run(send("m2", Delivery::Wake, Some(OWNER)))
        .unwrap_err();
    assert_eq!(code, "sessions-not-wakeable", "an agent's wake, unflagged");
}

/// M2: a wake to an open session with no open incarnation owes the next one
/// in the same decision.
#[test]
fn a_wake_to_a_session_with_no_run_open_owes_the_next_incarnation() {
    let mut session = child();
    session.fact(ended(1), "end:s:1");
    let events = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(matches!(&events[0], SessionEvent::MessageSent(m) if m.message_id == "m1"));
    assert_eq!(
        events[1],
        SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "wake".to_string(),
            runtime: String::new(),
        })
    );
    let state = session.state();
    assert_eq!(
        state.unhanded.len(),
        1,
        "the message waits for the owed run's enqueue, which hands it"
    );
    assert_eq!((state.incarnation, state.open_incarnation), (2, Some(2)));
    // A second wake finds the incarnation owed: nothing more is owed.
    let events = session.run(send("m2", Delivery::Wake, None)).unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
}

/// M2: a wake, a steer, an urgent and an interrupt each start a turn when the
/// session is idle, so each owes the next incarnation to a session with none
/// open; one to a session with its run open owes nothing.
#[test]
fn every_delivery_to_an_idle_session_owes_an_incarnation() {
    let mut open = running_child();
    assert_eq!(open.run(send("m1", Delivery::Wake, None)).unwrap().len(), 1);

    for delivery in every_delivery() {
        let mut idle = child();
        idle.fact(ended(1), "end:s:1");
        assert_eq!(
            idle.run(send("m1", delivery, None)).unwrap().len(),
            2,
            "{delivery:?} owes its next incarnation"
        );
    }
}

/// D28: the command id is derived from the message id, so a redelivery of the
/// same message is DUPLICATE, and another message is not.
#[test]
fn a_message_redelivered_under_its_id_is_a_duplicate() {
    let mut session = child();
    let message = send("m1", Delivery::Wake, None);
    let first = session.keyed(&message, "m1").unwrap();
    assert_eq!(first.map(|events| events.len()), Some(1));
    assert_eq!(session.keyed(&message, "m1").unwrap(), None, "a duplicate");
    let other = send("m2", Delivery::Wake, None);
    assert_eq!(
        session.keyed(&other, "m2").unwrap().map(|e| e.len()),
        Some(1)
    );
}

/// A message id the session already recorded is one message: a second send
/// under a NEW command id records nothing, whether the first is still pending
/// or was delivered since. (An idempotent receiver: the repeat is ignored,
/// not refused, so a retrying sender sees success.)
#[test]
fn test_message_id_sent_twice_under_new_command_ids_is_one_message() {
    let mut session = child();
    let first = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(first[0], SessionEvent::MessageSent(_)),
        "{first:?}"
    );
    assert!(
        session
            .run(send("m1", Delivery::Wake, None))
            .unwrap()
            .is_empty(),
        "a repeat while pending"
    );
    assert!(
        session
            .run(send("m1", Delivery::Steer, Some(OWNER)))
            .unwrap()
            .is_empty(),
        "a repeat, even by another delivery"
    );
    assert_eq!(session.state().sent_messages, ["m1"]);
}

/// A repeated message id owes no second incarnation either: the first send to
/// a session with none open owed one, and the repeat records neither event.
#[test]
fn test_repeated_message_id_owes_no_second_incarnation() {
    let mut session = child();
    session.fact(ended(1), "end:s:1");
    let first = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(first
        .iter()
        .any(|e| matches!(e, SessionEvent::IncarnationOwed(_))));
    assert!(session
        .run(send("m1", Delivery::Wake, None))
        .unwrap()
        .is_empty());
}

const RUN: &str = "0d0d0d0d-0d0d-0d0d-0d0d-0d0d0d0d0d0d";

fn refused(id: &str, run: &str) -> RecordTurnRefused {
    RecordTurnRefused {
        message_id: id.to_string(),
        run: run.to_string(),
        reason: "RunIsEnded".to_string(),
        delivery: Delivery::Wake,
        sender: None,
        undeliverable: false,
        retry: false,
    }
}

/// A run's refusal of a message's turn is recorded against the message, which
/// stays pending: it is not lost, and the next delivery still has it.
#[test]
fn test_turn_refused_is_recorded_and_the_message_stays_pending() {
    let mut session = running_child();
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    let events = session.fact(refused("m1", RUN), "turn-refused:s:m1:1");
    assert_eq!(
        events,
        vec![SessionEvent::HandRefused(crate::HandRefused {
            refused: crate::HandRefusedRefused::Turn(RefusedTurn {
                message_id: "m1".to_string(),
                run: RUN.to_string(),
                reason: "RunIsEnded".to_string(),
                delivery: Delivery::Wake,
                sender: None,
                undeliverable: false,
                retry: false,
            }),
        })]
    );
    let state = session.state();
    let held: Vec<&str> = state
        .unhanded
        .iter()
        .map(|m| m.message_id.as_str())
        .collect();
    assert_eq!(held, ["m1"], "the refused message is held for the next run");
}

/// A refused turn that was a retry of a lost one is held again as a retry, so the run that takes
/// it is told it is one.
#[test]
fn test_a_refused_retry_is_held_again_as_a_retry() {
    let mut session = running_child();
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    let events = session.fact(
        RecordTurnRefused {
            retry: true,
            ..refused("m1", RUN)
        },
        "turn-refused:s:m1:1",
    );
    assert!(
        matches!(&events[..], [SessionEvent::HandRefused(crate::HandRefused {
            refused: crate::HandRefusedRefused::Turn(r),
        })] if r.retry),
        "{events:?}"
    );
    let state = session.state();
    let held: Vec<(&str, bool)> = state
        .unhanded
        .iter()
        .map(|m| (m.message_id.as_str(), m.retry))
        .collect();
    assert_eq!(held, [("m1", true)]);
}

/// A message the run's feed gave up on is recorded undeliverable, and the session does not hold
/// it again: it is never handed to another run.
#[test]
fn test_an_undeliverable_message_is_recorded_and_never_held_again() {
    let mut session = running_child();
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    let events = session.fact(
        RecordTurnRefused {
            undeliverable: true,
            ..refused("m1", RUN)
        },
        "turn-refused:s:m1:1",
    );
    assert!(
        matches!(&events[..], [SessionEvent::HandRefused(crate::HandRefused {
            refused: crate::HandRefusedRefused::Turn(r),
        })] if r.message_id == "m1" && r.undeliverable),
        "{events:?}"
    );
    assert!(
        session.state().unhanded.is_empty(),
        "an undeliverable message is held for no run"
    );
}

/// A refusal of a message that the session already holds for its next run means nothing, and
/// records nothing (one of a message never sent is a `Bug`: `fact_sweep.test.rs`).
#[test]
fn test_turn_refused_for_a_message_not_pending_records_nothing() {
    let mut session = running_child();
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert_eq!(
        session
            .fact(refused("m1", RUN), "turn-refused:s:m1:1")
            .len(),
        1,
        "a sent message not held yet is held by its refusal"
    );
    assert!(
        session
            .fact(refused("m1", RUN), "turn-refused:s:m1:2")
            .is_empty(),
        "already held for the next run"
    );
}

/// The command id is a pure function of its key: equal keys give equal ids and
/// different keys different ones.
#[test]
fn a_command_id_is_a_pure_function_of_its_key() {
    assert_eq!(crate::command_id("send:m1"), crate::command_id("send:m1"));
    assert_ne!(crate::command_id("send:m1"), crate::command_id("send:m2"));
}

// ---------------------------------------------------------------- clear

/// M1: a clear is requested of a child by its owner (or the user).
#[test]
fn a_clear_is_requested_by_the_owner_and_refused_from_another_session() {
    let mut session = running_child();
    assert_eq!(
        session.run(clear(Some(OWNER))).unwrap(),
        vec![
            SessionEvent::ClearRequested(ClearRequested {
                clear_id: "c1".to_string()
            }),
            SessionEvent::HandedOver(crate::HandedOver {
                run: 1,
                engine: "claude-code".to_string(),
                messages: Vec::new(),
                clear_ids: vec!["c1".to_string()],
            }),
        ],
        "a clear owed a runner-hosted engine is handed to its run to queue"
    );
    let (code, _) = session.run(clear(Some(STRANGER))).unwrap_err();
    assert_eq!(code, "sessions-not-owner");
    let mut none = Session::new();
    let (code, _) = none.run(clear(None)).unwrap_err();
    assert_eq!(code, "sessions-no-session");
}

/// A repurpose of `requester`'s asking: one command, clear `c1`, the title `new task`, and the
/// wake `m1`.
fn repurpose(requester: Option<&str>) -> crate::RepurposeChild {
    crate::RepurposeChild {
        clear_id: "c1".to_string(),
        title: "new task".to_string(),
        message_id: "m1".to_string(),
        text: "the new task".to_string(),
        requester: requester.map(at),
    }
}

/// A child repurposed by its owner is cleared, titled and given its task in ONE decision: the
/// clear first, handed to the run, then the title, then the task to the same run, behind the
/// clear in its queue.
#[test]
fn test_a_repurpose_clears_titles_and_sends_in_one_decision() {
    let mut session = running_child();
    let events = session.run(repurpose(Some(OWNER))).unwrap();
    assert!(
        matches!(
            &events[..],
            [
                SessionEvent::ClearRequested(c),
                SessionEvent::HandedOver(h),
                SessionEvent::TitleSet(t),
                SessionEvent::MessageSent(m),
            ] if c.clear_id == "c1" && h.clear_ids == ["c1"]
                && t.title == "new task" && !t.generated
                && m.message_id == "m1" && m.text == "the new task" && m.delivery == Delivery::Wake
        ),
        "{events:?}"
    );
    assert_eq!(session.state().title, "new task");
}

/// A repurpose that cannot proceed writes nothing, whichever of its three parts is what fails:
/// not the owner's, a closed session, a stream with no session, a delivery its engine does not
/// take. The refusal is the coded one the part would have been refused with alone.
#[test]
fn test_a_refused_repurpose_writes_nothing() {
    let mut session = running_child();
    let before = session.pages().len();
    let (code, _) = session.run(repurpose(Some(STRANGER))).unwrap_err();
    assert_eq!(code, "sessions-not-owner");
    assert_eq!(session.pages().len(), before, "nothing was written");
    assert!(session.state().clears_owed.is_empty());
    assert_ne!(session.state().title, "new task");

    let mut closed = running_child();
    closed.run(close(Some(OWNER))).unwrap();
    let before = closed.pages().len();
    let (code, _) = closed.run(repurpose(Some(OWNER))).unwrap_err();
    assert_eq!(code, "sessions-session-closed");
    assert_eq!(closed.pages().len(), before);

    let mut none = Session::new();
    let (code, _) = none.run(repurpose(None)).unwrap_err();
    assert_eq!(code, "sessions-no-session");
}

// ------------------------------------------------------------ the owner

/// D26: a mint records its owner.
#[test]
fn a_mint_records_its_owner() {
    assert_eq!(child().state().owner, Some(at(OWNER)));
    assert_eq!(Session::minted().state().owner, None);
}

/// K2: an owner admits a launch, and then holds the child.
#[test]
fn a_launch_records_the_child_on_the_owner() {
    let mut owner = Session::minted();
    let events = owner.run(launch(CHILD, Some(ME))).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::ChildAdmitted(ChildAdmitted {
            child: Some(at(CHILD)),
            child_root: format!("/work/proj/wt-{CHILD}"),
            depth: 1,
            harp: "brisk-wren".to_string(),
            output_dir: "/out".to_string(),
            owner: Some(at(ME)),
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            launch: Some(sealed_launch()),
        })]
    );
    assert_eq!(
        owner.state().children,
        vec![Child {
            session: Some(at(CHILD)),
            root: format!("/work/proj/wt-{CHILD}"),
        }]
    );
}

/// D25: only the owner session itself (or the user) launches its children.
#[test]
fn a_launch_from_another_session_is_refused() {
    let mut owner = Session::minted();
    let (code, args) = owner.run(launch(CHILD, Some(STRANGER))).unwrap_err();
    assert_eq!(code, "sessions-not-owner");
    assert_eq!(args["requester"], STRANGER);
    assert!(owner.run(launch(CHILD, None)).is_ok());
}

/// K2: nothing orchestrates a child of an owner with no run open.
#[test]
fn a_launch_by_an_owner_with_no_run_open_is_refused() {
    let mut owner = Session::minted();
    owner.fact(ended(1), "end:s:1");
    let (code, args) = owner.run(launch(CHILD, None)).unwrap_err();
    assert_eq!(code, "sessions-no-open-incarnation");
    assert_eq!(args["harp"], HARP);
}

/// K2: the owner's delegation limit, fail closed.
#[test]
fn a_launch_past_the_delegation_limit_is_refused() {
    let mut owner = Session::minted();
    let limited = |child: &str, limit: u32| LaunchChild {
        delegation_limit: limit,
        ..launch(child, None)
    };
    owner.run(limited(CHILD, 1)).unwrap();
    let (code, args) = owner.run(limited(STRANGER, 1)).unwrap_err();
    assert_eq!(code, "sessions-delegation-limit");
    assert_eq!((args["limit"].as_str(), args["open"].as_str()), ("1", "1"));
    let mut none = Session::minted();
    let (code, _) = none.run(limited(CHILD, 0)).unwrap_err();
    assert_eq!(code, "sessions-delegation-limit");
}

/// Design 8.2: a launch that names no target, because the run's stamp could
/// derive none (an unregistered project, a failed plan), is refused naming
/// the field, and nothing is recorded.
#[test]
fn a_launch_with_no_target_is_refused_naming_the_field() {
    type Blank = fn(&mut LaunchChild);
    let blanked: [(&str, Blank); 3] = [
        ("child_project_id", |l| l.child_project_id.clear()),
        ("child_root", |l| l.child_root.clear()),
        ("child_session", |l| l.child_session.clear()),
    ];
    for (field, blank) in blanked {
        let mut owner = Session::minted();
        let mut asked = launch(CHILD, None);
        blank(&mut asked);
        let (code, args) = owner.run(asked).unwrap_err();
        assert_eq!(code, "sessions-child-target-missing", "{field}");
        assert_eq!(args["field"], field);
        assert!(
            owner.state().children.is_empty(),
            "{field}: nothing recorded"
        );
    }
}

/// D26, S8: a child in another repository needs that repository trusted.
#[test]
fn a_launch_into_an_untrusted_repository_is_refused() {
    let mut owner = Session::minted();
    let elsewhere = |trusted: bool| LaunchChild {
        child_project_id: "far-heron".to_string(),
        trust: TargetTrust {
            same_project: false,
            trusted,
        },
        ..launch(CHILD, None)
    };
    let (code, args) = owner.run(elsewhere(false)).unwrap_err();
    assert_eq!(code, "sessions-untrusted-target");
    assert_eq!(args["root"], format!("/work/proj/wt-{CHILD}"));
    let events = owner.run(elsewhere(true)).unwrap();
    assert!(matches!(&events[0], SessionEvent::ChildAdmitted(c)
        if c.child.as_ref().map(|r| r.project_id.as_str()) == Some("far-heron")));
}

/// A launch the gate could not place (it left the outputs folder empty) is refused, typed, and
/// admits no child: a child is never minted with no folder or left to a config read.
#[test]
fn a_launch_with_no_outputs_folder_is_refused_unplaced_and_admits_no_child() {
    let mut owner = Session::minted();
    let (code, args) = owner
        .run(LaunchChild {
            output_dir: String::new(),
            ..launch(CHILD, None)
        })
        .unwrap_err();
    assert_eq!(code, "sessions-child-output-unplaced");
    assert_eq!(args["harp"], "brisk-wren");
    assert!(owner.state().children.is_empty());
}

/// K2, M3: the owner stops holding a child that ended, that failed to launch
/// or that is forgotten (its destroy); a child it does not hold records
/// nothing.
#[test]
fn the_owner_stops_holding_a_child_that_ended_failed_or_was_forgotten() {
    let mut owner = Session::minted();
    owner.run(launch(CHILD, None)).unwrap();
    owner.run(launch(STRANGER, None)).unwrap();
    owner.run(launch(OWNER, None)).unwrap();
    assert_eq!(owner.state().children.len(), 3);

    let events = owner
        .run(EndChild {
            child: Some(at(CHILD)),
            cause: "closed".to_string(),
        })
        .unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::ChildReleased(ChildReleased {
            child: Some(at(CHILD)),
            cause: ReleaseCause::Ended,
            detail: "closed".to_string(),
            notice: None,
            child_harp: String::new(),
        })]
    );
    let failed = owner.fact(
        RecordChildLaunchFailed {
            child: Some(at(STRANGER)),
            notice: Some(CodedNotice {
                code: "sessions-session-exists".to_string(),
                args: vec![CodedNoticeArg {
                    name: "harp".to_string(),
                    text: "brisk-copper-moth".to_string(),
                }],
            }),
            child_harp: "brisk-copper-moth".to_string(),
        },
        "launch-failed:o:s",
    );
    assert_eq!(
        failed,
        vec![SessionEvent::ChildReleased(ChildReleased {
            child: Some(at(STRANGER)),
            cause: ReleaseCause::LaunchFailed,
            detail: String::new(),
            notice: Some(CodedNotice {
                code: "sessions-session-exists".to_string(),
                args: vec![CodedNoticeArg {
                    name: "harp".to_string(),
                    text: "brisk-copper-moth".to_string(),
                }],
            }),
            child_harp: "brisk-copper-moth".to_string(),
        })]
    );
    let forgotten = owner
        .run(ForgetChild {
            child: Some(at(OWNER)),
        })
        .unwrap();
    assert_eq!(
        forgotten,
        vec![SessionEvent::ChildReleased(ChildReleased {
            child: Some(at(OWNER)),
            cause: ReleaseCause::Forgotten,
            detail: String::new(),
            notice: None,
            child_harp: String::new(),
        })]
    );
    assert!(owner.state().children.is_empty());

    // Not held any more: nothing recorded, whichever comes second (a race of
    // the child-ended and destroy policies).
    assert!(owner
        .run(ForgetChild {
            child: Some(at(CHILD)),
        })
        .unwrap()
        .is_empty());
    assert!(owner
        .run(EndChild {
            child: Some(at(OWNER)),
            cause: "closed".to_string(),
        })
        .unwrap()
        .is_empty());
    assert!(owner
        .fact(
            RecordChildLaunchFailed {
                child: Some(at(CHILD)),
                notice: Some(CodedNotice::default()),
                child_harp: String::new(),
            },
            "launch-failed:o:c",
        )
        .is_empty());
}

/// K2: a launch frees a slot when a child ends, so the limit counts the open.
#[test]
fn an_ended_child_frees_its_place_under_the_limit() {
    let mut owner = Session::minted();
    let limited = |child: &str| LaunchChild {
        delegation_limit: 1,
        ..launch(child, None)
    };
    owner.run(limited(CHILD)).unwrap();
    owner
        .run(EndChild {
            child: Some(at(CHILD)),
            cause: "closed".to_string(),
        })
        .unwrap();
    assert!(owner.run(limited(STRANGER)).is_ok());
}

/// The new state survives its wire form.
#[test]
fn the_owner_link_and_the_close_round_trip_through_the_wire_form() {
    let mut owner = child();
    owner.run(launch(CHILD, None)).unwrap();
    owner.run(close(None)).unwrap();
    let state = owner.state();
    let wire = sessions_proto::state::v1::SessionState::from(state.clone());
    assert_eq!(crate::SessionState::try_from(wire).unwrap(), state);
}

/// What a launch IS rides the launched session's own `AgentLaunched`, which its
/// MINT records from the sealed launch the admission carried (owner answer
/// D15): the agent, the program, the places and the sealed environment,
/// recorded once, and the session is driven from then on.
#[test]
fn a_mint_records_the_sealed_launch_as_the_childs_own_agent_launched() {
    let mut child = Session::new();
    let launch = AgentLaunch {
        client_program: Some(crate::ChildProgram {
            name: "ctxloom".to_string(),
            directory: "/opt/ctxloom".to_string(),
        }),
        ..sealed_launch()
    };
    let events = child
        .run(MintChild {
            launch: Some(launch.clone()),
            ..mint_child()
        })
        .unwrap();
    let [SessionEvent::SessionMinted(_), SessionEvent::AgentLaunched(launched), SessionEvent::IncarnationOwed(_)] =
        events.as_slice()
    else {
        panic!("expected a mint, its launch and its first incarnation, got {events:?}");
    };
    assert_eq!(launched.launch, Some(launch.clone()));
    let state = child.state();
    assert!(state.driven);
    assert_eq!(state.grant, launch.grant);
    // A secret rides the message only sealed: no env entry carries it plain.
    assert!(launch.env.iter().all(|e| e.plain.is_empty()));
}

/// R9: a session no owner launched but whose own launch is recorded (a mint
/// naming no owner) is driven: it is given what its engine takes, not the
/// nothing of an engine-less primary.
#[test]
fn an_ownerless_driven_session_takes_its_engines_deliveries() {
    let session = Session::minted_on("opencode");
    assert_eq!(
        crate::takes(&session.state()),
        [Delivery::Wake],
        "a primary takes a wake alone"
    );
    let mut driven = Session::new();
    driven
        .run(MintChild {
            owner: None,
            launch: Some(AgentLaunch {
                owner: None,
                engine: "opencode".to_string(),
                ..sealed_launch()
            }),
            ..mint_child()
        })
        .unwrap();
    let state = driven.state();
    assert_eq!(state.owner, None);
    assert_eq!(
        crate::takes(&state),
        crate::engine_deliveries(&state.engine).to_vec()
    );
    assert!(!crate::takes(&state).is_empty());
}

/// The admission carries the sealed launch whole, so the mint is made from it
/// and reads nothing another writer put on the child's stream.
#[test]
fn an_admitted_child_carries_the_sealed_launch() {
    let mut owner = Session::minted();
    let events = owner.run(launch(CHILD, Some(ME))).unwrap();
    let [SessionEvent::ChildAdmitted(admitted)] = events.as_slice() else {
        panic!("expected one admission, got {events:?}");
    };
    assert_eq!(admitted.launch, Some(sealed_launch()));
}

/// A launch carrying no launch is refused naming the field, and admits no
/// child: the owner holds nothing for a mint that could only fail.
#[test]
fn a_launch_with_no_launch_is_refused_naming_the_field_and_admits_no_child() {
    let mut owner = Session::minted();
    let (code, args) = owner
        .run(LaunchChild {
            launch: None,
            ..launch(CHILD, Some(ME))
        })
        .unwrap_err();
    assert_eq!(code, "sessions-child-target-missing");
    assert_eq!(args["field"], "launch");
    assert!(owner.state().children.is_empty());
}

// ------------------------------------------------- the children's contract

/// A child's stream before its mint: nothing on it. The launch rides the mint.
fn launched_child() -> Session {
    Session::new()
}

/// The mint the owner's admission of the child `launched_child` holds the
/// launch of sends: the whole evidence, in the command.
fn mint_child() -> MintChild {
    MintChild {
        harp: "brisk-wren".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/work/proj".to_string(),
        output_dir: "/out".to_string(),
        depth: 1,
        owner: Some(at(OWNER)),
        runtime: "host".to_string(),
        workspace: "none".to_string(),
        session: CHILD.to_string(),
        launch: Some(sealed_launch()),
    }
}

/// A close carries the children the session held open and the run it had
/// open, so one policy event stops the run and closes each child.
#[test]
fn a_close_carries_its_open_children_and_its_open_run() {
    let mut owner = Session::minted();
    owner.run(launch(CHILD, Some(ME))).unwrap();
    let events = owner.run(close(None)).unwrap();
    let [SessionEvent::SessionClosed(closed)] = events.as_slice() else {
        panic!("expected one close, got {events:?}");
    };
    assert_eq!(closed.children, vec![at(CHILD)]);
    assert_eq!(closed.open_incarnation, Some(1));
}

/// A session whose run already ended closes with no open run to stop.
#[test]
fn a_close_after_its_run_ended_carries_no_open_run() {
    let mut session = Session::minted();
    session.fact(ended(1), "end-1");
    let events = session.run(close(None)).unwrap();
    let [SessionEvent::SessionClosed(closed)] = events.as_slice() else {
        panic!("expected one close, got {events:?}");
    };
    assert_eq!(closed.open_incarnation, None);
}

/// The admission carries what the mint needs: the launch's name, the outputs
/// folder, the axes and the owner's own address.
#[test]
fn an_admitted_child_carries_its_name_outputs_axes_and_owner() {
    let mut owner = Session::minted();
    let events = owner.run(launch(CHILD, Some(ME))).unwrap();
    let [SessionEvent::ChildAdmitted(admitted)] = events.as_slice() else {
        panic!("expected one admission, got {events:?}");
    };
    assert_eq!(admitted.harp, "brisk-wren");
    assert_eq!(admitted.output_dir, "/out");
    assert_eq!(admitted.owner, Some(at(ME)));
    assert_eq!(
        (admitted.runtime.as_str(), admitted.workspace.as_str()),
        ("host", "none")
    );
}

/// MintChild mints the child from the admission's evidence and sealed launch,
/// both in the command, owing its first incarnation.
#[test]
fn a_child_is_minted_from_the_admissions_evidence_and_its_own_launch() {
    let mut child = launched_child();
    let events = child.run(mint_child()).unwrap();
    let [SessionEvent::SessionMinted(minted), SessionEvent::AgentLaunched(_), SessionEvent::IncarnationOwed(owed)] =
        events.as_slice()
    else {
        panic!("expected a mint, its launch and its first incarnation, got {events:?}");
    };
    assert_eq!(minted.harp, "brisk-wren");
    assert_eq!(minted.engine, "claude-code");
    assert_eq!(minted.owner, Some(at(OWNER)));
    assert_eq!(minted.title.as_deref(), Some("port it"));
    assert_eq!((minted.depth, minted.output_dir.as_str()), (1, "/out"));
    assert_eq!(minted.project_dir, "/work/proj");
    assert_eq!((owed.incarnation, owed.reason.as_str()), (1, "first"));
}

/// A child's task comes from its launch: its mint records the task's id on
/// `AgentLaunched` and holds the task unhanded for the first run, with no
/// message of its own. The first run's enqueue hands it once; a resent mint
/// and a second hand-over hand nothing more.
#[test]
fn a_childs_task_is_held_from_its_launch_and_handed_once() {
    let mut child = launched_child();
    let events = child.run(mint_child()).unwrap();
    let [SessionEvent::SessionMinted(_), SessionEvent::AgentLaunched(launched), SessionEvent::IncarnationOwed(_)] =
        events.as_slice()
    else {
        panic!("expected a mint, its launch and its first incarnation, got {events:?}");
    };
    let task = format!("launch:{CHILD}");
    assert_eq!(launched.first_task, task);
    let held = crate::UnhandedMessage {
        message_id: task.clone(),
        delivery: Delivery::Wake,
        sender: None,
        retry: false,
    };
    assert_eq!(child.state().unhanded, vec![held.clone()]);
    assert!(child.state().sent_messages.contains(&task));

    assert!(child.run(mint_child()).unwrap().is_empty(), "a resent mint");
    assert_eq!(child.state().unhanded, vec![held.clone()]);

    let handed = child.fact(enqueued(1), "run-enqueued:s:1");
    assert!(
        matches!(&handed[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(h)]
            if h.run == 1 && h.messages == vec![held.clone()]),
        "{handed:?}"
    );
    let again = child.fact(enqueued(1), "run-enqueued:s:2");
    assert!(again.is_empty(), "handed once: {again:?}");

    // The run refuses the task's turn: it is owed again, for the next run.
    child.fact(refused(&task, RUN), "turn-refused:s:task:1");
    assert_eq!(child.state().unhanded, vec![held.clone()]);
    assert!(
        child.fact(enqueued(1), "run-enqueued:s:3").is_empty(),
        "the same run is not handed it again"
    );
}

/// A launch with no task holds nothing for its first run.
#[test]
fn a_launch_with_no_task_holds_nothing_for_its_first_run() {
    let mut child = launched_child();
    let events = child
        .run(MintChild {
            launch: Some(AgentLaunch {
                prompt: "  \n".to_string(),
                ..sealed_launch()
            }),
            ..mint_child()
        })
        .unwrap();
    let [_, SessionEvent::AgentLaunched(launched), _] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(launched.first_task, "");
    assert!(child.state().unhanded.is_empty());
}

/// A task with no child id to key it by is REFUSED, naming the field: it is
/// never dropped silently.
#[test]
fn a_task_with_no_child_id_is_refused_naming_the_field() {
    let mut child = launched_child();
    let (code, args) = child
        .run(MintChild {
            session: String::new(),
            ..mint_child()
        })
        .unwrap_err();
    assert_eq!(code, "sessions-child-target-missing");
    assert_eq!(args["field"], "session");
}

/// A mint carrying no launch has nothing to take the engine from, and reads
/// nothing another writer put on the stream: it is REFUSED, naming the field,
/// and records nothing (never a silent nothing: the owner learns the launch
/// failed).
#[test]
fn minting_a_child_with_no_launch_in_the_command_is_refused_naming_the_field() {
    let mut empty = Session::new();
    let (code, args) = empty
        .run(MintChild {
            launch: None,
            ..mint_child()
        })
        .unwrap_err();
    assert_eq!(code, "sessions-child-target-missing");
    assert_eq!(args["field"], "launch");
}

/// RACE (forced): the owner's mint is sent twice, as a reactor's redelivery
/// does, under two command ids. The second finds the child it minted for the
/// same owner under the same name and records NOTHING: not `SessionExists`,
/// which would fail the launch on the owner and kill a minted child.
#[test]
fn a_resent_mint_records_nothing_and_the_minted_child_survives() {
    let mut child = launched_child();
    child.run(mint_child()).unwrap();
    let minted = child.state().clone();
    assert!(child.run(mint_child()).unwrap().is_empty());
    assert_eq!(child.state(), minted);
    assert_eq!(child.state().owner, Some(at(OWNER)));
    assert_eq!(child.state().open_incarnation, Some(1));
}

/// A mint that finds ANOTHER owner's session under the name is a real
/// refusal: `SessionExists`, the one the launch fails on.
#[test]
fn a_mint_that_finds_another_owners_session_there_is_refused() {
    let mut child = launched_child();
    child.run(mint_child()).unwrap();
    let (code, args) = child
        .run(MintChild {
            owner: Some(at(STRANGER)),
            ..mint_child()
        })
        .unwrap_err();
    assert_eq!(code, "sessions-session-exists");
    assert_eq!(args["harp"], "brisk-wren");
}

/// A mint of a harp that cannot be a name is refused `HarpInvalid`.
#[test]
fn a_mint_of_an_invalid_harp_is_refused() {
    let mut child = launched_child();
    let (code, _) = child
        .run(MintChild {
            harp: "a/b".to_string(),
            ..mint_child()
        })
        .unwrap_err();
    assert_eq!(code, "sessions-harp-invalid");
}

fn close_by(requester: &str) -> CloseSession {
    CloseSession {
        cause: "cascade".to_string(),
        requester: Some(at(requester)),
        idle: None,
    }
}

/// ORDER 1 (forced): the owner's close reaches the child BEFORE its mint. It is
/// recorded as an intent on the unminted stream (not refused `NoSession`), and
/// the mint then records the session and its close, with NO incarnation owed.
#[test]
fn a_close_before_the_mint_is_an_intent_the_mint_records_as_the_close() {
    let mut child = launched_child();
    let events = child.run(close_by(OWNER)).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::CloseIntended(CloseIntended {
            cause: "cascade".to_string(),
            requester: Some(at(OWNER)),
        })]
    );
    // A second close is the same intent: nothing more.
    assert!(child.run(close_by(OWNER)).unwrap().is_empty());
    let events = child.run(mint_child()).unwrap();
    let [SessionEvent::SessionMinted(_), SessionEvent::AgentLaunched(_), SessionEvent::SessionClosed(closed)] =
        events.as_slice()
    else {
        panic!("expected a mint, its launch and its close, got {events:?}");
    };
    assert_eq!(closed.cause, "cascade");
    assert_eq!(closed.requester, Some(at(OWNER)));
    assert_eq!(closed.owner, Some(at(OWNER)));
    assert_eq!(closed.harp, "brisk-wren");
    assert!(child.state().closed);
    assert_eq!(child.state().open_incarnation, None);
    assert_eq!(child.state().incarnation, 0, "no incarnation was owed");
}

/// ORDER 2 (forced): the mint comes first, and the close then closes the
/// minted child as it closes any session; the intent was never recorded.
#[test]
fn a_close_after_the_mint_closes_the_minted_child() {
    let mut child = launched_child();
    child.run(mint_child()).unwrap();
    let events = child.run(close_by(OWNER)).unwrap();
    let [SessionEvent::SessionClosed(closed)] = events.as_slice() else {
        panic!("expected one close, got {events:?}");
    };
    assert_eq!(closed.requester, Some(at(OWNER)));
    assert!(child.state().closed);
    assert_eq!(child.state().close_intended, None);
}

/// Only the owner's close counts: another session's close of the unminted
/// stream is held, but the mint for the real owner does not record it.
#[test]
fn a_close_intent_of_another_session_is_not_the_owners_close() {
    let mut child = launched_child();
    child.run(close_by(STRANGER)).unwrap();
    let events = child.run(mint_child()).unwrap();
    assert!(
        matches!(
            events.as_slice(),
            [
                SessionEvent::SessionMinted(_),
                SessionEvent::AgentLaunched(_),
                SessionEvent::IncarnationOwed(_)
            ]
        ),
        "{events:?}"
    );
    assert!(!child.state().closed);
}

/// A close the USER asks of a stream holding no session is still `NoSession`:
/// only a session's close (the owner's cascade) is held as an intent.
#[test]
fn a_users_close_of_a_stream_holding_no_session_is_still_refused() {
    let mut empty = launched_child();
    let (code, _) = empty.run(close(None)).unwrap_err();
    assert_eq!(code, "sessions-no-session");
}

/// A launch decided with no stream root is refused (never admitted under an
/// empty owner), whatever the requester.
#[test]
fn a_launch_with_no_owner_identity_is_refused() {
    let owner = Session::minted();
    let held = owner.state().clone();
    let said = crate::daemon::child_launched(&held, "", &launch(CHILD, None)).unwrap_err();
    assert_eq!(
        said,
        crate::SessionRejection::ChildTargetMissing {
            field: "owner".to_string()
        }
    );
}

/// The enqueue with nothing unhanded records that it was seen, and hands nothing.
#[test]
fn test_an_enqueue_with_nothing_unhanded_hands_nothing() {
    let mut session = child();
    let events = session.fact(enqueued(1), "run-enqueued:s:1");
    assert!(
        matches!(&events[..], [SessionEvent::RunEnqueuedSeen(seen)] if seen.incarnation == 1),
        "{events:?}"
    );
}

/// A turn a run refused returns its message to the unhanded list, with its
/// delivery, so the next hand-over offers it again.
#[test]
fn test_a_refused_turn_returns_its_message_to_unhanded() {
    let mut session = child();
    session.run(send("m1", Delivery::Steer, None)).unwrap();
    session.fact(enqueued(1), "run-enqueued:s:1");
    assert!(session.state().unhanded.is_empty());
    session.fact(
        RecordTurnRefused {
            message_id: "m1".to_string(),
            run: RUN.to_string(),
            reason: "RunIsEnded".to_string(),
            delivery: Delivery::Steer,
            sender: None,
            undeliverable: false,
            retry: false,
        },
        "turn-refused:s:m1:1",
    );
    let held = &session.state().unhanded;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].delivery, Delivery::Steer);
}

/// A message sent while a clear is owed waits behind it, unhanded, so it is in
/// the new conversation; handing the clear hands it to the open run.
#[test]
fn test_a_message_sent_behind_an_owed_clear_is_handed_when_the_clear_is() {
    let mut session = running_child();
    session.run(clear(None)).unwrap();
    let clear_id = session.state().clears_owed[0].clone();
    let events = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.run == 0),
        "parked behind the clear: {events:?}"
    );
    assert_eq!(session.state().unhanded.len(), 1);

    let events = session.fact(
        crate::RecordClearHanded {
            clear_id: clear_id.clone(),
        },
        "clear-handed:s:1",
    );
    assert!(
        matches!(&events[..], [SessionEvent::ClearHanded(_), SessionEvent::HandedOver(h)]
            if h.run == 1 && h.messages.len() == 1),
        "{events:?}"
    );
    assert!(session.state().clears_owed.is_empty());
    assert!(session.state().unhanded.is_empty());
}

/// A clear asked before the run's enqueue waits for it: the enqueue hands it to the run, before
/// anything else is handed; once handed, nothing is owed.
#[test]
fn test_a_clear_owed_is_handed_on_the_runs_enqueue_until_it_is_handed() {
    let mut session = child();
    let asked = session.run(clear(None)).unwrap();
    assert!(
        matches!(&asked[..], [SessionEvent::ClearRequested(_)]),
        "no run to hand it to yet: {asked:?}"
    );
    let seen = session.fact(enqueued(1), "run-enqueued:s:1");
    assert!(
        matches!(&seen[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(due)]
            if due.clear_ids == ["c1"]),
        "{seen:?}"
    );
    let refused = session.fact(
        crate::RecordClearRefused {
            clear_id: "c1".to_string(),
        },
        "clear-refused:s:c1:1",
    );
    assert!(
        matches!(&refused[..], [SessionEvent::HandRefused(crate::HandRefused {
            refused: crate::HandRefusedRefused::ClearId(id),
        })] if id == "c1"),
        "{refused:?}"
    );
    assert_eq!(session.state().clears_owed, ["c1"], "still owed");
    session.fact(
        crate::RecordClearHanded {
            clear_id: "c1".to_string(),
        },
        "clear-handed:s:c1",
    );
    assert!(session.state().clears_owed.is_empty());
}

/// An opencode child is handed its clear to queue on its run, as a claude-code child is.
#[test]
fn test_a_clear_owed_an_opencode_child_is_handed_to_its_run() {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(at(OWNER)),
            depth: 1,
            engine: "opencode".to_string(),
            ..mint(HARP)
        })
        .unwrap();
    session.fact(enqueued(1), "run-enqueued:s:1");
    let events = session.run(clear(None)).unwrap();
    assert!(
        matches!(
            &events[..],
            [SessionEvent::ClearRequested(_), SessionEvent::HandedOver(_)]
        ),
        "{events:?}"
    );
}

/// A message to an opencode child behind an owed clear is parked until the clear is handed, as a
/// claude-code child's is.
#[test]
fn test_a_clear_owed_an_opencode_child_parks_its_messages() {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(at(OWNER)),
            depth: 1,
            engine: "opencode".to_string(),
            ..mint(HARP)
        })
        .unwrap();
    session.run(clear(None)).unwrap();
    let events = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.run == 0),
        "{events:?}"
    );
}

/// The run of incarnation `n` enqueued, as the policy on the run's enqueue
/// tells the session.
fn enqueued(n: u32) -> crate::RecordRunEnqueued {
    crate::RecordRunEnqueued { incarnation: n }
}

/// The session hands a run only after it has seen that run enqueued. A message sent
/// before it is held; the enqueue arriving afterwards hands it exactly once, and a
/// second enqueue fact for the same incarnation hands nothing more.
#[test]
fn a_message_sent_before_the_enqueue_is_handed_exactly_once_when_it_is_seen() {
    let mut session = child();
    let sent = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&sent[..], [SessionEvent::MessageSent(m)] if m.run == 0),
        "no run to take it yet, so none is named and nothing is handed: {sent:?}"
    );
    assert_eq!(session.state().unhanded.len(), 1);

    let seen = session.fact(enqueued(1), "run-enqueued:s:1");
    assert!(
        matches!(&seen[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(h)]
            if h.run == 1 && h.messages.len() == 1 && h.messages[0].message_id == "m1"),
        "{seen:?}"
    );
    assert!(session.state().unhanded.is_empty());

    let again = session.fact(enqueued(1), "run-enqueued:s:2");
    assert!(again.is_empty(), "handed once: {again:?}");
}

/// A message sent after the enqueue is seen goes to the run at once: the
/// session names the run and holds nothing.
#[test]
fn a_message_sent_after_the_enqueue_is_seen_names_the_run() {
    let mut session = child();
    session.fact(enqueued(1), "run-enqueued:s:1");
    let sent = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&sent[..], [SessionEvent::MessageSent(m)] if m.run == 1),
        "{sent:?}"
    );
    assert!(session.state().unhanded.is_empty());
}

/// An enqueue of an incarnation that is not the open one is nothing to hand to.
/// (The run ended by a stop: any other end with mail waiting owes a new run.)
#[test]
fn an_enqueue_of_a_stale_incarnation_hands_nothing() {
    let mut session = child();
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    session.fact(
        RecordIncarnationEnded {
            cause: "stopped".to_string(),
            ..ended(1)
        },
        "end:s:1",
    );
    assert_eq!(session.state().open_incarnation, None);
    assert!(session.fact(enqueued(1), "run-enqueued:s:1").is_empty());
    assert_eq!(session.state().unhanded.len(), 1);
}

/// A wake that owes the next incarnation holds the message: it is handed on the
/// run's enqueue, never in the decision that owed the run.
#[test]
fn a_wake_that_owes_an_incarnation_hands_nothing_until_its_enqueue() {
    let mut session = child();
    session.fact(enqueued(1), "run-enqueued:s:1");
    session.fact(ended(1), "end:s:1");
    let events = session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[..], [SessionEvent::MessageSent(_), SessionEvent::IncarnationOwed(o)]
            if o.incarnation == 2),
        "{events:?}"
    );
    assert_eq!(session.state().unhanded.len(), 1);
    let seen = session.fact(enqueued(2), "run-enqueued:s:2");
    assert!(
        matches!(&seen[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(h)]
            if h.run == 2 && h.messages.len() == 1),
        "{seen:?}"
    );
}

/// R2: a message to a child that finished earlier is started ONCE, for its own reason (the wake
/// owes the incarnation with the message), and no start of it counts against the re-host budget:
/// seventy such messages in an hour leave a healthy child startable.
#[test]
fn messages_to_a_finished_child_owe_a_start_each_that_the_budget_never_counts() {
    let mut session = child();
    for n in 1..=70u32 {
        session.fact(enqueued(n), &format!("run-enqueued:s:{n}"));
        session.fact(ended(n), &format!("end:s:{n}"));
        assert_eq!(session.state().open_incarnation, None, "{n}");
        let events = session
            .run(send(&format!("m{n}"), Delivery::Wake, None))
            .unwrap();
        let owed: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                SessionEvent::IncarnationOwed(owed) => Some(owed),
                _ => None,
            })
            .collect();
        assert_eq!(owed.len(), 1, "one start per message: {events:?}");
        assert_ne!(owed[0].reason, "rehost");
        assert_ne!(owed[0].reason, "fresh");
        assert_eq!(owed[0].incarnation, n + 1);
    }
    assert!(
        session.state().rehosted_at.is_empty(),
        "no start was counted"
    );
}

/// The turn's end hands nothing: each message is handed once, by the enqueue.
/// What a run refused (it ended) waits for the next run's enqueue.
#[test]
fn a_refused_message_waits_for_the_next_runs_enqueue() {
    let mut session = child();
    session.fact(enqueued(1), "run-enqueued:s:1");
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    session.fact(refused("m1", RUN), "turn-refused:s:m1:1");
    assert_eq!(session.state().unhanded.len(), 1);
    assert!(
        session.fact(enqueued(1), "run-enqueued:s:again").is_empty(),
        "the same run's enqueue seen again hands nothing"
    );
}
