//! `WatchTop` (`ctxloom top`, DRAFT): a snapshot, then what changes, pushed
//! from the session index when it folds and never polled.

use daemon_proto::v1;

use crate::server::tests::{fixture, refused, resolve, Fixture, COMMIT};
use crate::titles::tests::{Declaring, WITHOUT_TITLER, WITH_TITLER};
use crate::titles::TITLING_OFF;
use session_index::State;

const PROJECT: &str = "projects/calm-quiet-heron";

/// The wait the application is given, on the test's runtime.
struct Wall;

impl crate::Timer for Wall {
    fn sleep(
        &self,
        wait: std::time::Duration,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        Box::pin(tokio::time::sleep(wait))
    }
}

/// The next event of `stream`, awaited.
async fn next_of(stream: &mut crate::TopStream) -> Option<v1::TopEvent> {
    stream.next_event(&Wall).await
}

async fn opened(harps: &[&str]) -> Fixture {
    let f = fixture();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    for harp in harps {
        f.mint(harp).await;
    }
    f.catch_up().await;
    f
}

fn request() -> v1::WatchTopRequest {
    v1::WatchTopRequest {
        parent: PROJECT.to_string(),
        ..v1::WatchTopRequest::default()
    }
}

/// The top view leaves an internal one-shot out unless asked for, or scoped to.
#[tokio::test]
async fn the_top_view_leaves_out_the_oneshots_unless_asked_or_scoped_to() {
    let f = fixture();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint_as("title-copper-moth", sessions::Origin::Internal)
        .await;
    f.catch_up().await;
    let seen = |request: v1::WatchTopRequest| {
        let api = &f.api;
        async move {
            let mut stream = api.watch_top(request).await.unwrap();
            names(&snapshot_of(next_of(&mut stream).await.unwrap()))
        }
    };
    assert_eq!(seen(request()).await, [session_name("amber-swift-owl")]);
    assert_eq!(
        seen(v1::WatchTopRequest {
            oneshots: true,
            ..request()
        })
        .await
        .len(),
        2
    );
    assert_eq!(
        seen(v1::WatchTopRequest {
            session: session_name("title-copper-moth"),
            ..request()
        })
        .await,
        [session_name("title-copper-moth")]
    );
}

fn session_name(harp: &str) -> String {
    format!("{PROJECT}/sessions/{harp}")
}

fn snapshot_of(event: v1::TopEvent) -> v1::TopSnapshot {
    match event.event {
        Some(v1::top_event::Event::Snapshot(snapshot)) => snapshot,
        other => panic!("not a snapshot: {other:?}"),
    }
}

fn names(snapshot: &v1::TopSnapshot) -> Vec<String> {
    snapshot.sessions.iter().map(|s| s.name.clone()).collect()
}

fn applied(
    session: v1::Session,
    latest: Option<i64>,
    working: bool,
    waiting: Option<(&str, i64)>,
) -> v1::Session {
    let at = |seconds| angzarr_embedded::Timestamp { seconds, nanos: 0 };
    let mut session = session;
    super::apply_activity(
        &mut session,
        latest.map(at),
        working,
        waiting.map(|(tool, since)| (tool.to_string(), at(since))),
    );
    session
}

/// Owner 2026-11-30: a turn in flight that waits on a tool is `waiting`, its
/// age counted from the tool's start, not the newest entry (words after the
/// start do not restart it); the tool is named in the message.
#[test]
fn test_a_live_session_waiting_on_a_tool_is_waiting_from_the_tools_start() {
    use v1::session::Activity;
    let live = session_at(v1::session::State::Live, 100, None);
    let waiting = applied(live, Some(300), true, Some(("Bash", 250)));
    assert_eq!(waiting.activity, Activity::WaitingOnTool as i32);
    assert_eq!(waiting.activity_tool.as_deref(), Some("Bash"));
    assert_eq!(waiting.state_change_time, stamped(250));
}

/// A live session whose turn is working with no tool wait names no tool and takes the newest entry's time, and a wait that outlived its turn counts as idle.
#[test]
fn test_a_session_not_waiting_names_no_tool_and_keeps_the_newest_entry() {
    use v1::session::Activity;
    let live = session_at(v1::session::State::Live, 100, None);
    let working = applied(live.clone(), Some(300), true, None);
    assert_eq!(working.activity, Activity::Working as i32);
    assert_eq!(working.activity_tool, None);
    assert_eq!(working.state_change_time, stamped(300));
    // A wait that outlived its turn is not one.
    let idle = applied(live, Some(300), false, Some(("Bash", 250)));
    assert_eq!(idle.activity, Activity::Idle as i32);
    assert_eq!(idle.activity_tool, None);
    assert_eq!(idle.state_change_time, stamped(300));
}

/// An ended session is never said to be waiting on a tool: it has no activity or tool and takes the newest entry's time.
#[test]
fn test_a_session_that_is_not_live_is_not_waiting() {
    use v1::session::Activity;
    let ended = session_at(v1::session::State::Ended, 100, Some(200));
    let said = applied(ended, Some(300), true, Some(("Bash", 250)));
    assert_eq!(said.activity, Activity::Unspecified as i32);
    assert_eq!(said.activity_tool, None);
    assert_eq!(said.state_change_time, stamped(300));
}

/// A top watch opens with a snapshot of the project's live sessions, leaving the ended out.
#[tokio::test]
async fn the_first_event_is_a_snapshot_of_the_projects_live_sessions() {
    let f = opened(&["amber-swift-owl", "ended-quiet-wren"]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    assert_eq!(names(&snapshot), vec![session_name("amber-swift-owl")]);
    assert_eq!(snapshot.sessions[0].state, v1::session::State::Live as i32);
}

/// A session minted after the snapshot reaches the watch as a session-changed event once the index folds it.
#[tokio::test]
async fn a_session_that_is_minted_after_arrives_as_session_changed_when_the_index_folds() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    f.mint("brisk-copper-moth").await;
    f.catch_up().await;
    match next_of(&mut stream).await.unwrap().event {
        Some(v1::top_event::Event::SessionChanged(changed)) => {
            assert_eq!(
                changed.session.unwrap().name,
                session_name("brisk-copper-moth")
            );
        }
        other => panic!("not session_changed: {other:?}"),
    }
}

