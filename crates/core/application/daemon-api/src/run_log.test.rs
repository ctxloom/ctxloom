//! A run's stream as the events its watchers are told: derived from the
//! run's pages, the same for any daemon that reads them.

use angzarr_embedded::v1::{event_page, EventPage};
use angzarr_embedded::Payload as _;
use daemon_proto::v1;

use super::derive;

fn page(sequence: u64, event: impl Into<runs::RunEvent>) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(event.into().to_any())),
        ..Default::default()
    }
}

/// A run's end as its host records it: its notices by code, its exit status
/// and diagnostic (none: it answered).
fn reported(notices: &[&str], end: Option<v1::RunEnd>) -> runs::RunEnded {
    let end = end.unwrap_or_default();
    runs::RunEnded {
        cause: runs::EndCause::RunnerExit,
        exit_code: Some(0),
        detail: String::new(),
        code: end.code.clone(),
        args: end
            .args
            .iter()
            .map(|arg| runs::DiagnosticArg {
                name: arg.name.clone(),
                text: arg.value.clone(),
            })
            .collect(),
        refusals: Vec::new(),
        notices: notices
            .iter()
            .map(|code| runs::RunDiagnostic {
                code: (*code).to_string(),
                args: Vec::new(),
            })
            .collect(),
        exit_status: end.exit,
        session: String::new(),
        stop_cause: String::new(),
        native_bound: false,
        incarnation: 1,
        unfinished: Vec::new(),
        viewed_trees: Vec::new(),
        exit_signal: None,
        unfinished_messages: Vec::new(),
    }
}

fn concluded(outcome: runs::TurnConcludedOutcome) -> runs::TurnConcluded {
    runs::TurnConcluded {
        turn: 1,
        message_ids: Vec::new(),
        session: String::new(),
        owner: None,
        harp: String::new(),
        incarnation: 0,
        outcome,
    }
}

fn completed(answer: &str) -> runs::TurnConcluded {
    concluded(runs::TurnConcludedOutcome::Completed(
        runs::TurnConcludedCompleted {
            answer: answer.to_string(),
            ..Default::default()
        },
    ))
}

fn kinds(told: &[daemon_application::Logged]) -> Vec<&'static str> {
    told.iter()
        .map(|logged| match logged.event.event {
            Some(v1::run_event::Event::Notice(_)) => "notice",
            Some(v1::run_event::Event::Reply(_)) => "reply",
            Some(v1::run_event::Event::End(_)) => "end",
            Some(v1::run_event::Event::Stop(_)) => "stop",
            Some(v1::run_event::Event::Told(_)) => "told",
            None => "none",
        })
        .collect()
}

/// What the hosting thread reported, with the reply the run's turn answered,
/// is what a watcher is told: each event at its page's sequence (pages are
/// discrete), so a page's events are one unit.
#[test]
fn test_an_answered_run_is_told_its_notices_its_reply_and_its_end() {
    let pages = [
        page(0, completed("HELLO")),
        page(1, reported(&["noticed"], None)),
    ];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["notice", "reply", "end"]);
    assert!(told.iter().all(|logged| logged.sequence == 1));
    assert_eq!(
        told[1].event.event,
        Some(v1::run_event::Event::Reply("HELLO".to_string()))
    );
    assert!(told
        .iter()
        .all(|logged| logged.event.position == logged.sequence));
}

/// What a run's watchers (and the distiller, which reads the same stream) are
/// told never carries the engine's words from a turn that was cut: the
/// recorded interruption is no reply.
#[test]
fn test_a_cut_turns_output_is_never_a_reply_a_watcher_or_the_distiller_is_told() {
    let cut = concluded(runs::TurnConcludedOutcome::Interrupted(
        runs::TurnConcludedInterrupted {
            requester: None,
            cause: "interrupted".to_string(),
            output: "STOP what you are doing".to_string(),
        },
    ));
    let pages = [page(0, cut), page(1, reported(&[], None))];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["end"]);
    assert!(
        !format!("{told:?}").contains("STOP what you are doing"),
        "{told:?}"
    );
}

