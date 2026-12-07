use std::time::{Duration, Instant};

use super::this_thread_cpu;

/// Burn CPU on the calling thread for about `for_`.
fn spin(for_: Duration) {
    let start = Instant::now();
    let mut x = 0u64;
    while start.elapsed() < for_ {
        x = std::hint::black_box(x.wrapping_add(1));
    }
}

// A reader made on one thread and read from another sees that thread's CPU
// time grow while it spins, and stand still while it sleeps.
#[test]
fn another_threads_cpu_time_grows_while_it_spins_and_stands_still_asleep() {
    let (reader_tx, reader_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<bool>();
    let worker = std::thread::spawn(move || {
        reader_tx.send(this_thread_cpu().expect("a clock")).unwrap();
        // true: spin; false: finish.
        while let Ok(true) = go_rx.recv() {
            spin(Duration::from_millis(200));
        }
    });
    let reader = reader_rx.recv().unwrap();
    let before = reader.cpu_time().expect("reads");
    // Asleep (blocked on recv): the reading does not move.
    std::thread::sleep(Duration::from_millis(150));
    let asleep = reader.cpu_time().expect("reads");
    assert!(
        asleep.saturating_sub(before) < Duration::from_millis(50),
        "a blocked thread used {:?}",
        asleep.saturating_sub(before)
    );
    // Spinning: it moves by about what it spun.
    go_tx.send(true).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let spun = reader.cpu_time().expect("reads");
    assert!(
        spun.saturating_sub(asleep) >= Duration::from_millis(100),
        "a spinning thread used {:?}",
        spun.saturating_sub(asleep)
    );
    go_tx.send(false).unwrap();
    worker.join().unwrap();
}

// The reading is the owning thread's, not the reader's: this thread spinning
// does not move another's clock.
#[test]
fn the_reading_is_the_threads_that_made_it_not_the_readers() {
    let (tx, rx) = std::sync::mpsc::channel();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        tx.send(this_thread_cpu().expect("a clock")).unwrap();
        let _ = stop_rx.recv();
    });
    let reader = rx.recv().unwrap();
    let before = reader.cpu_time().expect("reads");
    spin(Duration::from_millis(200));
    let after = reader.cpu_time().expect("reads");
    assert!(after.saturating_sub(before) < Duration::from_millis(50));
    stop_tx.send(()).unwrap();
    worker.join().unwrap();
}