/// A session lock let go just after the fold that woke the watch is still seen, so the session is removed from the view.
#[tokio::test]
async fn a_lock_let_go_just_after_the_fold_that_woke_the_watch_is_still_seen() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    let (told, mut events) = tokio::sync::mpsc::unbounded_channel();
    let reading = tokio::spawn(async move {
        while let Some(event) = next_of(&mut stream).await {
            if told.send(event).is_err() {
                return;
            }
        }
    });
    // A fold wakes it; the lock of the other session is let go after.
    f.mint("brisk-copper-moth").await;
    f.catch_up().await;
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("amber-swift-owl".to_string(), State::Ended);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut removed = false;
    while !removed && tokio::time::Instant::now() < deadline {
        if let Ok(Some(event)) =
            tokio::time::timeout(std::time::Duration::from_millis(100), events.recv()).await
        {
            removed = matches!(
                event.event,
                Some(v1::top_event::Event::SessionRemoved(ref gone))
                    if gone.name == session_name("amber-swift-owl")
            );
        }
    }
    drop(events);
    reading.abort();
    assert!(removed, "the released lock was never seen");
}

/// A lock let go long after every fold is seen once the index is notified, since nothing else would wake the watch.
#[tokio::test]
async fn a_lock_let_go_long_after_every_fold_is_seen_when_the_index_is_told() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    let (told, mut events) = tokio::sync::mpsc::unbounded_channel();
    let reading = tokio::spawn(async move {
        while let Some(event) = next_of(&mut stream).await {
            if told.send(event).is_err() {
                return;
            }
        }
    });
    // Past the looks the watch takes after a wake: only a notice can tell it.
    tokio::time::sleep(std::time::Duration::from_millis(2300)).await;
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("amber-swift-owl".to_string(), State::Ended);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(300), events.recv())
            .await
            .is_err(),
        "nothing told it yet"
    );
    f.index.notify();
    let event = tokio::time::timeout(std::time::Duration::from_secs(3), events.recv())
        .await
        .expect("the notice woke the watch")
        .expect("an event");
    assert!(
        matches!(
            event.event,
            Some(v1::top_event::Event::SessionRemoved(ref gone))
                if gone.name == session_name("amber-swift-owl")
        ),
        "{event:?}"
    );
    drop(events);
    reading.abort();
}

/// A session that stops matching the view (its lock was let go) is removed with the left-filter reason.
#[tokio::test]
async fn a_session_that_stops_matching_is_removed_with_the_reason_left_filter() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("amber-swift-owl".to_string(), State::Ended);
    f.mint("brisk-copper-moth").await;
    f.catch_up().await;
    let mut removed = None;
    for _ in 0..2 {
        if let Some(v1::top_event::Event::SessionRemoved(gone)) =
            next_of(&mut stream).await.unwrap().event
        {
            removed = Some(gone);
        }
    }
    let gone = removed.expect("the ended session left the live view");
    assert_eq!(gone.name, session_name("amber-swift-owl"));
    assert_eq!(
        gone.reason,
        v1::top_session_removed::Reason::LeftFilter as i32
    );
}

/// A view that names the ended state holds the ended sessions.
#[tokio::test]
async fn a_view_that_asks_for_ended_sessions_has_them() {
    let f = opened(&["amber-swift-owl", "ended-quiet-wren"]).await;
    let mut stream = f
        .api
        .watch_top(v1::WatchTopRequest {
            states: vec![v1::session::State::Ended as i32],
            ..request()
        })
        .await
        .unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    assert_eq!(names(&snapshot), vec![session_name("ended-quiet-wren")]);
}

/// With no states named, the view holds every session but the ended, as a
/// listing does (the live and the unknown); `ended` adds the ended ones.
#[tokio::test]
async fn a_view_leaves_out_the_ended_unless_asked_with_the_flag() {
    let f = opened(&["amber-swift-owl", "ended-quiet-wren", "unknown-calm-wren"]).await;
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("unknown-calm-wren".to_string(), State::Unknown);
    let seen = |ended: bool| {
        let api = &f.api;
        let wanted = v1::WatchTopRequest { ended, ..request() };
        async move {
            let mut stream = api.watch_top(wanted).await.unwrap();
            let mut seen = names(&snapshot_of(next_of(&mut stream).await.unwrap()));
            seen.sort();
            seen
        }
    };
    assert_eq!(
        seen(false).await,
        [
            session_name("amber-swift-owl"),
            session_name("unknown-calm-wren")
        ]
    );
    assert_eq!(
        seen(true).await,
        [
            session_name("amber-swift-owl"),
            session_name("ended-quiet-wren"),
            session_name("unknown-calm-wren")
        ]
    );
}

/// A one-session scope holds that session and no other.
#[tokio::test]
async fn a_one_session_scope_holds_that_session_alone() {
    let f = opened(&["amber-swift-owl", "brisk-copper-moth"]).await;
    let mut stream = f
        .api
        .watch_top(v1::WatchTopRequest {
            session: session_name("brisk-copper-moth"),
            ..request()
        })
        .await
        .unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    assert_eq!(names(&snapshot), vec![session_name("brisk-copper-moth")]);
}

/// A watch with nothing to say stays pending without ending or polling, and is dropped with its client.
#[tokio::test]
async fn a_watch_whose_client_is_gone_ends_with_its_drop_though_nothing_changes() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    let _snapshot = next_of(&mut stream).await.unwrap();
    // It awaits the models, which say nothing more: pending, on a runtime of
    // one thread, and dropped with its task when the client goes.
    let parked =
        tokio::time::timeout(std::time::Duration::from_millis(300), next_of(&mut stream)).await;
    assert!(
        parked.is_err(),
        "it ended or said something with nothing changed"
    );
    drop(stream);
}

/// An owner filter naming a session nobody has is refused as not found.
#[tokio::test]
async fn an_owner_filter_naming_a_session_nobody_has_is_refused() {
    let f = opened(&["amber-swift-owl"]).await;
    let (_, missing): (_, v1::SessionNotFound) = refused(
        f.api
            .watch_top(v1::WatchTopRequest {
                owners: vec!["far-heron".to_string()],
                ..request()
            })
            .await
            .map(|_| ()),
    );
    assert!(
        missing.name.ends_with("/sessions/far-heron"),
        "{}",
        missing.name
    );
}

