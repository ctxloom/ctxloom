//! `WatchSession` and what `GetSession` says of the terminal wake (owner
//! ruling 2026-11-18).

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::v1::Cover;
use daemon_proto::v1;
use run_ports::Edge;

use crate::server::tests::{fixture, refused, resolve, Fixture, COMMIT};
use crate::watch::WATCH_BEFORE_START_UP;
use daemon_api_contract::ApiError;

const NAME: &str = "projects/calm-quiet-heron/sessions/amber-swift-owl";
const NONCE: &str = "0123456789abcdef";

/// `command` on the session `NAME` names, keyed `key`.
async fn on_session<M: angzarr_embedded::markup::DomainMessage>(
    f: &Fixture,
    command: &M,
    key: &str,
) {
    let root = sessions::SessionName::parse(NAME).unwrap().root();
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    f.world
        .handle(sessions::keyed_book(cover, command, key))
        .await
        .unwrap();
}

async fn watched() -> (Fixture, Arc<daemon_application::WatchPace>) {
    let f = fixture(vec!["calm-quiet-heron"]);
    let watches = daemon_application::WatchPace::new(Duration::from_secs(600));
    let f = Fixture {
        api: f.api.watching(Arc::clone(&watches)),
        ..f
    };
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    // An engine no runner hosts: only a watch makes its session wakeable.
    f.mint_on("amber-swift-owl", sessions::Origin::Session, "opencode")
        .await;
    f.catch_up().await;
    (f, watches)
}

fn watch_of(name: &str) -> v1::WatchSessionRequest {
    v1::WatchSessionRequest {
        name: name.to_string(),
    }
}

async fn shown(f: &Fixture) -> v1::Session {
    f.api
        .get_session(v1::GetSessionRequest {
            name: NAME.to_string(),
            detail: false,
        })
        .await
        .unwrap()
}

/// A watch opens with the session's current signal, records the session wakeable while it is open, and records it closed once dropped; the close is registered with the holders so the daemon's exit waits for it.
#[tokio::test]
async fn a_watch_opens_with_the_sessions_signal_and_makes_it_wakeable_while_open() {
    let (f, _watches) = watched().await;
    let holders = crate::Holders::default();
    let f = Fixture {
        api: f.api.holding(holders.clone()),
        ..f
    };
    assert!(!shown(&f).await.wakeable);
    on_session(
        &f,
        &sessions::IssueWake {
            nonce: NONCE.to_string(),
            woken: Vec::new(),
        },
        "wake:1",
    )
    .await;
    f.catch_up().await;
    let mut stream = f.api.watch_session(watch_of(NAME)).await.unwrap();
    let first = stream.next_change().await;
    assert_eq!(first.outstanding_wake, NONCE);
    f.catch_up().await;
    assert!(shown(&f).await.wakeable, "its watch is recorded open");
    drop(stream);
    // The close is a fact recorded as the stream goes, by a task registered
    // with the holders: the daemon's exit waits for it, and so does this.
    assert_eq!(holders.open(), 1, "the close's write is registered");
    holders.end().await;
    f.catch_up().await;
    assert!(!shown(&f).await.wakeable, "its watch is recorded closed");
}

/// Rule 6, R3: the signal a restarted poster's watch opens with names the ids
/// the recorded wake was issued for, read from the folded session.
#[tokio::test]
async fn test_a_watch_opens_with_the_ids_already_woken_for() {
    let (f, _watches) = watched().await;
    on_session(
        &f,
        &sessions::IssueWake {
            nonce: NONCE.to_string(),
            woken: vec!["m1".to_string()],
        },
        "wake:1",
    )
    .await;
    f.catch_up().await;
    let mut stream = f.api.watch_session(watch_of(NAME)).await.unwrap();
    assert_eq!(stream.next_change().await.woken, ["m1"]);
}

/// A restarted daemon closes the watches its store holds open once its
/// start-up has caught up (`close_stale_watches`), and it is advertised
/// before that. A watch opened in between would be recorded, then closed by
/// that sweep while its stream stays open: the session reads unwakeable for
/// as long as its MCP server holds the stream. The watch waits for the
/// start-up (its caller opens it again), so none is recorded before.
#[tokio::test]
async fn test_a_watch_is_refused_and_not_recorded_while_the_daemon_starts_up() {
    let (f, _watches) = watched().await;
    *f.hosting.starting.lock().unwrap() = true;
    let opened = f.api.watch_session(watch_of(NAME)).await;
    let Err(ApiError::Failed { detail }) = opened else {
        panic!("a watch of a starting daemon is refused");
    };
    assert_eq!(detail, WATCH_BEFORE_START_UP);
    f.catch_up().await;
    assert!(!shown(&f).await.wakeable, "no watch was recorded");
    *f.hosting.starting.lock().unwrap() = false;
    let _stream = f.api.watch_session(watch_of(NAME)).await.unwrap();
    f.catch_up().await;
    assert!(shown(&f).await.wakeable, "once started up, it is watched");
}

/// A watch of a session nobody recorded is refused as not found, and a malformed name is refused for its shape.
#[tokio::test]
async fn a_watch_of_a_session_nobody_holds_or_of_no_name_is_refused() {
    let (f, _) = watched().await;
    let (_, missing): (_, v1::SessionNotFound) = refused(
        f.api
            .watch_session(watch_of("projects/calm-quiet-heron/sessions/far-heron"))
            .await
            .map(|_| ()),
    );
    assert_eq!(missing.name, "projects/calm-quiet-heron/sessions/far-heron");
    let (_, invalid): (_, v1::NameInvalid) = refused(
        f.api
            .watch_session(watch_of("amber-swift-owl"))
            .await
            .map(|_| ()),
    );
    assert_eq!(invalid.reason, "shape");
}

