//! A watch follows its stream from a position (pattern 2, P4): it reports a
//! run's events in order, resumes from a position, and parks no blocking
//! thread per watcher.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::angzarr_ports::Cause;
use angzarr_embedded::StoreError;
use daemon_proto::v1;
use run_control::client::answered;

use super::{stop_requested, unreadable_reason, BoxFuture, Logged, Read, Retry, RunLog, RunTail};

const RUN: &str = "run-1";

/// A run's stream as a vector, and the commit signal a store's would be.
#[derive(Default)]
struct Stream {
    events: Mutex<Vec<Logged>>,
    grew: tokio::sync::Notify,
    reads: AtomicUsize,
    failing: AtomicBool,
    /// How many of the next reads fail.
    failing_reads: AtomicUsize,
}

impl Stream {
    fn append(&self, event: v1::run_event::Event) {
        let mut events = self.events.lock().unwrap();
        let sequence = events.last().map_or(0, |last| last.sequence + 1);
        events.push(Logged {
            sequence,
            event: v1::RunEvent {
                event: Some(event),
                ..Default::default()
            },
        });
        drop(events);
        self.grew.notify_waiters();
    }

    /// One page of the stream telling several events: they share its sequence.
    fn page(&self, events: Vec<v1::run_event::Event>) {
        let mut held = self.events.lock().unwrap();
        let sequence = held.last().map_or(0, |last| last.sequence + 1);
        for event in events {
            held.push(Logged {
                sequence,
                event: v1::RunEvent {
                    event: Some(event),
                    position: sequence,
                },
            });
        }
        drop(held);
        self.grew.notify_waiters();
    }

    fn reply(&self, text: &str) {
        self.append(v1::run_event::Event::Reply(text.to_string()));
    }

    fn end(&self) {
        self.append(v1::run_event::Event::End(answered()));
    }
}

impl RunLog for Stream {
    fn read<'a>(&'a self, _run: &'a str, from: u64) -> BoxFuture<'a, Result<Read, StoreError>> {
        Box::pin(async move {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.failing.load(Ordering::SeqCst)
                || self
                    .failing_reads
                    .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                    .is_ok()
            {
                return Err(broken());
            }
            let events = self.events.lock().unwrap();
            Ok(Read {
                head: events.last().map_or(0, |last| last.sequence + 1),
                over: events.iter().any(|e| e.sequence < from && is_end(e)),
                events: events
                    .iter()
                    .filter(|e| e.sequence >= from)
                    .cloned()
                    .collect(),
            })
        })
    }

    fn grown<'a>(&'a self, _run: &'a str, seen: u64) -> BoxFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            loop {
                let notified = self.grew.notified();
                if self.failing.load(Ordering::SeqCst) {
                    return Err(broken());
                }
                if self
                    .events
                    .lock()
                    .unwrap()
                    .last()
                    .is_some_and(|last| last.sequence + 1 > seen)
                {
                    return Ok(());
                }
                notified.await;
            }
        })
    }
}

fn broken() -> StoreError {
    StoreError::Unavailable(Cause::new("test.read-failed", []))
}

fn notice() -> v1::run_event::Event {
    v1::run_event::Event::Notice(v1::Notice {
        code: "n".to_string(),
        ..Default::default()
    })
}

fn is_end(logged: &Logged) -> bool {
    matches!(logged.event.event, Some(v1::run_event::Event::End(_)))
}

/// A watch reports every event of its stream in sequence order and ends after
/// the end event.
#[tokio::test]
async fn test_a_watch_reports_its_streams_events_in_order_and_ends_at_the_end() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    stream.reply("two");
    stream.end();
    let mut tail = RunTail::new(stream, RUN, 0);
    let mut sequences = Vec::new();
    while let Some(logged) = tail.next().await.unwrap() {
        sequences.push(logged.sequence);
    }
    assert_eq!(sequences, vec![0, 1, 2]);
}

/// A client that heard two events resumes at its position and hears the rest,
/// none twice and none lost.
#[tokio::test]
async fn test_a_watch_resumed_at_its_position_reports_what_follows_once() {
    // Row removed: one_shot.rs `table`/`ended` (a watch a restart cannot
    // resume): a client that heard two events resumes at `position()`, and
    // hears the rest, none twice and none lost.
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    stream.reply("two");
    let mut first = RunTail::new(stream.clone(), RUN, 0);
    assert_eq!(first.next().await.unwrap().map(|l| l.sequence), Some(0));
    assert_eq!(first.next().await.unwrap().map(|l| l.sequence), Some(1));
    assert_eq!(first.position(), 2, "the next sequence it owes");
    drop(first);

    stream.reply("three");
    stream.end();
    let mut resumed = RunTail::new(stream, RUN, 2);
    let mut heard = Vec::new();
    while let Some(logged) = resumed.next().await.unwrap() {
        heard.push(logged.sequence);
    }
    assert_eq!(heard, vec![2, 3]);
}