/// A run that failed is told as its end alone: a recorded turn answer is never made a reply.
#[test]
fn test_a_run_that_failed_is_told_its_end_and_no_reply() {
    let failed = v1::RunEnd {
        exit: 32,
        code: "run-application-turn-failed".to_string(),
        ..Default::default()
    };
    let pages = [
        page(0, completed("ignored")),
        page(1, reported(&[], Some(failed.clone()))),
    ];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["end"]);
    assert_eq!(told[0].event.event, Some(v1::run_event::Event::End(failed)));
}

/// A recorded stop request is told as a stop event at the sequence of the page that recorded it.
#[test]
fn test_a_stop_asked_is_told_where_the_stream_recorded_it() {
    let pages = [page(
        3,
        runs::StopRequested {
            reason: "SIGTERM".to_string(),
            requester: None,
            cause: String::new(),
        },
    )];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["stop"]);
    assert_eq!(told[0].sequence, 3);
}

/// An undiagnosed end by `signal`, its host having reported `code`.
fn ended_by(code: i32, signal: Option<i32>) -> runs::RunEnded {
    runs::RunEnded {
        exit_code: Some(code),
        exit_signal: signal,
        ..reported(&[], None)
    }
}

/// The end `told` last tells.
fn end_told(told: &[daemon_application::Logged]) -> v1::RunEnd {
    match told.last().map(|logged| logged.event.event.clone()) {
        Some(Some(v1::run_event::Event::End(end))) => end,
        other => panic!("an end: {other:?}"),
    }
}

/// A run whose engine a signal killed is told to its watchers as a failure naming the signal,
/// whatever code its host reported with it (a runner says -1, a frontend 0).
#[test]
fn test_a_run_a_signal_killed_is_told_as_a_failure_naming_it() {
    for code in [-1, 0] {
        let end = end_told(&derive(&[page(1, ended_by(code, Some(9)))]));
        assert_eq!(end.exit, 137, "code {code}");
        assert_eq!(end.code, "run-control-engine-killed", "code {code}");
        assert_eq!(
            end.args,
            [v1::NeedArg {
                name: "signal".to_string(),
                value: "9 (SIGKILL)".to_string(),
            }]
        );
    }
}

/// An end by a signal is no failure where a stop had been asked: the signal is how it was stopped.
#[test]
fn test_a_run_stopped_by_a_signal_as_asked_is_told_as_it_was() {
    let stop = runs::StopRequested {
        reason: "SIGTERM".to_string(),
        requester: None,
        cause: "stopped".to_string(),
    };
    let told = derive(&[page(1, stop), page(2, ended_by(-1, Some(15)))]);
    assert_eq!(end_told(&told), v1::RunEnd::default());
}

/// B6: an end nobody diagnosed that has a recorded cause tells it (as its `cause` arg, the wire
/// having no field of its own for it), so the failure is named, not left unexplained; an end
/// the host diagnosed, or that answered, carries none.
#[test]
fn test_an_undiagnosed_failure_tells_the_cause_recorded_for_it() {
    let lost = runs::RunEnded {
        cause: runs::EndCause::RunnerLoss,
        exit_code: None,
        ..reported(&[], None)
    };
    let end = end_told(&derive(&[page(1, lost)]));
    assert_eq!((end.exit, end.code.as_str()), (32, ""));
    assert_eq!(
        end.args,
        [v1::NeedArg {
            name: "cause".to_string(),
            value: "runner-loss".to_string(),
        }]
    );
    assert!(end_told(&derive(&[page(1, reported(&[], None))]))
        .args
        .is_empty());
}

/// An end its host diagnosed is told as the host said it, signal or none.
#[test]
fn test_a_diagnosed_end_by_a_signal_keeps_its_diagnosis() {
    let said = v1::RunEnd {
        exit: 32,
        code: "run-application-turn-failed".to_string(),
        ..Default::default()
    };
    let ended = runs::RunEnded {
        exit_signal: Some(9),
        ..reported(&[], Some(said.clone()))
    };
    assert_eq!(end_told(&derive(&[page(1, ended)])), said);
}