/// A one-session scope naming a session nobody has is refused as not found.
#[tokio::test]
async fn a_scope_naming_a_session_nobody_has_is_refused() {
    let f = opened(&["amber-swift-owl"]).await;
    let (_, missing): (_, v1::SessionNotFound) = refused(
        f.api
            .watch_top(v1::WatchTopRequest {
                session: session_name("far-heron"),
                ..request()
            })
            .await
            .map(|_| ()),
    );
    assert_eq!(missing.name, session_name("far-heron"));
}

/// A log watch of a session nobody has is refused at once, not waited for.
#[tokio::test]
async fn a_log_asked_for_a_session_nobody_has_is_refused_and_not_waited_for() {
    let f = opened(&["amber-swift-owl"]).await;
    let (_, missing): (_, v1::SessionNotFound) = refused(
        f.api
            .watch_top(v1::WatchTopRequest {
                log_session: session_name("far-heron"),
                ..request()
            })
            .await
            .map(|_| ()),
    );
    assert_eq!(missing.name, session_name("far-heron"));
}

/// An agent filter keeps only sessions whose loadout names that agent, so a session with no
/// loadout, or another agent's, is left out; no filter keeps them all.
#[tokio::test]
async fn a_filter_on_an_agent_keeps_only_sessions_whose_loadout_names_it() {
    let f = fixture();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    for harp in ["amber-swift-owl", "brisk-copper-moth", "calm-plain-wren"] {
        f.mint(harp).await;
    }
    f.loadout("amber-swift-owl", "reviewer").await;
    f.loadout("brisk-copper-moth", "writer").await;
    f.catch_up().await;
    let seen = |agents: Vec<String>| {
        let api = &f.api;
        async move {
            let mut stream = api
                .watch_top(v1::WatchTopRequest {
                    agents,
                    ..request()
                })
                .await
                .unwrap();
            let mut seen = names(&snapshot_of(next_of(&mut stream).await.unwrap()));
            seen.sort();
            seen
        }
    };
    assert_eq!(
        seen(vec!["reviewer".to_string()]).await,
        [session_name("amber-swift-owl")]
    );
    assert_eq!(
        seen(vec!["reviewer".to_string(), "writer".to_string()]).await,
        [
            session_name("amber-swift-owl"),
            session_name("brisk-copper-moth")
        ]
    );
    assert_eq!(seen(Vec::new()).await.len(), 3, "no filter, every session");
}

