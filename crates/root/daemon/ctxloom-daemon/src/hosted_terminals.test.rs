//! What the daemon reads back of a frontend's reports, and what a prepared
//! session's end says on its watch.

use angzarr_embedded::v1::{event_page, EventPage};
use angzarr_embedded::Any;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::{CommandBook, Cover, ReferenceBook};
use angzarr_embedded::{Answered, Failure, Rejected, StoreError};
use daemon_application::{FrontendReports, Seen, Waits};
use run_ports::{Arrival, Edge, LaunchAt, Unserved};

use super::{seen_in, StoreReports, Waited};

fn page(any: Any) -> EventPage {
    EventPage {
        body: Some(event_page::Body::Event(any)),
        ..EventPage::default()
    }
}

fn any_of<M: angzarr_embedded::markup::DomainMessage>(message: &M) -> Any {
    Any::from_msg(&message.to_wire()).unwrap()
}

/// The daemon reads a run's start then its end as the exit; an end with no start before it is a
/// failure that it never started.
#[test]
fn the_daemon_reads_the_start_then_the_end_as_the_exit() {
    let started = page(any_of(&runs::RunnerStartedRecorded {
        runtime: "claude-code".to_string(),
        workspace: String::new(),
        pid: 7,
    }));
    let ended = page(any_of(&runs::RunEnded {
        cause: runs::EndCause::RunnerExit,
        exit_code: Some(3),
        detail: String::new(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
        session: String::new(),
        stop_cause: String::new(),
        native_bound: false,
        incarnation: 1,
        unfinished: Vec::new(),
        viewed_trees: Vec::new(),
        exit_signal: Some(9),

        unfinished_messages: Vec::new(),
    }));
    let seen = seen_in(Seen::default(), std::slice::from_ref(&started), &[]);
    assert_eq!(seen.started, Some(7));
    assert_eq!(seen.exited, None);
    let seen = seen_in(Seen::default(), &[started, ended.clone()], &[]);
    let exit = seen.exited.expect("it exited");
    assert_eq!((exit.code, exit.signal), (Some(3), Some(9)));
    assert!(seen.failed.is_none());
    // An end before any start: it never started.
    let seen = seen_in(Seen::default(), &[ended], &[]);
    assert!(seen.failed.is_some());
    assert!(!seen.closed);
}

/// A session-closed event on the session stream is read as the session being closed.
#[test]
fn the_daemon_reads_the_session_closed() {
    let closed = page(any_of(&sessions::SessionClosed {
        cause: "user".to_string(),
        requester: None,
        ..Default::default()
    }));
    assert!(seen_in(Seen::default(), &[], &[closed]).closed);
}

/// An edge over streams held in memory, counting the pages it hands out, the
/// reads it answers and the head lookups it answers.
struct Counting {
    streams: Mutex<Vec<(Cover, Vec<EventPage>)>>,
    handed: AtomicUsize,
    reads: AtomicUsize,
    heads: AtomicUsize,
    failing: std::sync::atomic::AtomicBool,
}

impl Counting {
    fn new() -> Arc<Counting> {
        Arc::new(Counting {
            streams: Mutex::new(Vec::new()),
            handed: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            heads: AtomicUsize::new(0),
            failing: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn push(&self, cover: &Cover, any: Any) {
        let mut streams = self.streams.lock().unwrap();
        let at = match streams.iter().position(|(c, _)| c == cover) {
            Some(at) => at,
            None => {
                streams.push((cover.clone(), Vec::new()));
                streams.len() - 1
            }
        };
        let pages = &mut streams[at].1;
        let mut next = page(any);
        next.sequence = Some(angzarr_embedded::v1::Sequence::at(pages.len() as u64));
        pages.push(next);
    }

    fn reset(&self) {
        self.handed.store(0, Ordering::SeqCst);
        self.reads.store(0, Ordering::SeqCst);
        self.heads.store(0, Ordering::SeqCst);
    }
}

impl Edge for Counting {
    async fn serve(&self, _: CommandBook, _: Arrival) -> Result<Answered, Unserved> {
        std::future::pending().await
    }

    async fn handle(&self, _: CommandBook) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn record(&self, _: ReferenceBook) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(StoreError::transient(
                angzarr_embedded::angzarr_ports::Cause::new("test.read-failed", []),
            ));
        }
        let pages: Vec<EventPage> = self
            .streams
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| c == cover)
            .flat_map(|(_, pages)| {
                pages
                    .iter()
                    .filter(|p| p.sequence.map_or(0, |at| at.sequence) >= from)
                    .cloned()
            })
            .collect();
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.handed.fetch_add(pages.len(), Ordering::SeqCst);
        Ok(pages)
    }

    async fn head(&self, cover: &Cover) -> Result<u64, StoreError> {
        self.heads.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .streams
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| c == cover)
            .map(|(_, pages)| pages.len() as u64)
            .sum())
    }
}

