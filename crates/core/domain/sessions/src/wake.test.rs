//! The terminal wake's journal on the session (owner ruling 2026-11-18): one
//! wake outstanding at a time, issued and disarmed, and the watches recorded
//! open and closed on it.

use crate::aggregate::tests::Session;
use crate::{
    CloseSession, DisarmWake, IssueWake, MessageSent, MessagesDelivered, RecordWatchClosed,
    RecordWatchOpened, SessionEvent, WakeDisarmed, WakeIssued, WatchClosed, WatchOpened,
};

const NONCE: &str = "0123456789abcdef";
const LATER: &str = "fedcba9876543210";

fn issue(nonce: &str) -> IssueWake {
    IssueWake {
        nonce: nonce.to_string(),
        woken: Vec::new(),
    }
}

fn disarm(nonce: &str) -> DisarmWake {
    DisarmWake {
        nonce: nonce.to_string(),
    }
}

fn issued() -> Session {
    let mut session = Session::minted();
    session.run(issue(NONCE)).unwrap();
    session
}

/// Issuing a wake records it and makes it the outstanding wake.
#[test]
fn a_wake_issued_is_recorded_and_is_the_outstanding_one() {
    let mut session = Session::minted();
    let events = session.run(issue(NONCE)).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::WakeIssued(WakeIssued {
            nonce: NONCE.to_string(),
            woken: Vec::new(),
        })]
    );
    assert_eq!(session.state().wake_outstanding, NONCE);
}

/// One outstanding at a time.
#[test]
fn a_second_wake_while_one_is_outstanding_is_refused_naming_it() {
    let mut session = issued();
    let (code, args) = session.run(issue(LATER)).unwrap_err();
    assert_eq!(code, "sessions-wake-outstanding");
    assert_eq!(args["nonce"], NONCE);
    assert_eq!(session.state().wake_outstanding, NONCE);
}

/// A wake to a closed session or a stream with no session is refused.
#[test]
fn a_wake_to_a_closed_session_or_no_session_is_refused() {
    let mut closed = Session::minted();
    closed
        .run(CloseSession {
            cause: "done".to_string(),
            requester: None,
            idle: None,
        })
        .unwrap();
    assert_eq!(
        closed.run(issue(NONCE)).unwrap_err().0,
        "sessions-session-closed"
    );
    let mut none = Session::new();
    assert_eq!(none.run(issue(NONCE)).unwrap_err().0, "sessions-no-session");
}

/// A wake not answered in time: disarmed, unanswered, and the next may go.
#[test]
fn a_disarmed_wake_is_unanswered_and_lets_the_next_wake_be_issued() {
    let mut session = issued();
    let events = session.run(disarm(NONCE)).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::WakeDisarmed(WakeDisarmed {
            nonce: NONCE.to_string()
        })]
    );
    assert_eq!(session.state().wake_outstanding, "");
    assert_eq!(session.state().wake_unanswered, NONCE);
    assert_eq!(session.run(issue(LATER)).unwrap().len(), 1);
    assert_eq!(session.state().wake_outstanding, LATER);
    assert_eq!(session.state().wake_unanswered, "", "a new wake is awaited");
}

/// Disarming a nonce that is not the outstanding wake records nothing.
#[test]
fn a_disarm_of_a_wake_not_outstanding_records_nothing() {
    let mut session = issued();
    assert!(session.run(disarm(LATER)).unwrap().is_empty());
    assert_eq!(session.state().wake_outstanding, NONCE);
}

/// `ids` sent to the session, each an inform.
fn sent(session: &mut Session, ids: &[&str]) {
    for id in ids {
        session.given([SessionEvent::MessageSent(MessageSent {
            message_id: id.to_string(),
            delivery: crate::Delivery::Wake,
            text: format!("text of {id}"),
            sender: None,
            in_reply_to: None,
            run: 0,
            face: crate::Face::Driven,
            engine: String::new(),
            sender_turn: None,
            settled: false,
            requested: None,
        })]);
    }
}