/// A run the daemon never hosted, or has forgotten, is still watched: the
/// stream is the record, so an ended run replays from it alone.
#[tokio::test]
async fn test_a_watch_of_an_ended_run_is_served_from_its_stream_alone() {
    // Row removed: one_shot.rs `table` (and `ENDED_KEPT`): the stream is the
    // record, so a run the daemon never hosted, or forgot, is still watched.
    let stream = Arc::new(Stream::default());
    stream.reply("MOCK-REPLY");
    stream.end();
    let mut tail = RunTail::new(stream, "a-run-no-table-holds", 0);
    let first = tail.next().await.unwrap().expect("the reply");
    assert_eq!(
        first.event.event,
        Some(v1::run_event::Event::Reply("MOCK-REPLY".to_string()))
    );
    assert!(is_end(&tail.next().await.unwrap().expect("the end")));
    assert!(tail.next().await.unwrap().is_none());
}

/// A watch with nothing to report waits as a task and hears an event appended
/// later.
#[tokio::test]
async fn test_a_watch_waits_for_an_event_without_a_thread_and_hears_it() {
    // Row removed: one_shot.rs `changed: Condvar` (a wake channel).
    let stream = Arc::new(Stream::default());
    let mut tail = RunTail::new(stream.clone(), RUN, 0);
    let waiting = tokio::spawn(async move { tail.next().await.unwrap() });
    tokio::time::sleep(Duration::from_millis(50)).await;
    stream.reply("late");
    let heard = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the watch hears an event appended while it waits")
        .unwrap();
    assert_eq!(heard.map(|l| l.sequence), Some(0));
}

/// Two hundred and fifty-six watches all hear one event on a runtime with a
/// single blocking thread, so a watch is a task and never parks a blocking
/// thread.
#[test]
fn test_many_concurrent_watches_hold_no_blocking_thread() {
    // Rows removed: the blocking-pool pump per watch (`spawn_blocking` in
    // daemon-api-grpc) and `Watch::next_event`'s `Condvar::wait`: a watch is
    // a task. The runtime has ONE blocking thread and two workers; 256
    // watches that each parked a blocking thread could not all hear.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let stream = Arc::new(Stream::default());
        let watches: Vec<_> = (0..256)
            .map(|_| {
                let mut tail = RunTail::new(stream.clone(), RUN, 0);
                tokio::spawn(async move { tail.next().await.unwrap() })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(100)).await;
        stream.reply("to all");
        for watch in watches {
            let heard = tokio::time::timeout(Duration::from_secs(10), watch)
                .await
                .expect("every watch hears it")
                .unwrap();
            assert_eq!(heard.map(|l| l.sequence), Some(0));
        }
    });
}

fn stop(stream: &Stream, reason: &str) {
    stream.append(v1::run_event::Event::Stop(v1::RunStop {
        reason: reason.to_string(),
        grace_ms: 5_000,
    }));
}

/// A run's host learns of a stop from the stop recorded on the run's own
/// stream, so the stop of a run another daemon hosted still reaches it.
#[tokio::test]
async fn test_a_stop_is_followed_from_the_run_stream_when_it_is_recorded() {
    // Row removed: one_shot.rs `table` as a table of stop handles (D4): the
    // hosting thread learns of a stop from `StopRequested` on its run's
    // stream, so the stop of a run another daemon hosted still reaches it.
    let stream = Arc::new(Stream::default());
    let following = {
        let stream = stream.clone();
        tokio::spawn(async move {
            stop_requested(&*stream, RUN, 0, &Retry::never())
                .await
                .unwrap()
        })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    stop(&stream, "SIGTERM");
    let reason = tokio::time::timeout(Duration::from_secs(5), following)
        .await
        .expect("a recorded stop is heard")
        .unwrap();
    assert_eq!(reason.as_deref(), Some("SIGTERM"));
}

/// A stop follower that starts after the stop was recorded finds it at once.
#[tokio::test]
async fn test_a_stop_already_recorded_is_found_by_a_follower_that_starts_late() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    stop(&stream, "SIGINT");
    let reason = stop_requested(&*stream, RUN, 0, &Retry::never())
        .await
        .unwrap();
    assert_eq!(reason.as_deref(), Some("SIGINT"));
}

