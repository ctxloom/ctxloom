use std::sync::mpsc;
use std::time::Duration;

use super::{held, longer_than, Hold};

/// The live holds this test's thread named `thread` has.
fn of(thread: &str, limit: Duration) -> Vec<Hold> {
    longer_than(limit)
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
    std::thread::sleep(Duration::from_millis(20));
    let live = of("holder-lists", Duration::from_millis(10));
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0].what, "the-model");
    assert!(live[0].held_for >= Duration::from_millis(10));
    release_tx.send(()).unwrap();
    worker.join().unwrap();
    assert!(of("holder-lists", Duration::ZERO).is_empty(), "released");
}

// A young hold is not a finding: only one past the limit is.
#[test]
fn a_hold_younger_than_the_limit_is_not_listed() {
    let _hold = held("young");
    let me = format!("{:?}", std::thread::current().id());
    let young: Vec<Hold> = longer_than(Duration::from_secs(60))
        .into_iter()
        .filter(|h| h.thread.contains(&me))
        .collect();
    assert!(young.is_empty(), "{young:?}");
}

#[test]
fn each_hold_has_its_own_id_so_a_watcher_can_tell_a_new_one_from_the_old() {
    let a = held("a-id");
    let b = held("b-id");
    let me = format!("{:?}", std::thread::current().id());
    let mine: Vec<Hold> = longer_than(Duration::ZERO)
        .into_iter()
        .filter(|h| h.thread.contains(&me))
        .collect();
    assert_eq!(mine.len(), 2, "{mine:?}");
    assert_ne!(mine[0].id, mine[1].id);
    drop((a, b));
}

// A status read waits a moment for a lock a fold has for microseconds, so a
// fold in flight is not reported as a stuck holder, and gives up at its limit
// so a stuck holder never queues it.
#[test]
fn a_lock_free_within_the_limit_is_taken_and_one_held_past_it_is_not() {
    use super::within;
    let mut attempts = 0;
    let got = within(Duration::from_secs(5), || {
        attempts += 1;
        (attempts == 3).then_some("taken")
    });
    assert_eq!((got, attempts), (Some("taken"), 3));
    let started = std::time::Instant::now();
    let never: Option<()> = within(Duration::from_millis(30), || None);
    assert_eq!(never, None);
    assert!(started.elapsed() >= Duration::from_millis(30));
    assert!(started.elapsed() < Duration::from_secs(5), "bounded");
}
