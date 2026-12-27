//! A runtime that has a thread blocked for as long as an agent lives (a lock waited for, a process waited for) ends at once.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

#[test]
fn a_runtime_with_a_blocked_thread_ends_without_waiting_for_it() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .build()
        .expect("a runtime");
    // A thread that blocks until it is told, as one that waits for a lock does; it is told only after the runtime has ended.
    let (tell, told) = mpsc::channel::<()>();
    let (blocked, is_blocked) = mpsc::channel::<()>();
    runtime.spawn_blocking(move || {
        blocked.send(()).expect("said");
        let _ = told.recv();
    });
    is_blocked.recv().expect("the thread blocks");
    let before = Instant::now();
    end(runtime, Duration::from_millis(100));
    assert!(
        before.elapsed() < Duration::from_secs(30),
        "the end waited for the thread"
    );
    drop(tell);
}
