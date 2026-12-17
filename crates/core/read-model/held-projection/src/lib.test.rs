//! One fold fed by two drivers: each page reaches the model once (S32).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::angzarr_ports::{tombstone, BoxFuture};
use angzarr_embedded::angzarr_proto::v1::event_meta::Causation;
use angzarr_embedded::angzarr_proto::v1::{EventMeta, FactCause};
use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, PayloadError, ProjectorHandler, StoreError, Timestamp};

use super::{Fill, Held, Model};

/// A model that keeps every page it was handed, by stream root's first
/// byte, and counts its resets.
#[derive(Default)]
struct Pages {
    folded: Vec<(u8, u64)>,
    gone: Vec<u8>,
}

impl Model for Pages {
    const NAME: &'static str = "pages";

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let root = book.cover.as_ref().unwrap().root.as_ref().unwrap().value[0];
        for page in &book.pages {
            if tombstone::is(page) {
                self.folded.retain(|(r, _)| *r != root);
                self.gone.push(root);
            } else {
                self.folded
                    .push((root, page.sequence.map_or(0, |at| at.sequence)));
            }
        }
        Ok(())
    }

    fn view(&self, cover: &Cover) -> Option<Any> {
        let root = cover.root.as_ref()?.value[0];
        let count = self.folded.iter().filter(|(r, _)| *r == root).count();
        Some(Any {
            type_url: "count".to_string(),
            value: vec![u8::try_from(count).unwrap()].into(),
        })
    }
}

fn cover(root: u8) -> Cover {
    Cover {
        aggregate: "d".to_string(),
        root: Some(Uuid::from_bytes([root; 16])),
        edition: None,
    }
}

fn page(sequence: u64, cause: &str) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(Any::default())),
        meta: Some(EventMeta {
            causation: (sequence == 0).then(|| {
                Causation::Fact(FactCause {
                    fact_id: Some(Uuid::from_bytes([cause.as_bytes()[0]; 16])),
                    provenance: None,
                })
            }),
            recorded_at: Some(Timestamp {
                seconds: 1 + i64::try_from(sequence).unwrap(),
                nanos: 0,
            }),
            ..EventMeta::default()
        }),
    }
}

fn book(root: u8, sequences: std::ops::Range<u64>, cause: &str) -> EventBook {
    let next = sequences.end;
    EventBook {
        cover: Some(cover(root)),
        pages: sequences.map(|s| page(s, cause)).collect(),
        snapshot: None,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
    }
}

fn hand(held: &Held<Pages>, book: EventBook) -> Option<Any> {
    block_on_ready(held.dispatch(&ProjectRequest {
        events: Some(book),
        resequenced: false,
    }))
    .unwrap()
    .projection
}

fn folded(held: &Held<Pages>) -> Vec<(u8, u64)> {
    held.lock().folded.clone()
}

/// The kernel hands a commit inline and the catch-up then hands the stream from 0; pages already folded are passed over so each page is folded once.
#[test]
fn a_page_both_drivers_hand_is_folded_once() {
    let held = Held::<Pages>::default();
    let catch_up = held.clone();
    hand(&held, book(1, 0..2, "a"));
    hand(&catch_up, book(1, 0..3, "a"));
    hand(&held, book(1, 2..4, "a"));
    assert_eq!(folded(&held), [(1, 0), (1, 1), (1, 2), (1, 3)]);
}

/// A dispatch answers with the model's view of the book's own stream, taken after the fold.
#[test]
fn the_projection_is_the_models_view_of_the_books_stream() {
    let held = Held::<Pages>::default();
    hand(&held, book(2, 0..1, "a"));
    let view = hand(&held, book(1, 0..3, "a")).unwrap();
    assert_eq!(view.value.as_ref(), [3]);
}

/// A purge leaves a tombstone: the stream restarts there, the deleted pages below it are owed nothing, the model is told of the tombstone, and what follows folds after it.
#[test]
fn a_stream_closed_by_a_tombstone_is_folded_afresh_from_it() {
    let held = Held::<Pages>::default();
    hand(&held, book(1, 0..3, "a"));
    let mut again = book(1, 3..3, "b");
    again.pages.push(tombstone::page(3));
    again.pages.push(page(4, "b"));
    again.next_sequence = Some(angzarr_embedded::v1::Sequence::at(5));
    hand(&held, again);
    assert_eq!(held.lock().gone, [1], "the model was told of the tombstone");
    assert_eq!(folded(&held), [(1, 4)]);
}