/// A watch is a future: with nothing changed it is pending (on a runtime of
/// one thread, which a thread parked on a condvar would block), and a change
/// the projections fold wakes it with the new signal.
#[tokio::test]
async fn a_watch_awaits_a_change_without_a_thread_and_yields_it() {
    let (f, _watches) = watched().await;
    let mut stream = f.api.watch_session(watch_of(NAME)).await.unwrap();
    assert_eq!(stream.next_change().await, stream.current().await);
    let waiting = tokio::time::timeout(Duration::from_millis(100), stream.next_change()).await;
    assert!(waiting.is_err(), "nothing changed: the watch waits");
    on_session(
        &f,
        &sessions::IssueWake {
            nonce: NONCE.to_string(),
            woken: Vec::new(),
        },
        "wake:1",
    )
    .await;
    f.catch_up().await;
    let changed = tokio::time::timeout(Duration::from_secs(5), stream.next_change())
        .await
        .expect("the change wakes the watch");
    assert_eq!(changed.outstanding_wake, NONCE);
}

/// `session show` says a wake was sent and not answered: disarmed, nothing
/// issued or redeemed after it; and outstanding while it is.
#[tokio::test]
async fn get_session_says_a_wake_outstanding_and_one_not_answered() {
    let (f, _) = watched().await;
    assert_eq!(shown(&f).await.wake, "");
    on_session(
        &f,
        &sessions::IssueWake {
            nonce: NONCE.to_string(),
            woken: Vec::new(),
        },
        "wake:1",
    )
    .await;
    f.catch_up().await;
    assert_eq!(shown(&f).await.wake, "outstanding");
    on_session(
        &f,
        &sessions::DisarmWake {
            nonce: NONCE.to_string(),
        },
        "disarm:1",
    )
    .await;
    f.catch_up().await;
    assert_eq!(shown(&f).await.wake, "not answered");
}

/// The daemon's loop holds the board and then reads the pending messages
/// (`Daemon::plan`), so a watch that holds the pending messages while it
/// waits for the board is the other half of a deadlock (2026-11-25: the
/// loop, every watch and the kernel's projections all stuck). While the
/// board is held elsewhere, a watch opening must not keep the pending
/// messages locked: a reader of them must still get through.
#[tokio::test]
async fn a_watch_waiting_for_the_board_holds_no_pending_messages() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let (f, _watches) = watched().await;
    let handle = tokio::runtime::Handle::current();
    let reads = AtomicUsize::new(0);
    let done = AtomicBool::new(false);
    let board = f.board.board();
    let (stalled, waited) = std::thread::scope(|scope| {
        scope.spawn(|| {
            // Opens the watch: blocks on the board we hold.
            let _ = handle.block_on(f.api.watch_session(watch_of(NAME)));
        });
        scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                drop(f.pending.pending());
                reads.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        // Bounded: the reader's progress is judged, never waited on.
        std::thread::sleep(Duration::from_millis(500));
        let before = reads.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(500));
        let after = reads.load(Ordering::SeqCst);
        drop(board);
        done.store(true, Ordering::SeqCst);
        (after == before, after)
    });
    assert!(
        !stalled,
        "a reader of the pending messages stalled behind a watch waiting for the board (read {waited} times)"
    );
}

/// A book the kernel folded is visible to the very next read of the index, with no catch-up round between, and the fold moves the index's position.
#[tokio::test]
async fn test_a_book_the_kernel_folded_is_visible_to_the_very_next_read() {
    let index = session_index::SessionIndexes::default();
    let world = crate::server::tests::World::folding(Some(index.clone()));
    let name = "projects/calm-quiet-heron/sessions/amber-swift-owl";
    let root = sessions::SessionName::parse(name).unwrap().root();
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    let mint = sessions::MintSession {
        harp: "amber-swift-owl".to_string(),
        project_id: "p".to_string(),
        project_dir: "/work".to_string(),
        output_dir: "/work/ctxloom/amber-swift-owl".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    let uid = sessions::SessionName::parse(name).unwrap().uid();
    assert!(index.index().find_by_id(&uid).is_none(), "nothing yet");
    world
        .handle(sessions::keyed_book(cover, &mint, "mint:amber-swift-owl"))
        .await
        .unwrap();
    let position = index.position();
    assert!(
        index.index().find_by_id(&uid).is_some(),
        "the committed session is in the index, no catch-up and no round between"
    );
    assert!(position > 0, "and the fold moved the index's position");
}

/// A child's wake to its owner is held while the child's turn is in flight,
/// so the owner's watch does not signal it.
#[tokio::test]
async fn a_watch_does_not_signal_the_report_of_a_child_still_working() {
    let (f, _watches) = watched().await;
    let mut stream = f.api.watch_session(watch_of(NAME)).await.unwrap();
    stream.next_change().await;
    f.catch_up().await;
    assert!(shown(&f).await.wakeable, "its watch is recorded open");
    f.report_while_working("amber-swift-owl", "kind-quiet-owl", "r1", "all done")
        .await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let signal = stream.current().await;
    assert!(signal.wakes.is_empty(), "{signal:?}");
}