/// A stop follower of a run that ended with no stop returns none rather than
/// waiting past the end.
#[tokio::test]
async fn test_a_stop_follower_of_a_run_that_ended_unstopped_ends_with_none() {
    // A run that ended with no stop leaves its follower nothing to wait for.
    // (Green today: the skeleton answers none; it holds the rule once the
    // follower is real, so a follower that waits past the end fails it.)
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    stream.end();
    let reason = tokio::time::timeout(
        Duration::from_secs(5),
        stop_requested(&*stream, RUN, 0, &Retry::never()),
    )
    .await
    .expect("a follower of an ended run does not wait")
    .unwrap();
    assert_eq!(reason, None);
}

/// Pages are discrete (owner 2026-11-27): a page's events are one unit, so a
/// watch's position moves past a page only once all of it was reported, and a
/// resume right after a page with several events repeats none and loses none.
#[tokio::test]
async fn test_a_resume_right_after_a_page_of_several_events_repeats_none_and_skips_none() {
    let stream = Arc::new(Stream::default());
    stream.reply("before");
    stream.page(vec![
        notice(),
        v1::run_event::Event::Reply("MOCK".to_string()),
        v1::run_event::Event::End(answered()),
    ]);
    let mut first = RunTail::new(stream.clone(), RUN, 0);
    assert_eq!(first.next().await.unwrap().map(|l| l.sequence), Some(0));
    assert_eq!(first.position(), 1);
    // Heard the page's first event only: the page is not complete.
    assert_eq!(first.next().await.unwrap().map(|l| l.sequence), Some(1));
    assert_eq!(first.position(), 1, "a page half heard is still owed");
    assert_eq!(first.next().await.unwrap().map(|l| l.sequence), Some(1));
    assert_eq!(first.position(), 1, "its last event is still to come");
    // The end is the last event of the page: the watch ends there, and the
    // page is complete.
    assert!(first.next().await.unwrap().is_some_and(|l| is_end(&l)));
    assert_eq!(first.position(), 2, "the page was all heard");
    assert!(first.next().await.unwrap().is_none());

    // Cut after the page's first event: the client keeps the last complete
    // page (the first reply's), and the resume brings the whole page again.
    let mut cut = RunTail::new(stream.clone(), RUN, 1);
    assert_eq!(cut.next().await.unwrap().map(|l| l.sequence), Some(1));
    drop(cut);
    let mut again = RunTail::new(stream.clone(), RUN, 1);
    let mut heard = Vec::new();
    while let Some(logged) = again.next().await.unwrap() {
        heard.push((logged.sequence, logged.event.position));
    }
    assert_eq!(heard, vec![(1, 1), (1, 1), (1, 1)]);

    // Resumed after the whole page: nothing is repeated.
    let mut after = RunTail::new(stream, RUN, 2);
    assert!(after.next().await.unwrap().is_none());
}