/// A tombstone ahead of the fold (the events between are deleted) is the stream's next event, not a gap, so no fill is asked of the store.
#[test]
fn a_tombstone_past_the_fold_is_no_gap() {
    let store = Arc::new(Store {
        reads: Mutex::new(Vec::new()),
        fails: AtomicBool::new(false),
    });
    let held = Held::<Pages>::new(Some(store.clone()));
    hand(&held, book(1, 0..2, "a"));
    let mut closed = book(1, 5..5, "a");
    closed.pages.push(tombstone::page(5));
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(6));
    hand(&held, closed);
    assert!(store.reads.lock().unwrap().is_empty(), "nothing filled");
    assert_eq!(folded(&held), Vec::<(u8, u64)>::new());
    hand(&held, book(1, 6..7, "a"));
    assert_eq!(folded(&held), [(1, 6)], "folded after the tombstone");
}

/// A tombstone the other driver already handed is passed over and resets the model only once.
#[test]
fn a_tombstone_folded_already_is_passed_over() {
    let held = Held::<Pages>::default();
    let mut closed = book(1, 0..0, "a");
    closed.pages.push(tombstone::page(0));
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(1));
    hand(&held, closed.clone());
    hand(&held, book(1, 1..2, "a"));
    hand(&held, closed);
    assert_eq!(held.lock().gone, [1], "told once");
    assert_eq!(folded(&held), [(1, 1)]);
}

/// Without a fill, a book past the fold is not folded out of order; it waits for the catch-up to hand the stream in order.
#[test]
fn a_gap_with_no_fill_waits_for_the_catch_up() {
    let held = Held::<Pages>::default();
    hand(&held, book(1, 0..1, "a"));
    hand(&held, book(1, 3..4, "a"));
    assert_eq!(folded(&held), [(1, 0)], "nothing out of order");
    hand(&held, book(1, 0..4, "a"));
    assert_eq!(folded(&held), [(1, 0), (1, 1), (1, 2), (1, 3)]);
}

/// The store's pages, as a fill reads them; each read is recorded.
struct Store {
    reads: Mutex<Vec<(u64, u64)>>,
    fails: AtomicBool,
}

impl Fill for Store {
    fn pages<'a>(
        &'a self,
        _cover: &'a Cover,
        from: u64,
        to: u64,
    ) -> BoxFuture<'a, Result<Vec<EventPage>, StoreError>> {
        self.reads.lock().unwrap().push((from, to));
        let fails = self.fails.load(Ordering::SeqCst);
        Box::pin(async move {
            if fails {
                return Err(StoreError::transient(
                    angzarr_embedded::angzarr_ports::Cause::new("down", []),
                ));
            }
            Ok((from..to).map(|s| page(s, "a")).collect())
        })
    }
}

/// With a fill, the pages a gap is owed are read from the store and folded before the book that revealed the gap.
#[test]
fn a_gap_is_filled_from_the_store_first() {
    let store = Arc::new(Store {
        reads: Mutex::new(Vec::new()),
        fails: AtomicBool::new(false),
    });
    let held = Held::<Pages>::new(Some(store.clone()));
    hand(&held, book(1, 0..1, "a"));
    let view = hand(&held, book(1, 3..4, "a")).unwrap();
    assert_eq!(*store.reads.lock().unwrap(), [(1, 3)]);
    assert_eq!(folded(&held), [(1, 0), (1, 1), (1, 2), (1, 3)]);
    assert_eq!(view.value.as_ref(), [4]);
}