/// Rule 6, R3: the ids a wake is issued for are recorded with it and folded
/// into `woken`, and a delivered message leaves the set: what a restarted
/// poster starts from is only what still waits.
#[test]
fn test_a_wake_records_the_ids_it_woke_for_until_they_are_delivered() {
    let mut session = Session::minted();
    sent(&mut session, &["m1", "m2"]);
    let events = session
        .run(IssueWake {
            nonce: NONCE.to_string(),
            woken: vec!["m1".to_string(), "m2".to_string()],
        })
        .unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::WakeIssued(WakeIssued {
            nonce: NONCE.to_string(),
            woken: vec!["m1".to_string(), "m2".to_string()],
        })]
    );
    assert_eq!(session.state().woken, ["m1", "m2"]);
    session.given([SessionEvent::MessagesDelivered(MessagesDelivered {
        message_ids: vec!["m1".to_string()],
    })]);
    assert_eq!(session.state().woken, ["m2"], "a delivered id is dropped");
}

// ------------------------------------------------ the watch, a recorded fact
//
// P5 (pattern 3 of the messages-only design). Replaces `SessionWatches`: the
// daemon's in-memory count of open `WatchSession` calls, from which
// "wakeable" was read. RED: the watch handlers are skeletons that record
// nothing and `wakeable` is always false.

const WATCHER: &str = "mcp:4242";

fn opened(watcher: &str) -> RecordWatchOpened {
    RecordWatchOpened {
        watcher: watcher.to_string(),
    }
}

fn closed(watcher: &str, cause: &str) -> RecordWatchClosed {
    RecordWatchClosed {
        watcher: watcher.to_string(),
        cause: cause.to_string(),
    }
}

/// A watch opened is recorded and makes the session wakeable.
#[test]
fn a_watch_opened_is_recorded_and_makes_the_session_wakeable() {
    let mut session = Session::minted_on("");
    assert!(!super::wakeable(&session.state()), "unwatched until opened");
    let events = session.fact(opened(WATCHER), "watch:s:mcp:4242:open");
    assert_eq!(
        events,
        vec![SessionEvent::WatchOpened(WatchOpened {
            watcher: WATCHER.to_string()
        })]
    );
    assert!(super::wakeable(&session.state()));
}

/// A watcher opening a watch twice holds one watch.
#[test]
fn a_watch_opened_twice_by_one_watcher_is_one() {
    let mut session = Session::minted();
    session.fact(opened(WATCHER), "watch:s:mcp:4242:open");
    assert!(session
        .fact(opened(WATCHER), "watch:s:mcp:4242:open:again")
        .is_empty());
    assert_eq!(session.state().watchers, vec![WATCHER.to_string()]);
}

/// A session stays wakeable until its last open watch closes.
#[test]
fn the_session_stays_wakeable_until_its_last_watch_closes() {
    let mut session = Session::minted_on("");
    session.fact(opened(WATCHER), "watch:s:mcp:4242:open");
    session.fact(opened("mcp:99"), "watch:s:mcp:99:open");
    assert_eq!(
        session.fact(closed(WATCHER, "dropped"), "watch:s:mcp:4242:close:1"),
        vec![SessionEvent::WatchClosed(WatchClosed {
            watcher: WATCHER.to_string(),
            cause: "dropped".to_string(),
        })]
    );
    assert!(super::wakeable(&session.state()), "another watch is open");
    session.fact(closed("mcp:99", "ended"), "watch:s:mcp:99:close:1");
    assert!(!super::wakeable(&session.state()));
}

/// Closing a watch the watcher does not hold records nothing.
#[test]
fn a_close_of_a_watcher_that_holds_none_records_nothing() {
    let mut session = Session::minted();
    assert!(session
        .fact(closed(WATCHER, "ended"), "watch:s:mcp:4242:close:1")
        .is_empty());
}

/// Replaces: a watch counted by a call that is open and forgotten by a daemon
/// that restarted. A watch is recorded; the daemon that starts closes what the
/// daemon before it left open, so a wake is never offered to a watcher whose
/// stream died with its daemon.
#[test]
fn a_watch_on_a_session_that_is_not_live_records_nothing() {
    let mut never = Session::new();
    assert!(never
        .fact(opened(WATCHER), "watch:s:mcp:4242:open")
        .is_empty());
}