fn an_event() -> Any {
    any_of(&runs::LeaseTaken::default())
}

fn started() -> Any {
    any_of(&runs::RunnerStartedRecorded {
        runtime: "claude-code".to_string(),
        workspace: String::new(),
        pid: 7,
    })
}

struct Followed {
    runtime: tokio::runtime::Runtime,
    edge: Arc<Counting>,
    at: LaunchAt,
    run: Cover,
    session: Cover,
}

impl Followed {
    fn new() -> Followed {
        let at = LaunchAt {
            run: uuid::Uuid::new_v4().to_string(),
            session: uuid::Uuid::new_v4().to_string(),
            ..LaunchAt::default()
        };
        Followed {
            runtime: tokio::runtime::Runtime::new().unwrap(),
            edge: Counting::new(),
            run: super::cover(runs::RUN_DOMAIN, &at.run).unwrap(),
            session: super::cover(sessions::SESSION_DOMAIN, &at.session).unwrap(),
            at,
        }
    }

    fn reports(&self) -> StoreReports<Counting> {
        StoreReports {
            edge: Arc::clone(&self.edge),
            runtime: self.runtime.handle().clone(),
            followed: Mutex::default(),
        }
    }
}

/// A terminal's repeated finish checks decode only what the streams gained since the last pass,
/// never the streams from their start, and keep what was already seen.
#[test]
fn a_pass_reads_only_what_the_streams_gained_since_the_last() {
    let w = Followed::new();
    let reports = w.reports();
    for _ in 0..500 {
        w.edge.push(&w.run, an_event());
    }
    w.edge.push(&w.run, started());
    for _ in 0..500 {
        w.edge.push(&w.session, an_event());
    }
    assert_eq!(reports.seen(&w.at).started, Some(7));

    w.edge.reset();
    for _ in 0..3 {
        w.edge.push(&w.run, an_event());
    }
    let seen = reports.seen(&w.at);
    assert_eq!(w.edge.handed.load(Ordering::SeqCst), 3);
    assert_eq!(seen.started, Some(7), "what was seen is kept");

    w.edge.reset();
    assert_eq!(reports.seen(&w.at).started, Some(7));
    assert_eq!(w.edge.handed.load(Ordering::SeqCst), 0);

    w.edge.push(
        &w.session,
        any_of(&sessions::SessionClosed {
            cause: "user".to_string(),
            requester: None,
            ..Default::default()
        }),
    );
    assert!(reports.seen(&w.at).closed);
}

/// A pass over streams whose heads did not move costs head lookups and never a read.
#[test]
fn an_idle_pass_reads_no_stream() {
    let w = Followed::new();
    let reports = w.reports();
    w.edge.push(&w.run, started());
    w.edge.push(&w.session, an_event());
    reports.seen(&w.at);

    w.edge.reset();
    for _ in 0..20 {
        reports.seen(&w.at);
    }
    assert_eq!(w.edge.reads.load(Ordering::SeqCst), 0);
    assert!(
        w.edge.heads.load(Ordering::SeqCst) > 0,
        "the heads are asked"
    );
}

/// Other sessions' commits to other streams cost this terminal head lookups only, never a read of
/// its own streams.
#[test]
fn commits_to_another_stream_cause_no_read_of_this_terminals_streams() {
    let w = Followed::new();
    let reports = w.reports();
    w.edge.push(&w.run, started());
    reports.seen(&w.at);

    let other = super::cover(sessions::SESSION_DOMAIN, &uuid::Uuid::new_v4().to_string()).unwrap();
    w.edge.reset();
    for _ in 0..50 {
        w.edge.push(&other, an_event());
        reports.seen(&w.at);
    }
    assert_eq!(w.edge.reads.load(Ordering::SeqCst), 0);
}

/// A stream whose head moved is read once, from where the last pass stopped.
#[test]
fn a_moved_head_is_read_from_where_the_last_pass_stopped() {
    let w = Followed::new();
    let reports = w.reports();
    w.edge.push(&w.run, an_event());
    reports.seen(&w.at);
    w.edge.reset();
    w.edge.push(&w.run, started());
    assert_eq!(reports.seen(&w.at).started, Some(7));
    assert_eq!(w.edge.reads.load(Ordering::SeqCst), 1);
    assert_eq!(w.edge.handed.load(Ordering::SeqCst), 1);
}