/// A failing fill folds nothing out of order and returns the coded `held-projection-gap-unfilled` error with the stream and range; the model keeps its state and the next book retries the fill.
#[test]
fn a_fill_that_fails_is_said_and_the_next_book_retries_it() {
    let store = Arc::new(Store {
        reads: Mutex::new(Vec::new()),
        fails: AtomicBool::new(true),
    });
    let held = Held::<Pages>::new(Some(store.clone()));
    hand(&held, book(1, 0..1, "a"));
    let failed = block_on_ready(held.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(1, 3..4, "a")),
    }))
    .expect_err("a gap the store cannot fill is the handler's error");
    assert_eq!(
        failed.extras.get("cause").map(String::as_str),
        Some("held-projection-gap-unfilled")
    );
    for (name, value) in [
        ("cause.projector", "pages"),
        ("cause.domain", "d"),
        ("cause.root", "01010101010101010101010101010101"),
        ("cause.from", "1"),
        ("cause.to", "3"),
    ] {
        assert_eq!(
            failed.extras.get(name).map(String::as_str),
            Some(value),
            "{name}: {failed:?}"
        );
    }
    assert!(
        failed
            .extras
            .get("cause.ext_err_txt")
            .is_some_and(|t| !t.is_empty()),
        "{failed:?}"
    );
    assert_eq!(folded(&held), [(1, 0)], "the model is as it was");
    assert_eq!(held.position(), 1, "nothing changed, nobody woken");

    // The next book of the stream retries the fill, the store being well.
    store.fails.store(false, Ordering::SeqCst);
    hand(&held, book(1, 4..5, "a"));
    assert_eq!(folded(&held), [(1, 0), (1, 1), (1, 2), (1, 3), (1, 4)]);
}

/// A held projector is registered under its model's name.
#[test]
fn the_projector_is_named_by_its_model() {
    assert_eq!(Held::<Pages>::default().name(), "pages");
}

/// Pages with no cause and no instant (never stored) are still folded once, since the sequence alone says where the fold is.
#[test]
fn a_book_of_pages_no_store_recorded_is_folded_once() {
    let held = Held::<Pages>::default();
    let bare = |n: u64| EventBook {
        cover: Some(cover(1)),
        pages: (0..n)
            .map(|sequence| EventPage {
                sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
                body: None,
                meta: None,
            })
            .collect(),
        snapshot: None,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(n)),
    };
    hand(&held, bare(2));
    hand(&held, bare(1));
    assert_eq!(folded(&held), [(1, 0), (1, 1)]);
}

/// A model that counts every page it is handed and never starts afresh.
#[derive(Default)]
struct Counted(usize);

impl Model for Counted {
    const NAME: &'static str = "counted";

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        self.0 += book.pages.len();
        Ok(())
    }

    fn view(&self, _: &Cover) -> Option<Any> {
        None
    }
}

fn hand_counted(held: &Held<Counted>, book: EventBook) {
    block_on_ready(held.dispatch(&ProjectRequest {
        events: Some(book),
        resequenced: false,
    }))
    .unwrap();
}

/// A stream re-handed from 0 (the catch-up after the kernel) reaches the model only for the pages it was not already given.
#[test]
fn a_stream_handed_again_from_0_reaches_the_model_once() {
    let held = Held::<Counted>::default();
    hand_counted(&held, book(1, 0..2, "a"));
    hand_counted(&held, book(1, 0..3, "a"));
    assert_eq!(counted(&held), 3);
}

/// An event the model cannot read is reported as the port's bug and names the offending type url.
#[test]
fn a_bug_names_the_type_the_model_could_not_read() {
    let error = PayloadError::UnknownType {
        type_url: "/nothing.Known".to_string(),
    };
    let coded = super::bug(&error);
    assert!(format!("{coded:?}").contains("/nothing.Known"), "{coded:?}");
}

fn counted(held: &Held<Counted>) -> usize {
    let lock = held.lock();
    let model: &Counted = &lock;
    model.0
}

/// A waker that counts how many times it was woken.
struct Counting(std::sync::atomic::AtomicUsize);

