//! The daemon's model on the session (D28): close, messages, clear and the
//! owner link. Each test is NEW-DESIGN, naming the decision it holds. Races
//! (two policies, a redelivery) are forced by calling the transitions in the
//! order the race would, never by waiting.

use crate::aggregate::tests::{mint, Session, HARP};
use crate::{
    AdmitInternalChild, AgentLaunch, AgentLaunched, Child, ChildAdmitted, ChildEnded,
    ChildForgotten, ChildLaunchFailed, ClearChild, ClearRequested, CloseSession, Delivery,
    EndChild, ForgetChild, IncarnationOwed, LaunchChild, MessageSent, MintChild, MintSession,
    RecordAgentLaunch, RecordChildAdmission, RecordChildLaunchFailed, RecordIncarnationEnded,
    RecordTurnRefused, SendMessage, SessionClosed, SessionEvent, SessionRef, SetKept, TargetTrust,
    TurnRefused,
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
    }
}

fn ended(incarnation: u32) -> RecordIncarnationEnded {
    RecordIncarnationEnded {
        incarnation,
        cause: "runner-exit".to_string(),
        unfinished: Vec::new(),
        unfinished_messages: Vec::new(),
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
    let mut session = child();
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

/// A message to a session whose incarnation 3 is open records `run: 3`; one
/// to an idle session records `run: 0` and owes the next incarnation.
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
    let events = session.run(send("m4", Delivery::Wake, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m) if m.run == 4),
        "{events:?}"
    );
}

/// A primary records `TERMINAL`; a session with an owner records `DRIVEN`.
#[test]
fn a_message_records_the_face_of_its_addressee() {
    let mut primary = watched();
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

/// A primary with a watch of it open: it takes a wake.
fn watched() -> Session {
    watched_on("claude-code")
}

fn watched_on(engine: &str) -> Session {
    let mut session = Session::minted_on(engine);
    session.fact(
        crate::RecordWatchOpened {
            watcher: "mcp:1".to_string(),
        },
        "watch:s:mcp:1:open",
    );
    session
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
        [Delivery::Wake],
        "a runner-hosted engine's"
    );
    primary.engine = "opencode".to_string();
    assert_eq!(
        takes(&primary),
        [Delivery::Wake],
        "opencode, like claude-code"
    );
    primary.engine = String::new();
    assert!(takes(&primary).is_empty(), "no engine, unwatched");
    primary.watchers.push("mcp:1".to_string());
    assert_eq!(takes(&primary), [Delivery::Wake], "watched");
}

/// The daemon's own notice (`SendMessage.record_unwakeable`) reaches a primary
/// whether or not a watch of it is open (recorded, read at its next prompt),
/// and a child only as its engine takes a wake.
#[test]
fn a_daemons_notice_is_told_to_every_primary_and_to_a_child_that_takes_a_wake() {
    use crate::{told_by_the_daemon, SessionState};
    let mut primary = SessionState {
        engine: "claude-code".to_string(),
        ..SessionState::default()
    };
    assert_eq!(told_by_the_daemon(&primary), [Delivery::Wake], "unwatched");
    primary.watchers.push("mcp:1".to_string());
    assert_eq!(told_by_the_daemon(&primary), [Delivery::Wake], "watched");
    let mut child = SessionState {
        engine: "claude-code".to_string(),
        owner: Some(at(OWNER)),
        ..SessionState::default()
    };
    assert_eq!(told_by_the_daemon(&child), crate::takes(&child));
    child.engine = "mock".to_string();
    assert!(told_by_the_daemon(&child).is_empty(), "no child adapter");
}