/// An end stored before the signal was recorded reads with the signal unknown, and is told as it
/// was then: the bytes are the old event's (cause RUNNER_EXIT, exit code -1, incarnation 1).
#[test]
fn test_a_stored_end_without_the_signal_reads_and_shows_as_it_did() {
    let mut old = vec![0x08, 0x02, 0x10];
    old.extend([0xff; 9]);
    old.extend([0x01, 0x60, 0x01]);
    let mut stored = runs::RunEvent::from(ended_by(-1, None)).to_any();
    stored.value = old.into();
    let Ok(runs::RunEvent::RunEnded(read)) = runs::RunEvent::from_any(&stored) else {
        panic!("the old event reads");
    };
    assert_eq!((read.exit_code, read.exit_signal), (Some(-1), None));
    let mut stored_page = page(1, read);
    stored_page.body = Some(event_page::Body::Event(stored));
    assert_eq!(end_told(&derive(&[stored_page])), v1::RunEnd::default());
}

/// A run stream with no report yet tells its watchers nothing, even if a turn answered.
#[test]
fn test_a_stream_that_reported_nothing_tells_nothing() {
    assert!(derive(&[page(0, completed("x"))]).is_empty());
}

/// A drain's request is told to a watcher as the words for its human, once, at its page: a
/// watch resumed after that page (a catch-up, a refold) is told it no more.
#[test]
fn test_a_drain_requested_is_told_to_a_watcher_once_as_its_text() {
    let drain = |seconds, text: &str| runs::DrainRequested {
        deadline: angzarr_embedded::Timestamp { seconds, nanos: 0 },
        text: text.to_string(),
    };
    let pages = [
        page(1, drain(500, "ctxloom stops in 60 s")),
        page(2, drain(560, "again")),
    ];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["told", "told"]);
    assert_eq!(
        told[0].event.event,
        Some(v1::run_event::Event::Told(
            "ctxloom stops in 60 s".to_string()
        ))
    );
    assert_eq!(told[0].sequence, 1);
    let mut fold = super::Fold::default();
    assert_eq!(fold.feed(&pages[..1]).len(), 1);
    let rest = fold.feed(&pages[1..]);
    assert_eq!(rest.len(), 1, "only the page after the last folded");
    assert_eq!(rest[0].sequence, 2);
    assert!(
        fold.feed(&[]).is_empty(),
        "a refold past the end tells nothing"
    );
}

/// A terminal session's end waits for what its daemon said after the exit
/// (`RunNoticed`): they are one page, the notices then the end, so a frontend
/// that reads up to the end has them, and one resumed after that page repeats
/// none.
#[test]
fn test_a_terminal_sessions_end_is_told_with_what_was_said_after_its_exit() {
    let enqueued = runs::RunEnqueued {
        face: None,
        session: "s".to_string(),
        incarnation: 1,
        mode: runs::RunMode::Interactive,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    };
    let noticed = runs::RunNoticed {
        notices: vec![runs::RunDiagnostic {
            code: "library-application-notice-checkout-left".to_string(),
            args: Vec::new(),
        }],
    };
    let exit = || page(2, reported(&[], None));
    let before = derive(&[page(1, enqueued.clone()), exit()]);
    assert!(
        before.is_empty(),
        "no end until the daemon has spoken: {before:?}"
    );
    let told = derive(&[page(1, enqueued), exit(), page(3, noticed)]);
    assert_eq!(kinds(&told), ["notice", "end"]);
    assert!(told.iter().all(|logged| logged.sequence == 3));
}

// ---- what a follower of the stream costs while it idles ----

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::angzarr_ports::{Cause, CommitNotify, CommitSignal, CommitWait};
use angzarr_embedded::v1::{CommandBook, Cover};
use angzarr_embedded::{Answered, Failure, Rejected, StoreError};
use run_ports::{Arrival, Edge, Unserved};

use crate::ApiError;

/// Streams held in memory, counting the reads and the head lookups answered,
/// and failing them on demand.
struct Counting {
    streams: Mutex<Vec<(Cover, Vec<EventPage>)>>,
    reads: AtomicUsize,
    /// The pages the reads gave back, whatever the number of reads.
    pages_read: AtomicUsize,
    heads: AtomicUsize,
    failing: AtomicBool,
}

impl Counting {
    fn new() -> Arc<Counting> {
        Arc::new(Counting {
            streams: Mutex::new(Vec::new()),
            reads: AtomicUsize::new(0),
            pages_read: AtomicUsize::new(0),
            heads: AtomicUsize::new(0),
            failing: AtomicBool::new(false),
        })
    }