impl std::task::Wake for Counting {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn poll_once<F: std::future::Future + Unpin>(
    future: &mut F,
    counting: &Arc<Counting>,
) -> std::task::Poll<F::Output> {
    let waker = std::task::Waker::from(Arc::clone(counting));
    let mut cx = std::task::Context::from_waker(&waker);
    std::future::Future::poll(std::pin::Pin::new(future), &mut cx)
}

/// A waiter on the position stays pending until a fold moves it, then is woken once and resolves to the new position.
#[test]
fn test_a_change_awaited_resolves_when_a_fold_moves_the_position_and_wakes_its_task() {
    let held: Held<Pages> = Held::default();
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let since = held.position();
    let mut changed = held.changed(since);
    assert!(poll_once(&mut changed, &counting).is_pending());
    hand(&held, book(1, 0..1, "a"));
    assert_eq!(counting.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        poll_once(&mut changed, &counting),
        std::task::Poll::Ready(held.position())
    );
    assert!(held.position() > since);
}

/// A fold landing between reading the position and starting to wait still resolves the wait, so no change is lost.
#[test]
fn test_a_change_between_a_read_and_the_wait_is_not_lost() {
    let held: Held<Pages> = Held::default();
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let read_at = held.position();
    hand(&held, book(1, 0..1, "a"));
    let mut changed = held.changed(read_at);
    assert!(poll_once(&mut changed, &counting).is_ready());
}

/// A book the fold passes over changes nothing, so it neither moves the position nor wakes a waiter.
#[test]
fn test_a_book_the_fold_passes_over_wakes_no_task_and_moves_no_position() {
    let held: Held<Pages> = Held::default();
    hand(&held, book(1, 0..2, "a"));
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let at = held.position();
    let mut changed = held.changed(at);
    assert!(poll_once(&mut changed, &counting).is_pending());
    hand(&held, book(1, 0..2, "a"));
    assert_eq!(held.position(), at);
    assert_eq!(counting.0.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// A notice that something the model reads from beyond its events changed moves the position and wakes waiters.
#[test]
fn test_a_notify_moves_the_position_and_wakes_a_task() {
    let held: Held<Pages> = Held::default();
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let mut changed = held.changed(held.position());
    assert!(poll_once(&mut changed, &counting).is_pending());
    held.notify();
    assert!(poll_once(&mut changed, &counting).is_ready());
}

/// The next sequence owed is the count folded on that stream and 0 for a stream, root or domain never seen.
#[test]
fn test_the_next_sequence_owed_on_a_stream_is_ordered_and_zero_for_one_unseen() {
    let held: Held<Pages> = Held::default();
    assert_eq!(held.next_of("d", &[1; 16]), 0);
    hand(&held, book(1, 0..3, "a"));
    assert_eq!(held.next_of("d", &[1; 16]), 3);
    assert_eq!(held.next_of("d", &[2; 16]), 0);
    assert_eq!(held.next_of("other", &[1; 16]), 0);
}

/// A second model, so two projections can be locked together.
#[derive(Default)]
struct Other;

impl Model for Other {
    const NAME: &'static str = "other";

    fn project(&mut self, _book: &EventBook) -> Result<(), PayloadError> {
        Ok(())
    }

    fn view(&self, _cover: &Cover) -> Option<Any> {
        None
    }
}

fn panic_text(result: std::thread::Result<()>) -> String {
    let payload = result.expect_err("the nested lock panics");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(ToString::to_string))
        .unwrap_or_default()
}

/// Locking a second projection while holding the first panics in either order on one thread, so the lock order a deadlock needs is refused where it is taken without two threads having to meet.
#[test]
fn test_a_second_projection_locked_under_the_first_is_refused_whatever_the_interleaving() {
    let pages: Held<Pages> = Held::new(None);
    let other: Held<Other> = Held::new(None);
    // One thread, no race: the order a deadlock needs is refused where it is
    // taken, so both directions are caught without the two threads meeting.
    let forward = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _first = pages.lock();
        let _second = other.lock();
    }));
    let text = panic_text(forward);
    assert!(
        text.contains("`other` locked while this thread holds `pages`"),
        "{text}"
    );
    let backward = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _first = other.lock();
        let _second = pages.lock();
    }));
    let text = panic_text(backward);
    assert!(
        text.contains("`pages` locked while this thread holds `other`"),
        "{text}"
    );
}

/// Re-locking a projection under its own guard panics instead of deadlocking.
#[test]
fn test_a_projection_locked_again_under_itself_is_refused_not_deadlocked() {
    let pages: Held<Pages> = Held::new(None);
    let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _first = pages.lock();
        let _second = pages.lock();
    }));
    assert!(panic_text(again).contains("`pages` locked while this thread holds `pages`"));
}

/// Locking projections one after the other, each guard dropped first, is allowed.
#[test]
fn test_projections_locked_one_after_the_other_are_free() {
    let pages: Held<Pages> = Held::new(None);
    let other: Held<Other> = Held::new(None);
    drop(pages.lock());
    drop(other.lock());
    {
        let first = pages.lock();
        assert!(first.folded.is_empty());
    }
    drop(pages.lock());
    drop(other.lock());
}