/// A primary the mint named no engine takes a wake only while a watch of it
/// is open, and then nothing but a wake.
#[test]
fn a_primary_takes_a_wake_only_while_a_watch_of_it_is_open() {
    let mut unwatched = Session::minted_on("");
    for delivery in every_delivery() {
        let (code, args) = unwatched.run(send("m1", delivery, None)).unwrap_err();
        assert_eq!(code, "sessions-not-wakeable", "{delivery:?}");
        assert_eq!(args["harp"], HARP);
    }
    let mut watched = watched_on("");
    watched.run(send("m1", Delivery::Wake, None)).unwrap();
    let events = watched.run(send("m2", Delivery::Steer, None)).unwrap();
    assert!(
        matches!(&events[0], SessionEvent::MessageSent(m)
            if m.delivery == Delivery::Wake && m.requested == Some(Delivery::Steer)),
        "a steer to a primary is a wake: {events:?}"
    );
}

/// A primary takes a wake with no watch open, whatever its engine (claude-code
/// or opencode): its run's feed holds the turn until a client attaches, so
/// acceptance does not wait on one. It takes nothing but a wake: the rest are lowered to it.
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
        let events = unwatched.run(send("m2", Delivery::Steer, None)).unwrap();
        assert!(
            matches!(&events[0], SessionEvent::MessageSent(m)
                if m.delivery == Delivery::Wake && m.requested == Some(Delivery::Steer)),
            "{engine}: {events:?}"
        );
    }
}

/// A primary the mint named no engine, with no watch open, is not wakeable.
#[test]
fn a_primary_with_no_engine_and_no_watch_is_not_wakeable() {
    let mut unwatched = Session::minted_on("");
    let (code, args) = unwatched.run(send("m1", Delivery::Wake, None)).unwrap_err();
    assert_eq!(code, "sessions-not-wakeable");
    assert_eq!(args["harp"], HARP);
}

/// A daemon's notice (`record_unwakeable`) to a primary no watch of which is
/// open is recorded as pending with no wake and no run owed: the primary's
/// prompt hook delivers it at its next turn.
#[test]
fn a_daemon_notice_to_an_unwatched_primary_is_recorded_without_a_wake() {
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
    assert_eq!(events.len(), 3, "{events:?}");
    assert!(matches!(&events[0], SessionEvent::MessageSent(m) if m.message_id == "m1"));
    assert_eq!(
        events[1],
        SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "wake".to_string(),
            runtime: String::new(),
        })
    );
    assert!(
        matches!(&events[2], SessionEvent::PendingHanded(h)
            if h.run == 2 && h.messages.len() == 1 && h.messages[0].message_id == "m1"),
        "the owed incarnation is handed the unhanded message: {events:?}"
    );
    let state = session.state();
    assert!(state.unhanded.is_empty(), "handing clears the list");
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
    let mut open = child();
    assert_eq!(open.run(send("m1", Delivery::Wake, None)).unwrap().len(), 1);

    for delivery in every_delivery() {
        let mut idle = child();
        idle.fact(ended(1), "end:s:1");
        assert_eq!(
            idle.run(send("m1", delivery, None)).unwrap().len(),
            3,
            "{delivery:?} owes its next incarnation"
        );
    }

    // Owner 2026-11-15: no stop latch. A stream holding a stop order (a
    // retired event, recorded before) is woken like any idle session.
    let mut stopped = child();
    stopped.given([SessionEvent::StopOrdered(crate::StopOrdered {
        reason: "u".to_string(),
    })]);
    stopped.fact(ended(1), "end:s:1");
    assert_eq!(
        stopped.run(send("m1", Delivery::Wake, None)).unwrap().len(),
        3,
        "the wake owes its next incarnation"
    );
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
    session.given([SessionEvent::MessagesDelivered(crate::MessagesDelivered {
        message_ids: vec!["m1".to_string()],
    })]);
    assert!(session.state().unhanded.is_empty());
    assert!(
        session
            .run(send("m1", Delivery::Steer, Some(OWNER)))
            .unwrap()
            .is_empty(),
        "a repeat after delivery, even by another delivery"
    );
    assert_eq!(session.state().sent_messages, ["m1"]);
    assert!(session.state().unhanded.is_empty());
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
    }
}