/// A stream that cannot be read is reported as a failure rather than taken for no gain, and the
/// next pass reads the missed pages.
#[test]
fn a_stream_that_cannot_be_read_is_reported_not_taken_for_an_empty_gain() {
    let w = Followed::new();
    let reports = w.reports();
    w.edge.push(&w.run, started());
    w.edge.failing.store(true, Ordering::SeqCst);
    let seen = reports.seen(&w.at);
    assert!(seen.failed.is_some(), "the read failure is reported");
    assert_eq!(seen.started, None);

    w.edge.failing.store(false, Ordering::SeqCst);
    let seen = reports.seen(&w.at);
    assert_eq!(seen.started, Some(7), "the pages it missed are read after");
}

/// A stream is the one its id names: an id that is no UUID, or the nil UUID, is refused instead of
/// followed or written as the nil stream.
#[test]
fn a_stream_id_that_is_no_uuid_has_no_cover() {
    for id in ["not a uuid", "", "00000000-0000-0000-0000-000000000000"] {
        assert!(super::cover(runs::RUN_DOMAIN, id).is_err(), "{id:?}");
    }
    assert!(super::cover(
        sessions::SESSION_DOMAIN,
        "0195f0a4-7b1e-7000-8000-000000000001"
    )
    .is_ok());
}

/// A store that only signals its commits.
struct Signalling(angzarr_embedded::angzarr_ports::CommitSignal);

impl angzarr_embedded::angzarr_ports::CommitNotify for Signalling {
    fn next_commit(&self) -> angzarr_embedded::angzarr_ports::CommitWait {
        self.0.wait()
    }
}

fn waited_on(
    signal: &angzarr_embedded::angzarr_ports::CommitSignal,
) -> (Waited<Signalling>, tokio::runtime::Runtime) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let waited = Waited::new(
        runtime.handle().clone(),
        Arc::new(Signalling(signal.clone())),
    );
    (waited, runtime)
}

/// A commit landing between arming the wait and waiting is not missed: the wait returns at once
/// instead of running its pause.
#[test]
fn a_commit_after_the_arming_ends_the_wait_before_its_pause() {
    let signal = angzarr_embedded::angzarr_ports::CommitSignal::new();
    let (waited, _runtime) = waited_on(&signal);
    waited.arm();
    // Landed between the arming and the wait: not missed.
    signal.notify();
    let began = std::time::Instant::now();
    waited.wait(Some(std::time::Duration::from_secs(30)));
    assert!(began.elapsed() < std::time::Duration::from_secs(5));
}

/// A waiting frontend is woken by the store's commit, not by a timer, so a commit during the wait
/// ends it before its pause.
#[test]
fn a_commit_during_the_wait_ends_it_before_its_pause() {
    let signal = angzarr_embedded::angzarr_ports::CommitSignal::new();
    let (waited, _runtime) = waited_on(&signal);
    waited.arm();
    let notifier = signal.clone();
    let late = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        notifier.notify();
    });
    let began = std::time::Instant::now();
    waited.wait(Some(std::time::Duration::from_secs(30)));
    late.join().unwrap();
    assert!(began.elapsed() < std::time::Duration::from_secs(5));
}

/// With no commit the wait lasts its pause, which is the bound.
#[test]
fn without_a_commit_the_wait_lasts_its_pause() {
    let signal = angzarr_embedded::angzarr_ports::CommitSignal::new();
    let (waited, _runtime) = waited_on(&signal);
    waited.arm();
    let began = std::time::Instant::now();
    waited.wait(Some(std::time::Duration::from_millis(200)));
    assert!(began.elapsed() >= std::time::Duration::from_millis(200));
}

/// With no deadline a commit alone ends the wait: it lasts until the commit lands.
#[test]
fn without_a_deadline_only_a_commit_ends_the_wait() {
    let signal = angzarr_embedded::angzarr_ports::CommitSignal::new();
    let (waited, _runtime) = waited_on(&signal);
    waited.arm();
    let notifier = signal.clone();
    let late = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        notifier.notify();
    });
    let began = std::time::Instant::now();
    waited.wait(None);
    late.join().unwrap();
    assert!(began.elapsed() >= std::time::Duration::from_millis(300));
}