/// A projector whose gap fill failed reports itself behind, naming the stream and missing range, until a later fold fills the range.
#[test]
fn a_projector_behind_after_a_failed_fill_says_where_until_a_fold_fills_it() {
    let store = Arc::new(Store {
        reads: Mutex::new(Vec::new()),
        fails: AtomicBool::new(true),
    });
    let held = Held::<Pages>::new(Some(store.clone()));
    assert!(held.behind().is_empty());
    hand(&held, book(1, 0..1, "a"));
    let _ = block_on_ready(held.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(1, 3..4, "a")),
    }))
    .expect_err("the fill fails");
    let behind = held.behind();
    assert_eq!(behind.len(), 1, "{behind:?}");
    assert_eq!(behind[0].projector, "pages");
    assert_eq!(behind[0].domain, "d");
    assert_eq!(behind[0].root, "01010101010101010101010101010101");
    assert_eq!((behind[0].from, behind[0].to), (1, 3));

    // Still failing: still behind, the range as asked now.
    let _ = block_on_ready(held.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(1, 4..5, "a")),
    }))
    .expect_err("the fill fails again");
    assert_eq!(held.behind().len(), 1);

    // The store recovers and the next book folds the gap: no longer behind.
    store.fails.store(false, Ordering::SeqCst);
    hand(&held, book(1, 5..6, "a"));
    assert!(held.behind().is_empty(), "{:?}", held.behind());
}

/// A gap with no fill to ask is not a failure, so the projector is not marked behind.
#[test]
fn a_gap_nobody_fills_is_no_mark() {
    let held = Held::<Pages>::default();
    hand(&held, book(1, 0..1, "a"));
    hand(&held, book(1, 3..4, "a"));
    assert!(held.behind().is_empty());
}

/// A stream the catch-up hands whole again recovers a projector that was behind on it.
#[test]
fn a_catch_up_that_hands_the_stream_whole_clears_the_mark() {
    let store = Arc::new(Store {
        reads: Mutex::new(Vec::new()),
        fails: AtomicBool::new(true),
    });
    let held = Held::<Pages>::new(Some(store));
    hand(&held, book(1, 0..1, "a"));
    let _ = block_on_ready(held.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(1, 3..4, "a")),
    }));
    assert_eq!(held.behind().len(), 1);
    hand(&held, book(1, 0..4, "a"));
    assert!(held.behind().is_empty());
}

fn at(seconds: i64) -> Option<Timestamp> {
    Some(Timestamp { seconds, nanos: 0 })
}

/// The fold keeps, per stream, the newest instant its events were recorded (how current the model is there); a stream with nothing folded has none.
#[test]
fn the_newest_instant_folded_is_kept_per_stream() {
    let held = Held::<Pages>::default();
    assert_eq!(held.last_recorded("d", &[1; 16]), None);
    hand(&held, book(1, 0..3, "a"));
    hand(&held, book(2, 0..1, "b"));
    assert_eq!(held.last_recorded("d", &[1; 16]), at(3));
    assert_eq!(held.last_recorded("d", &[2; 16]), at(1));
    assert_eq!(held.last_recorded("d", &[3; 16]), None);
    assert_eq!(held.last_recorded("other", &[1; 16]), None);
    hand(&held, book(1, 3..5, "a"));
    assert_eq!(held.last_recorded("d", &[1; 16]), at(5));
}

/// A page folded again or passed over never moves a stream's newest instant backwards.
#[test]
fn a_book_handed_again_does_not_move_the_instant() {
    let held = Held::<Pages>::default();
    hand(&held, book(1, 0..4, "a"));
    hand(&held, book(1, 0..2, "a"));
    assert_eq!(held.last_recorded("d", &[1; 16]), at(4));
}

/// A projector reported behind carries the newest instant it folded on that stream, so a reader can say how stale it is.
#[test]
fn a_projector_behind_says_the_instant_it_folded_to() {
    let store = Arc::new(Store {
        reads: Mutex::new(Vec::new()),
        fails: AtomicBool::new(true),
    });
    let held = Held::<Pages>::new(Some(store));
    hand(&held, book(1, 0..2, "a"));
    let _ = block_on_ready(held.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(1, 5..6, "a")),
    }));
    let behind = held.behind();
    assert_eq!(behind.len(), 1);
    assert_eq!(behind[0].as_of, at(2));
}