/// A run's refusal of a message's turn is recorded against the message, which
/// stays pending: it is not lost, and the next delivery still has it.
#[test]
fn test_turn_refused_is_recorded_and_the_message_stays_pending() {
    let mut session = child();
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    let events = session.fact(refused("m1", RUN), "turn-refused:s:m1:1");
    assert_eq!(
        events,
        vec![SessionEvent::TurnRefused(TurnRefused {
            message_id: "m1".to_string(),
            run: RUN.to_string(),
            reason: "RunIsEnded".to_string(),
            delivery: Delivery::Wake,
            sender: None,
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

/// A refusal of a message that was never sent, or that the session already
/// holds for its next run, means nothing, and records nothing.
#[test]
fn test_turn_refused_for_a_message_not_pending_records_nothing() {
    let mut session = child();
    assert!(session
        .fact(refused("ghost", RUN), "turn-refused:s:ghost:1")
        .is_empty());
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
    let mut session = child();
    assert_eq!(
        session.run(clear(Some(OWNER))).unwrap(),
        vec![
            SessionEvent::ClearRequested(ClearRequested {
                clear_id: "c1".to_string()
            }),
            SessionEvent::ClearsDue(crate::ClearsDue {
                run: 1,
                engine: "claude-code".to_string(),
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
            internal: false,
        })]
    );
    assert_eq!(
        owner.state().children,
        vec![Child {
            session: Some(at(CHILD)),
            root: format!("/work/proj/wt-{CHILD}"),
            internal: false,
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
        vec![SessionEvent::ChildEnded(ChildEnded {
            child: Some(at(CHILD)),
            cause: "closed".to_string(),
        })]
    );
    let failed = owner.fact(
        RecordChildLaunchFailed {
            child: Some(at(STRANGER)),
            reason: "sessions-names-taken".to_string(),
        },
        "launch-failed:o:s",
    );
    assert_eq!(
        failed,
        vec![SessionEvent::ChildLaunchFailed(ChildLaunchFailed {
            child: Some(at(STRANGER)),
            reason: "sessions-names-taken".to_string(),
        })]
    );
    let forgotten = owner
        .run(ForgetChild {
            child: Some(at(OWNER)),
        })
        .unwrap();
    assert_eq!(
        forgotten,
        vec![SessionEvent::ChildForgotten(ChildForgotten {
            child: Some(at(OWNER)),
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
                reason: "x".to_string(),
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

/// What a launch IS rides the launched session's own `AgentLaunched`
/// (owner answer D15): the agent, the program, the places and the sealed
/// environment, recorded once, and the session is driven from then on.
#[test]
fn an_agent_launch_records_the_requested_agent_the_program_the_places_and_the_sealed_env() {
    let mut child = Session::new();
    let launch = AgentLaunch {
        owner: Some(at(OWNER)),
        agent: "reviewer".to_string(),
        client_program: Some(crate::ChildProgram {
            name: "ctxloom".to_string(),
            directory: "/opt/ctxloom".to_string(),
        }),
        settings_places: vec![crate::ChildEnvEntry {
            name: "CLAUDE_CONFIG_DIR".to_string(),
            plain: "/home/alice/.claude".to_string(),
            sealed: Vec::new(),
        }],
        env: vec![crate::ChildEnvEntry {
            name: "ANTHROPIC_API_KEY".to_string(),
            sealed: b"sealed-to-the-daemons-key".to_vec(),
            plain: String::new(),
        }],
        grant: Some(crate::owned_child_grant()),
        ..AgentLaunch::default()
    };
    let events = child.fact(
        RecordAgentLaunch {
            launch: Some(launch.clone()),
        },
        &crate::agent_launched_key(CHILD),
    );
    assert_eq!(
        events,
        vec![SessionEvent::AgentLaunched(AgentLaunched {
            launch: Some(launch.clone())
        })]
    );
    let state = child.state();
    assert!(state.driven);
    assert_eq!(state.grant, launch.grant);
    // A secret rides the message only sealed: no entry carries it plain.
    assert!(launch.env.iter().all(|e| e.plain.is_empty()));
}

// ------------------------------------------------- the launch on its own stream

/// R9: a session no owner launched but whose own launch is recorded is driven:
/// it is given what its engine takes, not the nothing of an unwatched primary.
#[test]
fn an_ownerless_driven_session_takes_its_engines_deliveries() {
    let mut session = Session::minted_on("opencode");
    assert_eq!(
        crate::takes(&session.state()),
        [Delivery::Wake],
        "a primary takes a wake alone"
    );
    session.fact(
        RecordAgentLaunch {
            launch: Some(AgentLaunch::default()),
        },
        &crate::agent_launched_key(ME),
    );
    let state = session.state();
    assert_eq!(state.owner, None);
    assert_eq!(
        crate::takes(&state),
        crate::engine_deliveries(&state.engine).to_vec()
    );
    assert!(!crate::takes(&state).is_empty());
}

/// R9: the launch is recorded once per session: a resend is a DUPLICATE.
#[test]
fn an_agent_launch_resent_records_once() {
    let mut session = Session::new();
    let fact = || RecordAgentLaunch {
        launch: Some(AgentLaunch {
            harp: "child-harp".to_string(),
            ..AgentLaunch::default()
        }),
    };
    let key = crate::agent_launched_key(ME);
    assert_eq!(session.fact(fact(), &key).len(), 1);
    assert!(session.fact(fact(), &key).is_empty());
}

/// The launch's fact is addressed to the session's own stream and keyed by it.
#[test]
fn the_agent_launch_book_is_the_session_streams_keyed_fact() {
    use angzarr_embedded::v1::fact_page::Provenance;
    let book = crate::agent_launch_book(CHILD, AgentLaunch::default()).unwrap();
    let cover = book.cover.expect("a cover");
    assert_eq!(cover.aggregate, crate::SESSION_DOMAIN);
    assert_eq!(
        cover.root.expect("a root").value,
        uuid::Uuid::parse_str(CHILD).unwrap().as_bytes().to_vec()
    );
    let Some(Provenance::External(origin)) = book.page.and_then(|page| page.provenance) else {
        panic!("a fact");
    };
    assert_eq!(origin.external_id, format!("agent-launched:{CHILD}"));
    assert_eq!(
        crate::agent_launched_key(CHILD),
        format!("agent-launched:{CHILD}")
    );
    assert!(crate::agent_launch_book("not-an-id", AgentLaunch::default()).is_err());
}

// ------------------------------------------------- the children's contract

fn admit_internal(child: &str, requester: Option<&str>) -> AdmitInternalChild {
    AdmitInternalChild {
        child_project_id: "calm-otter".to_string(),
        child_session: child.to_string(),
        child_root: "/work/proj".to_string(),
        harp: "titler-of-amber".to_string(),
        output_dir: "/out".to_string(),
        requester: requester.map(at),
    }
}

/// A child's stream before its mint: its launch recorded, nothing else.
fn launched_child() -> Session {
    let mut session = Session::new();
    session.fact(
        RecordAgentLaunch {
            launch: Some(AgentLaunch {
                owner: Some(at(OWNER)),
                harp: "brisk-wren".to_string(),
                engine: "claude-code".to_string(),
                runtime: "host".to_string(),
                workspace: "none".to_string(),
                title: Some("port it".to_string()),
                ..AgentLaunch::default()
            }),
        },
        &crate::agent_launched_key(ME),
    );
    session
}

fn mint_child() -> MintChild {
    MintChild {}
}

fn admission() -> RecordChildAdmission {
    RecordChildAdmission {
        project_id: "calm-otter".to_string(),
        project_dir: "/work/proj".to_string(),
        output_dir: "/out".to_string(),
        depth: 1,
        internal: false,
    }
}

/// A child's stream with its launch and its owner's admission recorded.
fn admitted_child() -> Session {
    let mut session = launched_child();
    session.fact(admission(), "admission:child");
    session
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

/// The admission carries what the name claim and the mint need: the launch's
/// name, the outputs folder and the owner's own address.
#[test]
fn an_admitted_child_carries_its_name_outputs_and_owner() {
    let mut owner = Session::minted();
    let events = owner.run(launch(CHILD, Some(ME))).unwrap();
    let [SessionEvent::ChildAdmitted(admitted)] = events.as_slice() else {
        panic!("expected one admission, got {events:?}");
    };
    assert_eq!(admitted.harp, "brisk-wren");
    assert_eq!(admitted.output_dir, "/out");
    assert_eq!(admitted.owner, Some(at(ME)));
    assert!(!admitted.internal);
}

/// MintChild mints the child from its own pre-mint launch, owing its first
/// incarnation, with the admission's project, directories and depth.
#[test]
fn a_child_is_minted_from_its_own_recorded_launch() {
    let mut child = admitted_child();
    let events = child.run(mint_child()).unwrap();
    let [SessionEvent::SessionMinted(minted), SessionEvent::IncarnationOwed(owed)] =
        events.as_slice()
    else {
        panic!("expected a mint and its first incarnation, got {events:?}");
    };
    assert_eq!(minted.harp, "brisk-wren");
    assert_eq!(minted.engine, "claude-code");
    assert_eq!(minted.owner, Some(at(OWNER)));
    assert_eq!(minted.title.as_deref(), Some("port it"));
    assert_eq!((minted.depth, minted.output_dir.as_str()), (1, "/out"));
    assert_eq!((owed.incarnation, owed.reason.as_str()), (1, "first"));
}

/// A stream with no recorded launch has nothing to mint from: nothing is
/// recorded (a name's claim answered by a primary's own stream is not a
/// child's), and no refusal is dead-lettered.
#[test]
fn minting_a_child_with_no_recorded_launch_records_nothing() {
    let mut empty = Session::new();
    assert!(empty.run(mint_child()).unwrap().is_empty());
}

/// A resent mint finds the session there: refused as any second mint is.
#[test]
fn minting_a_child_twice_is_refused() {
    let mut child = admitted_child();
    child.run(mint_child()).unwrap();
    let said = child.run(mint_child()).unwrap_err();
    assert_eq!(said.0, "sessions-session-exists");
}

/// An internal child is admitted with no open run and no count: it holds on
/// an owner whose run ended, and a full delegation limit does not turn it away.
#[test]
fn an_internal_child_is_admitted_without_an_open_run() {
    let mut owner = Session::minted();
    owner.fact(ended(1), "end-1");
    let events = owner.run(admit_internal(CHILD, Some(ME))).unwrap();
    let [SessionEvent::ChildAdmitted(admitted)] = events.as_slice() else {
        panic!("expected one admission, got {events:?}");
    };
    assert!(admitted.internal);
    assert_eq!(admitted.harp, "titler-of-amber");
    assert_eq!(admitted.owner, Some(at(ME)));
}

/// An internal child is held by its parent but counts toward no delegation
/// limit: with a limit of one filled by an ordinary child, an internal one is
/// still admitted, and a limit of one still has room after an internal one.
#[test]
fn an_internal_child_counts_toward_no_delegation_limit() {
    let mut owner = Session::minted();
    owner.run(admit_internal(STRANGER, Some(ME))).unwrap();
    let mut one = launch(CHILD, Some(ME));
    one.delegation_limit = 1;
    owner.run(one).unwrap();
    let mut another = launch(OWNER, Some(ME));
    another.delegation_limit = 1;
    assert_eq!(
        owner.run(another).unwrap_err().0,
        "sessions-delegation-limit"
    );
    owner.run(admit_internal(OWNER, Some(ME))).unwrap();
}

/// An internal child is refused on a closed owner, and from another session.
#[test]
fn an_internal_child_is_refused_on_a_closed_owner_and_from_a_stranger() {
    let mut owner = Session::minted();
    assert_eq!(
        owner
            .run(admit_internal(CHILD, Some(STRANGER)))
            .unwrap_err()
            .0,
        "sessions-not-owner"
    );
    owner.run(close(None)).unwrap();
    assert_eq!(
        owner.run(admit_internal(CHILD, Some(ME))).unwrap_err().0,
        "sessions-owner-closed"
    );
}

/// An internal child's admission must name its derived name: an empty one
/// names no target.
#[test]
fn an_internal_child_with_no_name_is_refused() {
    let mut owner = Session::minted();
    let mut admit = admit_internal(CHILD, Some(ME));
    admit.harp.clear();
    assert_eq!(
        owner.run(admit).unwrap_err().0,
        "sessions-child-target-missing"
    );
}

/// A launch that ended before it was refused or failed is told to its
/// session by the lifeline's own end fact, with the causes the launch effect
/// records: the end carries the session's name and owner for the owner's notice.
#[test]
fn a_refused_or_failed_launch_is_recorded_as_an_end_with_its_cause() {
    for cause in ["launch-refused", "launch-failed"] {
        let mut child = child();
        let events = child.fact(
            RecordIncarnationEnded {
                incarnation: 1,
                cause: cause.to_string(),
                unfinished: Vec::new(),

                unfinished_messages: Vec::new(),
            },
            "end-1",
        );
        let [SessionEvent::IncarnationEnded(ended)] = events.as_slice() else {
            panic!("expected one end, got {events:?}");
        };
        assert_eq!(ended.cause, cause);
        assert!(ended.notice_parent);
        assert_eq!(ended.owner, Some(at(OWNER)));
    }
}

/// An admission is recorded on the child's own stream once, whatever the
/// stream holds, and a resend with the same key records nothing.
#[test]
fn a_child_admission_is_recorded_once_on_the_childs_stream() {
    let mut child = Session::new();
    let events = child.fact(admission(), "admission:child");
    let [SessionEvent::ChildAdmissionRecorded(recorded)] = events.as_slice() else {
        panic!("expected one recorded admission, got {events:?}");
    };
    assert_eq!((recorded.depth, recorded.output_dir.as_str()), (1, "/out"));
    assert_eq!(child.state().admission.as_ref(), Some(recorded));
    assert!(child.fact(admission(), "admission:child").is_empty());
}

/// A launch with no admission recorded is not minted: the admission is what
/// says where the child works and how deep it is. Nothing is recorded.
#[test]
fn minting_a_child_with_no_recorded_admission_records_nothing() {
    let mut child = launched_child();
    assert!(child.run(mint_child()).unwrap().is_empty());
}

/// An INTERNAL child's admission mints it in the same decision, from the
/// launch recorded before: no claim, no `MintChild` needed.
#[test]
fn an_internal_childs_admission_mints_it_at_once() {
    let mut child = launched_child();
    let events = child.fact(
        RecordChildAdmission {
            internal: true,
            ..admission()
        },
        "admission:child",
    );
    let names: Vec<&str> = events
        .iter()
        .map(|event| match event {
            SessionEvent::ChildAdmissionRecorded(_) => "ChildAdmissionRecorded",
            SessionEvent::SessionMinted(_) => "SessionMinted",
            SessionEvent::IncarnationOwed(_) => "IncarnationOwed",
            _ => "other",
        })
        .collect();
    assert_eq!(
        names,
        ["ChildAdmissionRecorded", "SessionMinted", "IncarnationOwed"]
    );
}

/// An admission already recorded is not recorded again, whatever key it
/// comes under: the owner's first stands.
#[test]
fn a_second_admission_under_another_key_records_nothing() {
    let mut child = Session::new();
    child.fact(admission(), "admission:one");
    assert!(child.fact(admission(), "admission:two").is_empty());
}

/// An opencode child is minted by the policies, as a claude-code child is: its admission, with its
/// launch recorded before, mints it in the same decision.
#[test]
fn an_opencode_child_is_minted_by_its_admission() {
    let mut session = Session::new();
    session.fact(
        RecordAgentLaunch {
            launch: Some(AgentLaunch {
                harp: "brisk-wren".to_string(),
                engine: "opencode".to_string(),
                ..AgentLaunch::default()
            }),
        },
        &crate::agent_launched_key(ME),
    );
    let events = session.fact(
        RecordChildAdmission {
            internal: true,
            ..admission()
        },
        "admission:child",
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::SessionMinted(m) if m.engine == "opencode")),
        "{events:?}"
    );
}

/// A message sent to an open run is the run's own (its turn is queued by the
/// message policy), so it is not unhanded; a refusal of that turn makes it
/// unhanded, and the turn's end hands it back to the run.
#[test]
fn test_a_refused_message_is_handed_again_when_the_turn_ends() {
    let mut session = child();
    session.run(send("m1", Delivery::Wake, None)).unwrap();
    assert!(session.state().unhanded.is_empty());
    session.fact(refused("m1", RUN), "turn-refused:s:m1:1");

    let events = session.fact(crate::RecordRunTurnEnded {}, "turn-end:s:1");
    assert!(
        matches!(&events[..], [SessionEvent::PendingHanded(h)]
            if h.run == 1 && h.messages.len() == 1 && h.messages[0].message_id == "m1"),
        "{events:?}"
    );
    assert!(session.state().unhanded.is_empty());
}

/// A turn's end with nothing unhanded hands nothing.
#[test]
fn test_a_turn_end_with_nothing_unhanded_hands_nothing() {
    let mut session = child();
    let events = session.fact(crate::RecordRunTurnEnded {}, "turn-end:s:1");
    assert!(events.is_empty(), "{events:?}");
}

/// A turn a run refused returns its message to the unhanded list, with its
/// delivery, so the next hand-over offers it again.
#[test]
fn test_a_refused_turn_returns_its_message_to_unhanded() {
    let mut session = child();
    session.run(send("m1", Delivery::Steer, None)).unwrap();
    session.fact(crate::RecordRunTurnEnded {}, "turn-end:s:1");
    assert!(session.state().unhanded.is_empty());
    session.fact(
        RecordTurnRefused {
            message_id: "m1".to_string(),
            run: RUN.to_string(),
            reason: "TurnInFlight".to_string(),
            delivery: Delivery::Steer,
            sender: None,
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
    let mut session = child();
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
        matches!(&events[..], [SessionEvent::ClearHanded(_), SessionEvent::PendingHanded(h)]
            if h.run == 1 && h.messages.len() == 1),
        "{events:?}"
    );
    assert!(session.state().clears_owed.is_empty());
    assert!(session.state().unhanded.is_empty());
}

/// A clear still owed is handed to the run again at every hand-over trigger (a turn's end, the
/// run's enqueue), before anything else is handed; once handed, nothing is owed.
#[test]
fn test_a_clear_owed_is_handed_to_the_run_again_at_each_trigger_until_it_is_handed() {
    let mut session = child();
    session.run(clear(None)).unwrap();
    let again = session.fact(crate::RecordRunTurnEnded {}, "turn-end:s:1");
    assert!(
        matches!(&again[..], [SessionEvent::ClearsDue(due)] if due.clear_ids == ["c1"]),
        "{again:?}"
    );
    let refused = session.fact(
        crate::RecordClearRefused {
            clear_id: "c1".to_string(),
        },
        "clear-refused:s:c1:1",
    );
    assert!(
        matches!(&refused[..], [SessionEvent::ClearRefused(_)]),
        "{refused:?}"
    );
    assert_eq!(session.state().clears_owed, ["c1"], "still owed");
    session.fact(
        crate::RecordClearHanded {
            clear_id: "c1".to_string(),
        },
        "clear-handed:s:c1",
    );
    assert!(session
        .fact(crate::RecordRunTurnEnded {}, "turn-end:s:2")
        .is_empty());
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
    let events = session.run(clear(None)).unwrap();
    assert!(
        matches!(
            &events[..],
            [SessionEvent::ClearRequested(_), SessionEvent::ClearsDue(_)]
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
