//! The hosted tests run on test threads of 2 MiB. A debug build's poll
//! frames are far larger than the futures they poll, and every await site
//! holds its callee's whole future, so what matters is the stack the tests
//! actually reach: this runs each test that once overflowed on a large
//! painted stack, reads how deep it went, and holds that to a budget. The
//! size of the round's own futures is held too, since their growth is what
//! deepens every frame above them.

use super::*;

/// The stack a test thread has (Rust's default for a spawned thread).
const TEST_STACK: usize = 2 * 1024 * 1024;
/// What a hosted test may reach: 60% of its thread's stack. The deepest
/// reaches about 0.87 MB (42%), so the budget leaves 40% growth before it
/// trips, and 0.75 MiB of stack still free when it does, so the breach is
/// reported by this test and not as an abort in an unrelated one.
const STACK_BUDGET: usize = TEST_STACK / 10 * 6;
/// What a round's future may be: clippy's own `large_futures` threshold,
/// the size past which a future is worth boxing at its source. The round
/// is about 10 KB; before the kernel's future was boxed in the test edge it
/// was 21 KB.
const FUTURE_BUDGET: usize = 16 * 1024;

/// The stack the measuring thread has: room to see how far past a test's
/// own a run would have gone.
const MEASURING_STACK: usize = 64 * 1024 * 1024;
/// What is left unpainted just below the measuring frame, so painting does
/// not overwrite the frame doing it.
const GAP: usize = 16 * 1024;
/// What is left unpainted at the far end, for the guard page and what the
/// thread's start already used.
const GUARD: usize = 1024 * 1024;
const PAINT: u8 = 0xAA;

/// How many bytes of stack `body`, run to completion on a current-thread
/// runtime on a thread of its own, reaches below where it starts.
fn deepest<F: std::future::Future<Output = ()> + 'static>(body: fn() -> F) -> usize {
    std::thread::Builder::new()
        .stack_size(MEASURING_STACK)
        .spawn(move || {
            let top = std::hint::black_box(0u8);
            let top = std::ptr::addr_of!(top) as usize;
            let low = top - (MEASURING_STACK - GUARD);
            let painted = std::ptr::slice_from_raw_parts_mut(low as *mut u8, top - GAP - low);
            // SAFETY: the range lies inside this thread's own stack, below
            // every live frame, and above its guard page.
            unsafe { (*painted).fill(PAINT) };
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(body());
            // SAFETY: as above; nothing runs on this thread while it is read.
            let painted = unsafe { &*painted };
            let touched = painted
                .iter()
                .position(|b| *b != PAINT)
                .unwrap_or(painted.len());
            top - (low + touched)
        })
        .unwrap()
        .join()
        .unwrap()
}

/// The tests that overflowed, by name, with the stack each reaches.
fn reached() -> Vec<(&'static str, usize)> {
    vec![
        (
            "a_draining_daemon_hands_a_child_owed_a_restart_over_and_restarts_none",
            deepest(a_draining_daemon_hands_over),
        ),
        (
            "a_request_asked_twice_or_replayed_restarts_once",
            deepest(a_request_asked_twice),
        ),
        (
            "a_child_past_its_rehost_budget_stays_ended_and_its_owner_is_told",
            deepest(|| past_the_rehost_budget(true)),
        ),
        (
            "a_child_past_its_rehost_budget_tells_an_owner_nobody_watches",
            deepest(|| past_the_rehost_budget(false)),
        ),
    ]
}

/// The hosted tests that overflowed reach under 60% of the 2 MiB a test
/// thread has, so growth fails here, naming the test and its depth, and not
/// as a SIGSEGV in unrelated tests.
#[test]
fn test_the_hosted_tests_that_overflowed_stay_within_their_stack_budget() {
    let over: Vec<String> = reached()
        .into_iter()
        .filter(|(_, bytes)| *bytes > STACK_BUDGET)
        .map(|(name, bytes)| {
            format!("{name} reaches {bytes} bytes, budget {STACK_BUDGET} of {TEST_STACK}")
        })
        .collect();
    assert!(over.is_empty(), "stack grew:\n{}", over.join("\n"));
}

/// The daemon's round futures stay under the budget: each await site above
/// them holds one, so their growth deepens every hosted test's frames.
#[test]
fn test_the_daemons_round_futures_stay_within_their_size_budget() {
    let world = &mut World::new(Box::new(Plans));
    let store = world.edge.store.clone();
    let over: Vec<String> =
        crate::daemon::frames::round_futures(&mut world.daemon, &store, world.edge.catalog())
            .into_iter()
            .filter(|(_, bytes)| *bytes > FUTURE_BUDGET)
            .map(|(name, bytes)| {
                format!("the future of {name} is {bytes} bytes, budget {FUTURE_BUDGET}")
            })
            .collect();
    assert!(over.is_empty(), "a round future grew:\n{}", over.join("\n"));
}