/// A follower reads when its stream grew, once, and while it idles reads
/// nothing: every read it makes is after a growth it was woken by.
#[tokio::test]
async fn test_a_watch_reads_once_per_growth_and_never_while_idle() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    let mut tail = RunTail::new(stream.clone(), RUN, 0);
    assert_eq!(tail.next().await.unwrap().map(|l| l.sequence), Some(0));
    let waiting = tokio::spawn(async move { tail.next().await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let before = stream.reads.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(stream.reads.load(Ordering::SeqCst), before, "idle");
    stream.reply("two");
    let heard = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("heard")
        .unwrap();
    assert_eq!(heard.unwrap().map(|l| l.sequence), Some(1));
    assert_eq!(stream.reads.load(Ordering::SeqCst), before + 1);
}

/// A stop follower reads its stream once per growth and not at all while idle,
/// so waiting costs no polling.
#[tokio::test]
async fn test_a_stop_follower_reads_once_per_growth_and_never_while_idle() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    let following = {
        let stream = stream.clone();
        tokio::spawn(async move { stop_requested(&*stream, RUN, 0, &Retry::never()).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    let before = stream.reads.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(stream.reads.load(Ordering::SeqCst), before, "idle");
    stream.reply("two");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        stream.reads.load(Ordering::SeqCst),
        before + 1,
        "one read for the growth"
    );
    stop(&stream, "SIGTERM");
    let reason = tokio::time::timeout(Duration::from_secs(5), following)
        .await
        .expect("heard")
        .unwrap()
        .unwrap();
    assert_eq!(reason.as_deref(), Some("SIGTERM"));
}

/// An unreadable stream is an error for both a watch and a stop follower, not
/// an empty stream.
#[tokio::test]
async fn test_a_stream_that_cannot_be_read_is_an_error_for_a_watch_and_a_stop_follower() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    stream.failing.store(true, Ordering::SeqCst);
    let mut tail = RunTail::new(stream.clone(), RUN, 0);
    assert!(tail.next().await.is_err());
    assert!(stop_requested(&*stream, RUN, 0, &Retry::never())
        .await
        .is_err());
}

/// A growth wait that fails ends the watch with an error instead of leaving it
/// waiting forever.
#[tokio::test]
async fn test_a_wait_that_fails_is_an_error_not_a_wait_forever() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    let mut tail = RunTail::new(stream.clone(), RUN, 0);
    assert!(tail.next().await.unwrap().is_some());
    let waiting = tokio::spawn(async move { tail.next().await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    stream.failing.store(true, Ordering::SeqCst);
    stream.grew.notify_waiters();
    let ended = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the failure ends the wait")
        .unwrap();
    assert!(ended.is_err());
}

const TRIES: u32 = 4;

/// A retry that pauses for no time and counts its pauses.
fn quick(pauses: &Arc<AtomicUsize>) -> Retry {
    let pauses = Arc::clone(pauses);
    Retry::bounded(
        TRIES,
        Duration::from_millis(10),
        Arc::new(move |_| {
            pauses.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }),
    )
}

/// A store that fails fewer times in a row than the follower tries is no
/// reason to stop the run: the follower goes on following.
#[tokio::test]
async fn test_a_store_that_fails_fewer_times_than_the_tries_keeps_the_run_going() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    stream
        .failing_reads
        .store(TRIES as usize - 1, Ordering::SeqCst);
    let pauses = Arc::new(AtomicUsize::new(0));
    let following = {
        let (stream, pauses) = (stream.clone(), pauses.clone());
        tokio::spawn(async move { stop_requested(&*stream, RUN, 0, &quick(&pauses)).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!following.is_finished(), "the follower still follows");
    assert_eq!(pauses.load(Ordering::SeqCst), TRIES as usize - 1);
    stop(&stream, "SIGTERM");
    let reason = tokio::time::timeout(Duration::from_secs(5), following)
        .await
        .expect("heard")
        .unwrap()
        .unwrap();
    assert_eq!(reason.as_deref(), Some("SIGTERM"));
}

/// Failures that are not in a row do not add up: a follower that lives long
/// meets a transient error now and then.
#[tokio::test]
async fn test_failures_that_are_not_in_a_row_do_not_add_up() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    let pauses = Arc::new(AtomicUsize::new(0));
    let following = {
        let (stream, pauses) = (stream.clone(), pauses.clone());
        tokio::spawn(async move { stop_requested(&*stream, RUN, 0, &quick(&pauses)).await })
    };
    for round in 0..TRIES * 2 {
        tokio::time::sleep(Duration::from_millis(30)).await;
        stream
            .failing_reads
            .store(TRIES as usize - 1, Ordering::SeqCst);
        stream.reply(&format!("grew {round}"));
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!following.is_finished(), "round {round}");
    }
    following.abort();
}

/// A store that keeps failing is an error after the follower's tries, which
/// the host answers by stopping the run.
#[tokio::test]
async fn test_a_store_that_keeps_failing_is_an_error_after_its_tries() {
    let stream = Arc::new(Stream::default());
    stream.reply("one");
    stream.failing.store(true, Ordering::SeqCst);
    let pauses = Arc::new(AtomicUsize::new(0));
    let followed = stop_requested(&*stream, RUN, 0, &quick(&pauses)).await;
    let error = followed.expect_err("every try failed");
    assert_eq!(stream.reads.load(Ordering::SeqCst), TRIES as usize);
    assert_eq!(pauses.load(Ordering::SeqCst), TRIES as usize - 1);
    assert!(unreadable_reason(&error).contains(&error.to_string()));
    assert!(unreadable_reason(&error).starts_with("store-unreadable"));
}