    fn push(&self, cover: &Cover, event: impl Into<runs::RunEvent>) {
        let mut streams = self.streams.lock().unwrap();
        let at = match streams.iter().position(|(c, _)| c == cover) {
            Some(at) => at,
            None => {
                streams.push((cover.clone(), Vec::new()));
                streams.len() - 1
            }
        };
        let pages = &mut streams[at].1;
        let sequence = pages.len() as u64;
        pages.push(page(sequence, event));
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn pages_read(&self) -> usize {
        self.pages_read.load(Ordering::SeqCst)
    }

    fn broken(&self) -> StoreError {
        StoreError::transient(Cause::new("test.read-failed", []))
    }
}

impl Edge for Counting {
    async fn serve(&self, _: CommandBook, _: Arrival) -> Result<Answered, Unserved> {
        std::future::pending().await
    }

    async fn handle(&self, _: CommandBook) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn record(
        &self,
        _: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if self.failing.load(Ordering::SeqCst) {
            return Err(self.broken());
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
                    .filter(|p| p.sequence.as_ref().map_or(0, |at| at.sequence) >= from)
                    .cloned()
            })
            .collect();
        self.pages_read.fetch_add(pages.len(), Ordering::SeqCst);
        Ok(pages)
    }

    async fn head(&self, cover: &Cover) -> Result<u64, StoreError> {
        self.heads.fetch_add(1, Ordering::SeqCst);
        if self.failing.load(Ordering::SeqCst) {
            return Err(self.broken());
        }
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

struct Signalling(CommitSignal);

impl CommitNotify for Signalling {
    fn next_commit(&self) -> CommitWait {
        self.0.wait()
    }
}

struct Followed {
    edge: Arc<Counting>,
    signal: CommitSignal,
    run: String,
    cover: Cover,
}

impl Followed {
    /// A run whose stream holds a recorded answer and a stop (pages 0 and 1),
    /// so a follower from 2 has been told everything the stream holds.
    fn new() -> Followed {
        let run = fresh_uuid().to_string();
        let edge = Counting::new();
        let cover = super::cover_of(&run).unwrap();
        edge.push(&cover, completed("HELLO"));
        edge.push(
            &cover,
            runs::StopRequested {
                reason: "SIGTERM".to_string(),
                ..Default::default()
            },
        );
        Followed {
            edge,
            signal: CommitSignal::new(),
            run,
            cover,
        }
    }

    fn commits(&self) -> Arc<dyn CommitNotify> {
        Arc::new(Signalling(self.signal.clone()))
    }

    fn log(&self) -> super::StreamRunLog<Counting> {
        super::StreamRunLog::new(Arc::clone(&self.edge), self.commits())
    }

    /// A commit to some other run's stream, signalled as the store does.
    fn elsewhere(&self) {
        let other = super::cover_of(&fresh_uuid().to_string()).unwrap();
        self.edge.push(&other, completed("ELSEWHERE"));
        self.signal.notify();
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

/// A watch waiting on its run reads no stream at all while other streams commit, so an idle watch costs nothing.
#[tokio::test]
async fn test_an_idle_watch_reads_no_stream_whatever_commits_elsewhere() {
    let w = Followed::new();
    let mut watch = crate::RunStream::of(Arc::clone(&w.edge), w.commits(), &w.run, 2);
    let following = tokio::spawn(async move { watch.next_event().await });
    settle().await;
    let before = w.edge.reads();
    for _ in 0..40 {
        w.elsewhere();
        tokio::task::yield_now().await;
    }
    settle().await;
    assert_eq!(w.edge.reads(), before, "an idle watch reads nothing");
    assert!(!following.is_finished());
    following.abort();
}

/// A watch reads exactly once when its own run's stream grows, and tells the new event at its position.
#[tokio::test]
async fn test_a_watch_reads_once_when_its_own_stream_grows_and_tells_the_event() {
    let w = Followed::new();
    let mut watch = crate::RunStream::of(Arc::clone(&w.edge), w.commits(), &w.run, 2);
    let following = tokio::spawn(async move { watch.next_event().await });
    settle().await;
    let before = w.edge.reads();
    w.edge.push(
        &w.cover,
        runs::StopRequested {
            reason: "SIGINT".to_string(),
            ..Default::default()
        },
    );
    w.signal.notify();
    let told = tokio::time::timeout(Duration::from_secs(5), following)
        .await
        .expect("the growth is heard")
        .unwrap()
        .unwrap()
        .expect("an event");
    assert_eq!(told.position, 2);
    assert_eq!(w.edge.reads(), before + 1);
}

/// A watch of a run reads only the pages that arrived since its last read: M new pages cost M page reads, not the N already told plus M.
#[tokio::test]
async fn test_a_watch_reads_only_the_new_tail_when_its_stream_grows() {
    let w = Followed::new();
    for n in 0..20 {
        w.edge.push(&w.cover, completed(&format!("ANSWER {n}")));
    }
    let mut watch = crate::RunStream::of(Arc::clone(&w.edge), w.commits(), &w.run, 22);
    let (sent, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let following = tokio::spawn(async move {
        while let Ok(Some(event)) = watch.next_event().await {
            let _ = sent.send(event);
        }
    });
    settle().await;
    let before = w.edge.pages_read();
    for reason in ["A", "B", "C"] {
        w.edge.push(
            &w.cover,
            runs::StopRequested {
                reason: reason.to_string(),
                ..Default::default()
            },
        );
    }
    w.signal.notify();
    for position in 22..25 {
        let told = tokio::time::timeout(Duration::from_secs(5), heard.recv())
            .await
            .expect("the growth is heard")
            .expect("an event");
        assert_eq!(told.position, position);
    }
    assert_eq!(
        w.edge.pages_read() - before,
        3,
        "only the new pages are read"
    );
    following.abort();
}

/// Driven by pages arriving one at a time or all at once, a watch tells exactly the events a whole-stream derive tells, in each case where a reply pairs with an earlier answer or a terminal's end waits on what follows it.
#[tokio::test]
async fn test_a_watch_tells_what_the_whole_stream_derive_tells_however_pages_arrive() {
    let enqueued = |mode| runs::RunEnqueued {
        face: None,
        session: "s".to_string(),
        incarnation: 1,
        mode,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    };
    let noticed = runs::RunNoticed {
        notices: vec![runs::RunDiagnostic {
            code: "after-exit".to_string(),
            args: Vec::new(),
        }],
    };
    let answered: Vec<EventPage> = vec![
        page(0, enqueued(runs::RunMode::OneShot)),
        page(1, completed("HELLO")),
        page(2, reported(&["noticed"], None)),
    ];
    let terminal: Vec<EventPage> = vec![
        page(0, enqueued(runs::RunMode::Interactive)),
        page(1, reported(&["exited"], None)),
        page(2, noticed),
    ];
    let stopped: Vec<EventPage> = vec![
        page(0, enqueued(runs::RunMode::OneShot)),
        page(
            1,
            runs::StopRequested {
                reason: "SIGTERM".to_string(),
                ..Default::default()
            },
        ),
        page(2, completed("CUT")),
        page(
            3,
            reported(
                &[],
                Some(v1::RunEnd {
                    exit: 3,
                    ..Default::default()
                }),
            ),
        ),
    ];
    for pages in [answered, terminal, stopped] {
        let wanted: Vec<v1::RunEvent> = super::derive(&pages)
            .into_iter()
            .map(|logged| logged.event)
            .collect();
        assert!(!wanted.is_empty());
        for batch in [1, pages.len()] {
            let edge = Counting::new();
            let run = fresh_uuid().to_string();
            let cover = super::cover_of(&run).unwrap();
            let signal = CommitSignal::new();
            let commits: Arc<dyn CommitNotify> = Arc::new(Signalling(signal.clone()));
            let mut watch = crate::RunStream::of(Arc::clone(&edge), commits, &run, 0);
            let (sent, mut heard) = tokio::sync::mpsc::unbounded_channel();
            tokio::spawn(async move {
                while let Ok(Some(event)) = watch.next_event().await {
                    let _ = sent.send(event);
                }
            });
            for chunk in pages.chunks(batch) {
                for page in chunk {
                    let event = runs::RunEvent::from_any(match page.body.as_ref() {
                        Some(event_page::Body::Event(any)) => any,
                        _ => unreachable!(),
                    })
                    .unwrap();
                    edge.push(&cover, event);
                }
                signal.notify();
                settle().await;
            }
            let mut told = Vec::new();
            while let Ok(event) = heard.try_recv() {
                told.push(event);
            }
            assert_eq!(told, wanted, "batches of {batch}");
        }
    }
}

/// The stop follower, like the watch, reads nothing while idle, and once when its run's stream grows, answering the stop's reason.
#[tokio::test]
async fn test_a_stop_follower_reads_no_stream_while_idle_and_once_per_growth() {
    let w = Followed::new();
    let log = Arc::new(w.log());
    let following = {
        let log = Arc::clone(&log);
        let run = w.run.clone();
        tokio::spawn(async move {
            daemon_application::stop_requested(&*log, &run, 2, &daemon_application::Retry::never())
                .await
        })
    };
    settle().await;
    let before = w.edge.reads();
    for _ in 0..40 {
        w.elsewhere();
        tokio::task::yield_now().await;
    }
    settle().await;
    assert_eq!(
        w.edge.reads(),
        before,
        "an idle stop follower reads nothing"
    );
    w.edge.push(
        &w.cover,
        runs::StopRequested {
            reason: "SIGHUP".to_string(),
            ..Default::default()
        },
    );
    w.signal.notify();
    let reason = tokio::time::timeout(Duration::from_secs(5), following)
        .await
        .expect("the stop is heard")
        .unwrap()
        .unwrap();
    assert_eq!(reason.as_deref(), Some("SIGHUP"));
    assert_eq!(w.edge.reads(), before + 1);
}

/// A store that fails a read ends a watch or a stop follower with an error instead of reporting an empty run.
#[tokio::test]
async fn test_a_store_that_cannot_be_read_is_an_error_not_an_empty_run() {
    let w = Followed::new();
    w.edge.failing.store(true, Ordering::SeqCst);
    let mut watch = crate::RunStream::of(Arc::clone(&w.edge), w.commits(), &w.run, 0);
    let told = tokio::time::timeout(Duration::from_secs(5), watch.next_event())
        .await
        .expect("a failing read ends the wait");
    assert!(matches!(told, Err(ApiError::Failed { .. })), "{told:?}");

    let log = w.log();
    let followed =
        daemon_application::stop_requested(&log, &w.run, 0, &daemon_application::Retry::never())
            .await;
    assert!(followed.is_err(), "{followed:?}");
}

/// A watch whose head lookup fails ends with an error instead of waiting forever.
#[tokio::test]
async fn test_a_head_that_cannot_be_had_is_an_error_not_a_wait_forever() {
    let w = Followed::new();
    let mut watch = crate::RunStream::of(Arc::clone(&w.edge), w.commits(), &w.run, 2);
    let following = tokio::spawn(async move { watch.next_event().await });
    settle().await;
    w.edge.failing.store(true, Ordering::SeqCst);
    w.signal.notify();
    let told = tokio::time::timeout(Duration::from_secs(5), following)
        .await
        .expect("a failing lookup ends the wait")
        .unwrap();
    assert!(matches!(told, Err(ApiError::Failed { .. })), "{told:?}");
}

/// Only a commit ends the wait for a stream's growth: a whole idle hour on
/// the paused clock neither ends it nor looks at the head again, and the
/// next commit, which grew the stream, ends it at once.
#[tokio::test(start_paused = true)]
async fn test_the_wait_for_growth_is_ended_by_a_commit_and_never_by_a_timer() {
    let w = Followed::new();
    let log = Arc::new(w.log());
    let waiting = {
        let log = Arc::clone(&log);
        let run = w.run.clone();
        tokio::spawn(async move { daemon_application::RunLog::grown(&*log, &run, 2).await })
    };
    tokio::task::yield_now().await;
    let looked = w.edge.heads.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert!(!waiting.is_finished(), "an idle hour ends no wait");
    assert_eq!(
        w.edge.heads.load(Ordering::SeqCst),
        looked,
        "no timer looks at the head again"
    );
    w.edge.push(&w.cover, completed("MORE"));
    w.signal.notify();
    waiting.await.unwrap().unwrap();
}

fn fresh_uuid() -> uuid::Uuid {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    uuid::Uuid::from_u128(NEXT.fetch_add(1, Ordering::SeqCst) as u128)
}
