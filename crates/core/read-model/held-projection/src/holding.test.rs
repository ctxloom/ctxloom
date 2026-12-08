use std::sync::mpsc;

use super::{held, live, patiently, Hold, PATIENCE};

/// The live holds this test's thread named `thread` has.
fn of(thread: &str) -> Vec<Hold> {
    live()
        .into_iter()
        .filter(|hold| hold.thread.contains(thread))
        .collect()
}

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

// A status read waits a moment for a lock a fold has for microseconds, so a
// fold in flight is not reported as a stuck holder, and gives up after its
// tries so a stuck holder never queues it.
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
