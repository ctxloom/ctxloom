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

/// The CPU a spinning worker burns before it reports.
const SPUN: Duration = Duration::from_millis(100);

/// How long a test waits for a worker before failing: a bound that says the
/// worker is stuck, not a guess at how long the work takes.
const GIVE_UP: Duration = Duration::from_secs(60);

/// Burn CPU on the calling thread until `clock` (this thread's own) has
/// advanced by `cpu`, failing past [`GIVE_UP`] of wall time.
fn spin_cpu(clock: &dyn super::ThreadCpu, cpu: Duration) {
    let start = clock.cpu_time().expect("reads");
    let began = Instant::now();
    let mut x = 0u64;
    while clock.cpu_time().expect("reads").saturating_sub(start) < cpu {
        assert!(
            began.elapsed() < GIVE_UP,
            "spun {GIVE_UP:?} without {cpu:?} of CPU"
        );
        for _ in 0..10_000 {
            x = std::hint::black_box(x.wrapping_add(1));
        }
    }
}

// A reader made on one thread and read from another sees that thread's CPU
// time grow while it spins, and stand still while it sleeps.
#[test]
fn another_threads_cpu_time_grows_while_it_spins_and_stands_still_asleep() {
    let (reader_tx, reader_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<bool>();
    let (spun_tx, spun_rx) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        let mine = this_thread_cpu().expect("a clock");
        reader_tx.send(this_thread_cpu().expect("a clock")).unwrap();
        // true: spin; false: finish.
        while let Ok(true) = go_rx.recv() {
            // Spin until this thread's OWN clock has advanced by SPUN of CPU,
            // however long a loaded machine takes to schedule it, then say so:
            // the test reads after the work is done, never after a wall-clock
            // guess at it.
            spin_cpu(mine.as_ref(), SPUN);
            spun_tx.send(()).unwrap();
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
    // Spinning: once the worker has spun SPUN of its own CPU, another
    // thread's reader sees at least that.
    go_tx.send(true).unwrap();
    spun_rx
        .recv_timeout(GIVE_UP)
        .expect("the worker finished spinning");
    let spun = reader.cpu_time().expect("reads");
    assert!(
        spun.saturating_sub(asleep) >= SPUN,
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