/// A model's lock is a registered hold while its guard lives, naming the model and thread, and the hold ends when the guard drops.
#[test]
fn a_locked_model_is_a_live_hold_until_its_guard_drops() {
    let held: Held<Pages> = Held::default();
    let me = format!("{:?}", std::thread::current().id());
    let mine = || {
        super::holding::live()
            .into_iter()
            .filter(|h| h.thread.contains(&me) && h.what == "pages")
            .count()
    };
    assert_eq!(mine(), 0);
    let guard = held.lock();
    assert_eq!(mine(), 1);
    drop(guard);
    assert_eq!(mine(), 0);
}

/// A model that records whether, while it folds, its own lock is a live hold.
#[derive(Default)]
struct Watching;

static FOLD_SAW_ITS_HOLD: AtomicBool = AtomicBool::new(false);

impl Model for Watching {
    const NAME: &'static str = "watching-fold";

    fn project(&mut self, _: &EventBook) -> Result<(), PayloadError> {
        let me = format!("{:?}", std::thread::current().id());
        let held = super::holding::live()
            .into_iter()
            .any(|h| h.thread.contains(&me) && h.what == "watching-fold");
        FOLD_SAW_ITS_HOLD.store(held, Ordering::SeqCst);
        Ok(())
    }

    fn view(&self, _: &Cover) -> Option<Any> {
        None
    }
}

/// The fold a kernel dispatch makes holds the model's lock, which can be the long hold of a wedge, so it is registered as a hold like `lock()` is.
#[test]
fn the_fold_of_a_dispatch_is_a_live_hold() {
    let held = Held::<Watching>::default();
    block_on_ready(held.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(1, 0..1, "a")),
    }))
    .unwrap();
    assert!(FOLD_SAW_ITS_HOLD.load(Ordering::SeqCst));
}

/// A status read must never queue behind a fold or a long hold: with the lock held `try_behind` answers at once that it cannot say, directly and through the trait.
#[test]
fn try_behind_does_not_wait_for_a_held_lock() {
    use super::Behindness;
    let held = Held::<Pages>::default();
    assert_eq!(held.try_behind(), Some(Vec::new()), "free: it says");
    let guard = held.lock();
    assert_eq!(held.try_behind(), None, "held: it does not wait");
    assert_eq!(Behindness::try_behind(&held), None, "through the trait too");
    drop(guard);
    assert_eq!(held.try_behind(), Some(Vec::new()));
}

/// The blocking `behind` read queues for as long as the model is held and answers once the lock is let go, which is the wait an async worker's `as_of` can fall into.
#[test]
fn behind_waits_for_a_held_model_lock_and_answers_once_it_is_let_go() {
    use std::sync::mpsc;
    use std::time::Duration;

    let held = Held::<Pages>::default();
    let (locked, holding) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (answered, answers) = mpsc::channel();
    let held = &held;
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let _lock = held.lock();
            locked.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(30)).unwrap();
        });
        holding
            .recv_timeout(Duration::from_secs(10))
            .expect("the model is held");
        scope.spawn(move || answered.send(held.behind()).unwrap());
        let queued = answers.recv_timeout(Duration::from_millis(500)).is_err();
        release.send(()).unwrap();
        assert!(queued, "behind queued on the held lock");
        assert!(answers
            .recv_timeout(Duration::from_secs(10))
            .expect("answered once the lock was let go")
            .is_empty());
    });
}

fn dispatch_other(held: &Held<Other>) {
    block_on_ready(held.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(1, 0..1, "a")),
    }))
    .unwrap();
}

/// A fold path takes the model's mutex too, so another model's fold under this thread's lock is refused rather than left to deadlock with a thread locking them the other way.
#[test]
fn test_a_fold_under_another_projections_lock_is_refused() {
    let pages: Held<Pages> = Held::new(None);
    let other: Held<Other> = Held::new(None);
    let nested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _first = pages.lock();
        dispatch_other(&other);
    }));
    let text = panic_text(nested);
    assert!(
        text.contains("`other` locked while this thread holds `pages`"),
        "{text}"
    );
}

