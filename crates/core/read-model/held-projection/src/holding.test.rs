use std::sync::mpsc;

use super::{held, live, patiently, Hold, PATIENCE};

/// The live holds this test's thread named `thread` has.
fn of(thread: &str) -> Vec<Hold> {
    live()
        .into_iter()
        .filter(|hold| hold.thread.contains(thread))
        .collect()
}

/// A live hold is listed with its holder thread and what it holds, and disappears once released, so a watcher can name a stuck holder.
#[test]
fn a_hold_is_listed_with_who_holds_what_while_it_lasts_and_not_after() {
    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let worker = std::thread::Builder::new()
        .name("holder-lists".to_string())
        .spawn(move || {
            let hold = held("the-model");
            held_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            drop(hold);
        })
        .unwrap();
    held_rx.recv().unwrap();
    let live = of("holder-lists");
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0].what, "the-model");
    release_tx.send(()).unwrap();
    worker.join().unwrap();
    assert!(of("holder-lists").is_empty(), "released");
}

/// Every hold gets a distinct id, so a watcher can tell a fresh hold on the same thread from the one it saw before.
#[test]
fn each_hold_has_its_own_id_so_a_watcher_can_tell_a_new_one_from_the_old() {
    let a = held("a-id");
    let b = held("b-id");
    let me = format!("{:?}", std::thread::current().id());
    let mine: Vec<Hold> = live()
        .into_iter()
        .filter(|h| h.thread.contains(&me))
        .collect();
    assert_eq!(mine.len(), 2, "{mine:?}");
    assert_ne!(mine[0].id, mine[1].id);
    drop((a, b));
}

/// A status read waits a few tries for a lock a fold holds for microseconds, so a fold in flight is not reported as a stuck holder, and it gives up after its bounded tries so a stuck holder never queues it.
#[test]
fn a_lock_free_within_the_tries_is_taken_and_one_held_past_them_is_not() {
    let mut attempts = 0;
    let got = patiently(|| {
        attempts += 1;
        (attempts == 3).then_some("taken")
    });
    assert_eq!((got, attempts), (Some("taken"), 3));
    let mut tried = 0;
    let never: Option<()> = patiently(|| {
        tried += 1;
        None
    });
    assert_eq!(never, None);
    assert_eq!(tried, PATIENCE, "bounded: it stops after its tries");
}

/// The side recorded for a hold `f` takes on this thread.
fn side_of(what: &'static str, f: impl FnOnce() -> super::Holding) -> super::Side {
    let hold = f();
    let me = format!("{:?}", std::thread::current().id());
    let side = live()
        .into_iter()
        .find(|h| h.thread.contains(&me) && h.what == what)
        .map(|h| h.side)
        .expect("listed while it lasts");
    drop(hold);
    side
}

/// A hold records whether it was taken outside a task, on the blocking side or in an async task, because tokio names both worker kinds alike and a long hold only parks an async worker.
#[test]
fn a_hold_says_whether_it_was_taken_on_the_blocking_side_in_a_task_or_outside() {
    use super::Side;
    assert_eq!(side_of("side-plain", || held("side-plain")), Side::Outside);
    assert_eq!(
        side_of("side-blocking", || crate::blocking_side::run(|| held(
            "side-blocking"
        ))),
        Side::Blocking
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let in_task = runtime.block_on(async {
        tokio::spawn(async { side_of("side-task", || held("side-task")) })
            .await
            .unwrap()
    });
    assert_eq!(in_task, Side::Task);
}