/// The snapshot of a project with no sessions holds no sessions and no approvals.
#[tokio::test]
async fn the_snapshot_of_a_project_with_nothing_hosted_is_empty() {
    let f = opened(&[]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    assert!(snapshot.sessions.is_empty() && snapshot.approvals.is_empty());
}

use v1::log_lifecycle::Kind;

/// The kind of lifecycle entry `log` holds, if it holds one.
fn lifecycle_of(log: &v1::TopLog) -> Option<Kind> {
    match log.entry.as_ref()?.entry.as_ref()? {
        v1::log_entry::Entry::Lifecycle(l) => Kind::try_from(l.kind).ok(),
        _ => None,
    }
}

fn log_event(event: &Option<v1::top_event::Event>) -> Option<&v1::TopLog> {
    match event {
        Some(v1::top_event::Event::Log(log)) => Some(log),
        _ => None,
    }
}

/// A watch read on a task of its own, so a news that never comes fails the
/// test instead of hanging it.
struct Read {
    events: tokio::sync::mpsc::UnboundedReceiver<v1::TopEvent>,
    reading: tokio::task::JoinHandle<()>,
}

impl Read {
    fn of(mut stream: crate::TopStream) -> Read {
        let (told, events) = tokio::sync::mpsc::unbounded_channel();
        let reading = tokio::spawn(async move {
            while let Some(event) = next_of(&mut stream).await {
                if told.send(event).is_err() {
                    return;
                }
            }
        });
        Read { events, reading }
    }

    async fn next(&mut self) -> v1::TopEvent {
        tokio::time::timeout(std::time::Duration::from_secs(5), self.events.recv())
            .await
            .expect("the watch told nothing more")
            .expect("an event")
    }

    async fn end(self) {
        drop(self.events);
        self.reading.abort();
    }
}

fn watching_every_log() -> v1::WatchTopRequest {
    v1::WatchTopRequest {
        all_logs: true,
        ..request()
    }
}

/// A leaving session's pending log entries are told before its removal, so its last word is not lost.
#[tokio::test]
async fn a_leaving_sessions_pending_log_entries_are_told_before_its_removal() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(watching_every_log()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    let mut read = Read::of(stream);
    let started = read.next().await;
    assert!(log_event(&started.event).is_some_and(|log| lifecycle_of(log) == Some(Kind::Started)));
    // Its last word is folded into the timeline in the very look that finds
    // its lock let go: the entry is pending as the session leaves.
    f.close("amber-swift-owl").await;
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("amber-swift-owl".to_string(), State::Ended);
    f.catch_up_timelines().await;
    let told = [read.next().await.event, read.next().await.event];
    read.end().await;
    assert!(
        log_event(&told[0]).is_some_and(|log| lifecycle_of(log) == Some(Kind::Closed)),
        "its last entry comes first: {told:?}"
    );
    assert!(
        matches!(&told[1], Some(v1::top_event::Event::SessionRemoved(gone))
            if gone.name == session_name("amber-swift-owl")),
        "then its removal: {told:?}"
    );
}

/// A log entry folded after its session left the view is still told.
#[tokio::test]
async fn a_log_entry_folded_after_its_session_left_is_still_told() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(watching_every_log()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    next_of(&mut stream).await.unwrap();
    let mut read = Read::of(stream);
    // The lock is let go first; the word that explains it is folded later.
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("amber-swift-owl".to_string(), State::Ended);
    f.index.notify();
    let gone = read.next().await;
    assert!(matches!(
        gone.event,
        Some(v1::top_event::Event::SessionRemoved(_))
    ));
    f.close("amber-swift-owl").await;
    f.catch_up_timelines().await;
    let log = read.next().await;
    read.end().await;
    let told = log_event(&log.event).unwrap_or_else(|| panic!("not a log line: {log:?}"));
    assert_eq!(lifecycle_of(told), Some(Kind::Closed));
    assert!(told.session.ends_with("/sessions/amber-swift-owl"));
}

fn stamped(seconds: i64) -> Option<daemon_proto::google::protobuf::Timestamp> {
    Some(daemon_proto::google::protobuf::Timestamp { seconds, nanos: 0 })
}

fn session_at(state: v1::session::State, start: i64, end: Option<i64>) -> v1::Session {
    v1::Session {
        state: state as i32,
        start_time: stamped(start),
        end_time: end.and_then(stamped),
        ..v1::Session::default()
    }
}

/// The state-change time is the timeline's newest entry's time.
#[test]
fn test_the_timelines_newest_entry_is_the_state_change_time() {
    let session = session_at(v1::session::State::Live, 100, None);
    let latest = Some(angzarr_embedded::Timestamp {
        seconds: 250,
        nanos: 0,
    });
    assert_eq!(super::state_change_time(latest, &session), stamped(250));
}

/// With no status entry, a live session's state-change time is its start.
#[test]
fn test_with_no_status_entry_a_live_session_changed_state_when_it_started() {
    let session = session_at(v1::session::State::Live, 100, None);
    assert_eq!(super::state_change_time(None, &session), stamped(100));
}

/// With no status entry, an ended session's state-change time is its end.
#[test]
fn test_with_no_status_entry_an_ended_session_changed_state_when_it_ended() {
    let session = session_at(v1::session::State::Ended, 100, Some(400));
    assert_eq!(super::state_change_time(None, &session), stamped(400));
}

/// An ended session with no end time falls back to its start as its state-change time.
#[test]
fn test_an_ended_session_with_no_end_time_falls_back_to_its_start() {
    let session = session_at(v1::session::State::Ended, 100, None);
    assert_eq!(super::state_change_time(None, &session), stamped(100));
}

/// A live session is working while a turn is in flight, else idle.
#[test]
fn test_a_live_session_is_working_with_a_turn_in_flight_else_idle() {
    use v1::session::Activity;
    let live = session_at(v1::session::State::Live, 100, None);
    assert_eq!(super::activity(true, &live), Activity::Working);
    assert_eq!(super::activity(false, &live), Activity::Idle);
}

/// A session that is not live (ended or unknown) has no activity either way.
#[test]
fn test_a_session_that_is_not_live_has_no_activity() {
    use v1::session::Activity;
    for state in [v1::session::State::Ended, v1::session::State::Unknown] {
        let session = session_at(state, 100, Some(200));
        assert_eq!(super::activity(true, &session), Activity::Unspecified);
        assert_eq!(super::activity(false, &session), Activity::Unspecified);
    }
}

/// The snapshot's state-change time for a new session is the time of its started log entry.
#[tokio::test]
async fn test_the_snapshot_carries_the_time_of_the_sessions_started_entry() {
    let f = opened(&["amber-swift-owl"]).await;
    f.catch_up_timelines().await;
    let mut stream = f.api.watch_top(watching_every_log()).await.unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    let mut read = Read::of(stream);
    let started = read.next().await;
    let log = log_event(&started.event)
        .expect("the started entry")
        .clone();
    read.end().await;
    assert_eq!(lifecycle_of(&log), Some(Kind::Started));
    assert_eq!(snapshot.sessions[0].state_change_time, log.time);
}

/// A watch resumed at a `seq` (owner 2026-11-27, Q5) tells the entries from it
/// on: what it heard before is not told again, and nothing after is lost.
#[tokio::test]
async fn test_a_watch_resumed_at_a_log_seq_tells_the_entries_from_it_on() {
    let f = opened(&["amber-swift-owl"]).await;
    f.close("amber-swift-owl").await;
    f.catch_up_timelines().await;
    let mut stream = f.api.watch_top(watching_every_log()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    let mut read = Read::of(stream);
    let first = log_event(&read.next().await.event)
        .expect("started")
        .clone();
    let second = log_event(&read.next().await.event).expect("closed").clone();
    read.end().await;
    let (started, closed) = (first.entry.unwrap(), second.entry.unwrap());
    assert!(started.seq < closed.seq);

    let mut resumed = f
        .api
        .watch_top(v1::WatchTopRequest {
            log_from_seq: closed.seq,
            ..watching_every_log()
        })
        .await
        .unwrap();
    snapshot_of(next_of(&mut resumed).await.unwrap());
    let mut read = Read::of(resumed);
    let told = log_event(&read.next().await.event)
        .expect("a log entry")
        .clone();
    read.end().await;
    assert_eq!(
        told.entry.unwrap().seq,
        closed.seq,
        "the started entry is not told again"
    );
}

async fn within<T>(next: impl std::future::Future<Output = T>) -> Option<T> {
    tokio::time::timeout(std::time::Duration::from_secs(5), next)
        .await
        .ok()
}

/// A session minted in the project `project_harp` (id `project_id`).
async fn mint_elsewhere(f: &Fixture, project_harp: &str, project_id: &str, harp: &str) {
    use run_ports::Edge;
    let name = format!("projects/{project_harp}/sessions/{harp}");
    let cover = angzarr_embedded::v1::Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(sessions::SessionName::parse(&name).unwrap().root()),
        edition: None,
    };
    let mint = sessions::MintSession {
        harp: harp.to_string(),
        project_id: project_id.to_string(),
        project_dir: "/elsewhere".to_string(),
        output_dir: format!("/elsewhere/ctxloom/{harp}"),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    f.world
        .handle(sessions::keyed_book(cover, &mint, &format!("mint:{harp}")))
        .await
        .unwrap();
}

/// An owner filter naming a session of another project is refused in the project that lacks it, and accepted in that project and under every project.
#[tokio::test]
async fn an_owner_filter_naming_a_session_of_another_project_is_refused_there_only() {
    let f = crate::server::tests::fixture();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.api
        .resolve_project(v1::ResolveProjectRequest {
            project_id: "other-project".to_string(),
            ..resolve(COMMIT, "")
        })
        .await
        .unwrap();
    f.mint("amber-swift-owl").await;
    mint_elsewhere(&f, "other-project", "other-project", "bright-fox").await;
    f.catch_up().await;
    let watched = |parent: &str| v1::WatchTopRequest {
        parent: parent.to_string(),
        owners: vec!["bright-fox".to_string()],
        ..v1::WatchTopRequest::default()
    };
    let (_, missing): (_, v1::SessionNotFound) =
        refused(f.api.watch_top(watched(PROJECT)).await.map(|_| ()));
    assert!(
        missing.name.ends_with("/sessions/bright-fox"),
        "{missing:?}"
    );
    // Its own project, and every project, have it.
    assert!(f
        .api
        .watch_top(watched("projects/other-project"))
        .await
        .is_ok());
    assert!(f.api.watch_top(watched("projects/-")).await.is_ok());
}

/// An owner filter keeps the sessions that owner owns and no others.
#[tokio::test]
async fn an_owner_filter_keeps_the_sessions_that_owner_has_and_no_others() {
    let f = crate::server::tests::fixture();
    let (api, _index) = crate::approvals::tests::asking(&f, 300, vec!["tidy-wren"]).await;
    f.catch_up().await;
    let mut stream = api
        .watch_top(v1::WatchTopRequest {
            owners: vec!["amber-quiet-heron".to_string()],
            ..request()
        })
        .await
        .unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    assert_eq!(
        names(&snapshot),
        [crate::approvals::tests::CHILD_NAME.to_string()]
    );
}

/// The snapshot carries the approval asks waiting under the sessions in view.
#[tokio::test]
async fn the_snapshot_carries_the_asks_waiting_under_the_sessions_in_view() {
    let f = crate::server::tests::fixture();
    let (api, index) = crate::approvals::tests::asking(&f, 300, vec!["tidy-wren"]).await;
    f.catch_up().await;
    api.create_approval(crate::approvals::tests::create("toolu_1"))
        .await
        .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let mut stream = api.watch_top(request()).await.unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    assert_eq!(snapshot.approvals.len(), 1, "{snapshot:?}");
    assert_eq!(
        snapshot.approvals[0].name,
        "projects/calm-quiet-heron/approvals/ask-tidy-wren"
    );
}

/// A filter narrows the session table, never the asks: an ask on a session the
/// filters hide is still carried, and told when it is made.
#[tokio::test]
async fn a_filter_hiding_the_asking_session_does_not_hide_its_ask() {
    let f = crate::server::tests::fixture();
    let (api, index) = crate::approvals::tests::asking(&f, 300, vec!["tidy-wren"]).await;
    f.catch_up().await;
    api.create_approval(crate::approvals::tests::create("toolu_1"))
        .await
        .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let hiding = v1::WatchTopRequest {
        agents: vec!["an-agent-nobody-has".to_string()],
        ..request()
    };
    let mut stream = api.watch_top(hiding.clone()).await.unwrap();
    let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
    assert!(snapshot.sessions.is_empty(), "the filter hides the session");
    assert_eq!(snapshot.approvals.len(), 1, "{snapshot:?}");
    assert_eq!(
        snapshot.approvals[0].name,
        "projects/calm-quiet-heron/approvals/ask-tidy-wren"
    );
}

/// A new ask made after the snapshot wakes the watch with an approval-asked event.
#[tokio::test]
async fn an_ask_made_after_the_snapshot_wakes_the_watch() {
    let f = crate::server::tests::fixture();
    let (api, index) = crate::approvals::tests::asking(&f, 300, vec!["tidy-wren"]).await;
    f.catch_up().await;
    let mut stream = api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    api.create_approval(crate::approvals::tests::create("toolu_1"))
        .await
        .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let told = within(next_of(&mut stream))
        .await
        .expect("the ask woke the watch")
        .unwrap();
    assert!(
        matches!(told.event, Some(v1::top_event::Event::ApprovalAsked(_))),
        "{told:?}"
    );
}

/// A session destroyed after it left the view is told as removed for destruction, and the watch of every session stays open for the next.
#[tokio::test]
async fn a_session_destroyed_after_leaving_the_view_does_not_end_a_watch_of_every_session() {
    let f = crate::server::tests::fixture_folding();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.catch_up().await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    // It leaves the view (its lock let go), then is destroyed.
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("amber-swift-owl".to_string(), State::Ended);
    f.index.notify();
    let left = within(next_of(&mut stream)).await.unwrap().unwrap();
    assert!(
        matches!(&left.event, Some(v1::top_event::Event::SessionRemoved(r))
            if r.reason == v1::top_session_removed::Reason::LeftFilter as i32),
        "{left:?}"
    );
    let root = sessions::SessionName::parse(&session_name("amber-swift-owl"))
        .unwrap()
        .root();
    sessions_application::purge(
        &f.world.store,
        &*f.world,
        angzarr_embedded::StreamRef::main(
            sessions::SESSION_DOMAIN,
            uuid::Uuid::from_slice(&root.value).unwrap(),
        ),
    )
    .await
    .unwrap();
    let gone = within(next_of(&mut stream)).await.unwrap().unwrap();
    assert!(
        matches!(&gone.event, Some(v1::top_event::Event::SessionRemoved(r))
            if r.reason == v1::top_session_removed::Reason::Destroyed as i32),
        "{gone:?}"
    );
    // The watch is of every session, so it stays open for the next.
    f.mint("brisk-copper-moth").await;
    let next = within(next_of(&mut stream)).await.unwrap();
    assert!(
        matches!(
            next.map(|e| e.event),
            Some(Some(v1::top_event::Event::SessionChanged(_)))
        ),
        "the watch ended or told nothing"
    );
}

async fn asked_watch() -> (
    crate::server::tests::Fixture,
    crate::Api<crate::server::tests::World>,
    pending_approvals::PendingApprovals,
    crate::TopStream,
    v1::Approval,
) {
    let f = crate::server::tests::fixture();
    let (api, index) =
        crate::approvals::tests::asking(&f, 300, vec!["aaa-wren", "zzz-otter"]).await;
    f.catch_up().await;
    let made = api
        .create_approval(crate::approvals::tests::create("toolu_1"))
        .await
        .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let mut stream = api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    (f, api, index, stream, made)
}

/// An ask settled after the snapshot is told as settled, carrying the ask's new state.
#[tokio::test]
async fn an_ask_settled_after_the_snapshot_is_told_settled_with_its_answer() {
    let (f, api, index, mut stream, made) = asked_watch().await;
    api.answer_approval(crate::approvals::tests::answer(&made.name, "deny", "a-1"))
        .await
        .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let told = within(next_of(&mut stream)).await.expect("woken").unwrap();
    match told.event {
        Some(v1::top_event::Event::ApprovalSettled(settled)) => {
            let approval = settled.approval.expect("the settled ask");
            assert_eq!(approval.name, made.name);
            assert_ne!(approval.state, "waiting");
        }
        other => panic!("not settled: {other:?}"),
    }
}

/// B1: the watch keys the asks it told by their ids: when the first of two
/// same-named asks settles, the second takes its listed name, and the first
/// is told settled (not lost), the second left waiting.
#[tokio::test]
async fn a_settled_ask_is_told_though_another_takes_its_listed_name() {
    let f = crate::server::tests::fixture();
    let (api, index) = crate::approvals::tests::asking(&f, 300, vec!["same-wren"]).await;
    f.catch_up().await;
    let first = api
        .create_approval(crate::approvals::tests::create("toolu_1"))
        .await
        .unwrap();
    let second = api
        .create_approval(crate::approvals::tests::create("toolu_2"))
        .await
        .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let mut stream = api.watch_top(request()).await.unwrap();
    let opening = snapshot_of(next_of(&mut stream).await.unwrap());
    assert_eq!(opening.approvals.len(), 2);
    api.answer_approval(crate::approvals::tests::answer(
        &format!("projects/calm-quiet-heron/approvals/{}", first.uid),
        "deny",
        "a-1",
    ))
    .await
    .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let told = within(next_of(&mut stream)).await.expect("woken").unwrap();
    match told.event {
        Some(v1::top_event::Event::ApprovalSettled(settled)) => {
            let approval = settled.approval.expect("the settled ask");
            assert_eq!(approval.uid, first.uid);
            assert_ne!(approval.state, "waiting");
        }
        other => panic!("the first's settle was not told: {other:?}"),
    }
    assert_ne!(first.uid, second.uid);
}

/// An ask already told is not told again when another is made: only the new ask is.
#[tokio::test]
async fn an_ask_already_told_is_not_told_again_when_another_is_made() {
    let (f, api, index, mut stream, first) = asked_watch().await;
    let second = api
        .create_approval(crate::approvals::tests::create("toolu_2"))
        .await
        .unwrap();
    crate::approvals::tests::caught(&f, &index).await;
    let told = within(next_of(&mut stream)).await.expect("woken").unwrap();
    match told.event {
        Some(v1::top_event::Event::ApprovalAsked(asked)) => {
            assert_eq!(asked.approval.unwrap().name, second.name);
            assert_ne!(second.name, first.name);
        }
        other => panic!("not an ask: {other:?}"),
    }
}

/// A session destroyed while in view is told as removed, and the watch stays open while others remain.
#[tokio::test]
async fn a_session_destroyed_while_in_view_does_not_end_a_watch_with_others_left() {
    let f = crate::server::tests::fixture_folding();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("brisk-fox").await;
    f.catch_up().await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    assert_eq!(
        snapshot_of(next_of(&mut stream).await.unwrap())
            .sessions
            .len(),
        2
    );
    let root = sessions::SessionName::parse(&session_name("amber-swift-owl"))
        .unwrap()
        .root();
    sessions_application::purge(
        &f.world.store,
        &*f.world,
        angzarr_embedded::StreamRef::main(
            sessions::SESSION_DOMAIN,
            uuid::Uuid::from_slice(&root.value).unwrap(),
        ),
    )
    .await
    .unwrap();
    let gone = within(next_of(&mut stream)).await.unwrap().unwrap();
    assert!(
        matches!(&gone.event, Some(v1::top_event::Event::SessionRemoved(r))
            if r.reason == v1::top_session_removed::Reason::Destroyed as i32),
        "{gone:?}"
    );
    f.mint("quiet-wren").await;
    let next = within(next_of(&mut stream)).await.unwrap();
    assert!(
        next.is_some(),
        "the watch ended with a session left in view"
    );
}

/// A subtree scope holds the whole chain of a session's descendants at any depth, and not unrelated sessions.
#[tokio::test]
async fn a_subtree_scope_holds_the_whole_chain_of_descendants() {
    let f = crate::server::tests::fixture();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    // A chain four deep, minted newest first so a single pass cannot find it.
    let mut previous = String::new();
    let chain = ["amber-swift-owl", "brisk-fox", "quiet-wren", "tidy-hare"];
    for harp in chain {
        mint_owned(&f, harp, &previous).await;
        previous = session_name(harp);
    }
    mint_owned(&f, "stray-moth", "").await;
    f.catch_up().await;
    let mut stream = f
        .api
        .watch_top(v1::WatchTopRequest {
            session: session_name("amber-swift-owl"),
            subtree: true,
            ..request()
        })
        .await
        .unwrap();
    let mut held = names(&snapshot_of(next_of(&mut stream).await.unwrap()));
    held.sort();
    let mut expected: Vec<String> = chain.iter().map(|h| session_name(h)).collect();
    expected.sort();
    assert_eq!(held, expected);
}

/// A session of the fixture's project minted under `owner` (a full name, or
/// none).
async fn mint_owned(f: &Fixture, harp: &str, owner: &str) {
    use run_ports::Edge;
    let name = session_name(harp);
    let cover = angzarr_embedded::v1::Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(sessions::SessionName::parse(&name).unwrap().root()),
        edition: None,
    };
    let mint = sessions::MintSession {
        harp: harp.to_string(),
        project_id: crate::server::tests::PROJECT.to_string(),
        project_dir: crate::server::tests::ROOT.to_string(),
        output_dir: format!("{}/ctxloom/{harp}", crate::server::tests::ROOT),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 1,
        owner: (!owner.is_empty()).then(|| sessions::SessionRef {
            project_id: crate::server::tests::PROJECT.to_string(),
            session: sessions::SessionName::parse(owner).unwrap().uid(),
        }),
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    f.world
        .handle(sessions::keyed_book(cover, &mint, &format!("mint:{harp}")))
        .await
        .unwrap();
}

/// A session awaiting a titler, in a project whose config names none, is said
/// to have titling off as the top view reads it; the config is read, nothing is
/// recorded on the session.
#[tokio::test]
async fn the_top_view_says_titling_is_off_where_the_config_names_no_titling_agent() {
    let failure_in = |layer: &'static str| async move {
        let f = fixture();
        f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
        f.mint("amber-swift-owl").await;
        f.prompt("amber-swift-owl").await;
        f.catch_up().await;
        let api = f.reading(std::sync::Arc::new(Declaring(layer)));
        let mut stream = api.watch_top(request()).await.unwrap();
        let snapshot = snapshot_of(next_of(&mut stream).await.unwrap());
        assert_eq!(snapshot.sessions.len(), 1);
        snapshot.sessions[0].title_failure.clone()
    };
    assert_eq!(failure_in(WITHOUT_TITLER).await, TITLING_OFF);
    assert_eq!(failure_in(WITH_TITLER).await, "");
}

fn outbox_in(phase: sessions::OutboxPhase, entries: u32) -> sessions::OutboxState {
    sessions::OutboxState {
        phase,
        entries,
        oldest: Some(angzarr_embedded::Timestamp {
            seconds: 120,
            nanos: 0,
        }),
        at: angzarr_embedded::Timestamp {
            seconds: 300,
            nanos: 0,
        },
        flushed_key: String::new(),
        delivered: 0,
        duplicate: 0,
        set_aside: 0,
        said_key: String::new(),
    }
}

fn with_outbox(outbox: Option<&sessions::OutboxState>) -> Option<v1::SessionOutbox> {
    let mut session = session_at(v1::session::State::Live, 100, None);
    super::apply_outbox(&mut session, outbox);
    session.outbox
}

/// A queued outbox is said on the row with how many records it holds and how
/// old the oldest is.
#[test]
fn test_a_queued_outbox_is_said_with_its_count_and_its_oldest() {
    let said = with_outbox(Some(&outbox_in(sessions::OutboxPhase::Queued, 3)))
        .expect("an outbox fact is said");
    assert_eq!(said.phase, v1::session_outbox::Phase::Queued as i32);
    assert_eq!(said.entries, 3);
    assert_eq!(said.oldest, stamped(120));
}

/// A draining outbox is said draining with its count, and a clear one clear.
#[test]
fn test_a_draining_and_a_clear_outbox_are_said_as_they_are() {
    let draining = with_outbox(Some(&outbox_in(sessions::OutboxPhase::Draining, 2))).unwrap();
    assert_eq!(draining.phase, v1::session_outbox::Phase::Draining as i32);
    assert_eq!(draining.entries, 2);
    let clear = with_outbox(Some(&outbox_in(sessions::OutboxPhase::Clear, 0))).unwrap();
    assert_eq!(clear.phase, v1::session_outbox::Phase::Clear as i32);
}

/// No outbox fact, no outbox on the row: a session that never held a record
/// says nothing.
#[test]
fn test_a_session_with_no_outbox_fact_says_no_outbox() {
    assert_eq!(with_outbox(None), None);
}

/// viewless-porridge: a session's state is its lock file, read from disk. A
/// reader that probes it while holding the session index's lock blocks every
/// commit's fold (the fold needs that lock) for as many probes as there are
/// sessions: the index is copied out, let go, and only then are the states
/// probed.
#[tokio::test(flavor = "multi_thread")]
async fn a_top_snapshot_probes_no_lock_file_while_it_holds_the_session_index() {
    let f = opened(&["amber-swift-owl", "kind-quiet-owl"]).await;
    *f.locks.2.lock().unwrap() = Some(f.index.clone());
    f.api.watch_top(request()).await.expect("a watch opens");
    let probes = f.locks.3.lock().unwrap().clone();
    assert!(!probes.is_empty(), "the states were probed");
    assert!(
        probes.iter().all(|free| *free),
        "the index lock was held during a probe: {probes:?}"
    );
}

/// The same for the listing and for one session: neither probes a lock file
/// with the session index held.
#[tokio::test(flavor = "multi_thread")]
async fn a_listing_and_a_get_probe_no_lock_file_while_they_hold_the_session_index() {
    let f = opened(&["amber-swift-owl", "kind-quiet-owl"]).await;
    *f.locks.2.lock().unwrap() = Some(f.index.clone());
    f.api
        .list_sessions(v1::ListSessionsRequest {
            parent: PROJECT.to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .expect("listed");
    f.api
        .get_session(v1::GetSessionRequest {
            name: session_name("amber-swift-owl"),
            ..v1::GetSessionRequest::default()
        })
        .await
        .expect("got");
    let probes = f.locks.3.lock().unwrap().clone();
    assert!(probes.len() >= 3, "{probes:?}");
    assert!(probes.iter().all(|free| *free), "{probes:?}");
}

/// Whether the session view of `stream` is woken now: a model it reads moved
/// past what it last read. Polled once, never waited on.
fn woken(stream: &mut crate::TopStream) -> bool {
    use std::future::Future as _;
    let watching = stream.state();
    let moved = std::pin::pin!(watching.scene.moved(watching.seen));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    moved.poll(&mut cx).is_ready()
}

/// A prompt past the session `harp`'s first: a transcript line and nothing
/// any row shows.
async fn prompt_again(f: &Fixture, harp: &str) {
    use run_ports::Edge as _;
    let cover = f.first_run(harp).await;
    let prompt = runs::RecordPromptSubmitted {
        prompt_id: "p2".to_string(),
        prompt: "and the tests".to_string(),
        ..Default::default()
    };
    let book = sessions::fact_book(cover, &prompt, &format!("prompt-again:{harp}"));
    f.world.record(book).await.unwrap();
}

/// The next event, which must be the session `harp` changed: its session.
async fn changed_session(stream: &mut crate::TopStream, harp: &str) -> v1::Session {
    match next_of(stream).await.unwrap().event {
        Some(v1::top_event::Event::SessionChanged(changed)) => {
            let session = changed.session.unwrap();
            assert_eq!(session.name, session_name(harp));
            session
        }
        other => panic!("not session_changed: {other:?}"),
    }
}

/// A transcript line that changes nothing a session's row shows (a prompt past
/// its first) folds into the session index but does not wake the session view:
/// a deck is not refreshed for every line an agent says.
#[tokio::test]
async fn a_transcript_only_fold_does_not_wake_the_session_view() {
    let f = opened(&["amber-swift-owl"]).await;
    f.prompt("amber-swift-owl").await;
    f.catch_up().await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    assert!(!woken(&mut stream), "nothing changed yet");
    let position = f.index.position();
    prompt_again(&f, "amber-swift-owl").await;
    f.catch_up().await;
    assert!(f.index.position() > position, "the line was folded");
    assert!(!woken(&mut stream), "a transcript-only fold woke the view");
}

/// A change a row shows (the first prompt, the session's summary) wakes the
/// session view, and the change is told with the session's new row.
#[tokio::test]
async fn a_real_change_wakes_the_session_view_with_its_new_row() {
    let f = opened(&["amber-swift-owl"]).await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    snapshot_of(next_of(&mut stream).await.unwrap());
    f.prompt("amber-swift-owl").await;
    f.catch_up().await;
    assert!(woken(&mut stream), "a row's change did not wake the view");
    let session = changed_session(&mut stream, "amber-swift-owl").await;
    assert_eq!(session.summary, "fix the build");
}

// ---- a run's watch is its own subtree's ---------------------------------

/// Two trees: `amber-swift-owl` with a child and a grandchild, and
/// `calm-river-fox` with a child, all of one project.
async fn two_trees() -> Fixture {
    let f = fixture();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("calm-river-fox").await;
    f.mint_under("amber-swift-owl", "brisk-copper-moth").await;
    f.mint_under("brisk-copper-moth", "tidy-small-wren").await;
    f.mint_under("calm-river-fox", "bold-grey-hare").await;
    f.catch_up().await;
    f
}

fn as_run(session: &str) -> v1::WatchTopRequest {
    v1::WatchTopRequest {
        requester: session_name(session),
        ..request()
    }
}

/// A run's watch of everything holds its own session and its descendants
/// (children, grandchildren), and no session of another tree.
#[tokio::test]
async fn a_runs_watch_holds_its_own_subtree_and_no_session_outside_it() {
    let f = two_trees().await;
    let mut stream = f.api.watch_top(as_run("amber-swift-owl")).await.unwrap();
    let mut seen = names(&snapshot_of(next_of(&mut stream).await.unwrap()));
    seen.sort();
    assert_eq!(
        seen,
        [
            session_name("amber-swift-owl"),
            session_name("brisk-copper-moth"),
            session_name("tidy-small-wren"),
        ]
    );
}

/// The user's watch (no requester) holds every session.
#[tokio::test]
async fn the_users_watch_holds_every_session() {
    let f = two_trees().await;
    let mut stream = f.api.watch_top(request()).await.unwrap();
    assert_eq!(
        names(&snapshot_of(next_of(&mut stream).await.unwrap())).len(),
        5
    );
}

/// A child minted under the run after the watch opened arrives as a change,
/// and one minted in another tree before it never does.
#[tokio::test]
async fn a_runs_watch_is_told_of_a_new_child_and_never_of_a_stranger() {
    let f = two_trees().await;
    let mut stream = f.api.watch_top(as_run("amber-swift-owl")).await.unwrap();
    let _ = next_of(&mut stream).await.unwrap();
    f.mint_under("calm-river-fox", "late-red-stoat").await;
    f.mint_under("amber-swift-owl", "zesty-pale-lynx").await;
    f.catch_up().await;
    let told = within(next_of(&mut stream)).await.flatten().unwrap();
    match told.event {
        Some(v1::top_event::Event::SessionChanged(changed)) => assert_eq!(
            changed.session.unwrap().name,
            session_name("zesty-pale-lynx")
        ),
        other => panic!("not the child's arrival: {other:?}"),
    }
}

/// A run asking for a session of another tree, by scope, log or owner, is
/// told there is no such session: it cannot tell one from a stranger's.
#[tokio::test]
async fn a_run_naming_a_session_outside_its_subtree_is_told_it_does_not_exist() {
    let f = two_trees().await;
    let outside = [
        v1::WatchTopRequest {
            session: session_name("bold-grey-hare"),
            ..as_run("amber-swift-owl")
        },
        v1::WatchTopRequest {
            session: session_name("calm-river-fox"),
            subtree: true,
            ..as_run("amber-swift-owl")
        },
        v1::WatchTopRequest {
            log_session: session_name("calm-river-fox"),
            ..as_run("amber-swift-owl")
        },
        v1::WatchTopRequest {
            owners: vec!["calm-river-fox".to_string()],
            ..as_run("amber-swift-owl")
        },
    ];
    for request in outside {
        let (_, missing): (_, v1::SessionNotFound) =
            refused(f.api.watch_top(request.clone()).await.map(|_| ()));
        assert!(!missing.name.is_empty(), "{request:?}");
    }
}

/// A run may scope its watch to a descendant of its own.
#[tokio::test]
async fn a_run_may_scope_its_watch_to_a_descendant() {
    let f = two_trees().await;
    let mut stream = f
        .api
        .watch_top(v1::WatchTopRequest {
            session: session_name("brisk-copper-moth"),
            subtree: true,
            log_session: session_name("amber-swift-owl"),
            ..as_run("amber-swift-owl")
        })
        .await
        .unwrap();
    let mut seen = names(&snapshot_of(next_of(&mut stream).await.unwrap()));
    seen.sort();
    assert_eq!(
        seen,
        [
            session_name("brisk-copper-moth"),
            session_name("tidy-small-wren")
        ]
    );
}