/// A model whose fold reaches for another projection's lock: the nesting a
/// fold section can hide.
#[derive(Default)]
struct Reaching;

thread_local! {
    static REACHED: std::cell::RefCell<Option<Held<Other>>> = const { std::cell::RefCell::new(None) };
}

impl Model for Reaching {
    const NAME: &'static str = "reaching";

    fn project(&mut self, _book: &EventBook) -> Result<(), PayloadError> {
        REACHED.with(|reached| drop(reached.borrow().as_ref().unwrap().lock()));
        Ok(())
    }

    fn view(&self, _cover: &Cover) -> Option<Any> {
        None
    }
}

/// A model whose fold reaches for another projection's lock is refused, naming both, since a fold section can hide that nesting.
#[test]
fn test_a_lock_taken_inside_a_fold_is_refused() {
    let reaching: Held<Reaching> = Held::new(None);
    REACHED.with(|reached| *reached.borrow_mut() = Some(Held::new(None)));
    let nested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        block_on_ready(reaching.dispatch(&ProjectRequest {
            resequenced: false,
            events: Some(book(1, 0..1, "a")),
        }))
        .unwrap();
    }));
    let text = panic_text(nested);
    assert!(
        text.contains("`other` locked while this thread holds `reaching`"),
        "{text}"
    );
    REACHED.with(|reached| *reached.borrow_mut() = None);
}

/// The nesting tracking has no build gate: a second entry on a thread is refused in a release build too, and allowed again after the first is dropped.
#[test]
fn test_the_tracking_itself_refuses_a_second_entry_in_any_build() {
    let first = super::nesting::enter(1, "a");
    let second = std::panic::catch_unwind(|| drop(super::nesting::enter(2, "b")));
    assert!(panic_text(second).contains("`b` locked while this thread holds `a`"));
    drop(first);
    drop(super::nesting::enter(2, "b"));
}

/// A model whose rows change only for books of stream 2: what a view of its
/// rows is woken by, apart from every fold.
#[derive(Default)]
struct Revised {
    revision: u64,
}

impl Model for Revised {
    const NAME: &'static str = "revised";

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        if book.cover.as_ref().unwrap().root.as_ref().unwrap().value[0] == 2 {
            self.revision += 1;
        }
        Ok(())
    }

    fn view(&self, _: &Cover) -> Option<Any> {
        None
    }

    fn revision(&self) -> u64 {
        self.revision
    }
}

fn hand_revised(held: &Held<Revised>, book: EventBook) {
    block_on_ready(held.dispatch(&ProjectRequest {
        events: Some(book),
        resequenced: false,
    }))
    .unwrap();
}

/// A fold that leaves the model's rows as they were moves the position (every watcher is woken) but not the revision, so a view of the rows is not woken.
#[test]
fn test_a_fold_that_leaves_the_rows_wakes_no_view_of_them() {
    let held: Held<Revised> = Held::default();
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let at = held.revision_position();
    let mut revised = held.revised(at);
    assert!(poll_once(&mut revised, &counting).is_pending());
    let position = held.position();
    hand_revised(&held, book(1, 0..1, "a"));
    assert!(held.position() > position, "the fold is announced");
    assert_eq!(held.revision_position(), at);
    assert!(poll_once(&mut revised, &counting).is_pending());
    assert_eq!(counting.0.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// A fold that changes the model's rows moves its revision and wakes a view of them.
#[test]
fn test_a_fold_that_changes_the_rows_wakes_a_view_of_them() {
    let held: Held<Revised> = Held::default();
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let at = held.revision_position();
    let mut revised = held.revised(at);
    assert!(poll_once(&mut revised, &counting).is_pending());
    hand_revised(&held, book(2, 0..1, "a"));
    assert_eq!(counting.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(poll_once(&mut revised, &counting).is_ready());
    assert!(held.revision_position() > at);
}

/// A notice that what the model reads from beyond its events changed also wakes a view of the rows, which may show it.
#[test]
fn test_a_notify_wakes_a_view_of_the_rows() {
    let held: Held<Revised> = Held::default();
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let mut revised = held.revised(held.revision_position());
    assert!(poll_once(&mut revised, &counting).is_pending());
    held.notify();
    assert!(poll_once(&mut revised, &counting).is_ready());
}
