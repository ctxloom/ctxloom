//! What the worker list says of a worker once everything it was given is answered or cut on purpose: idle. A turn that an interrupt cut
//! is done (the worker's own mailbox says so); the list must not count its messages as unanswered for ever (found with a real agent:
//! the worker stayed "working" after every message was answered). Real program, bus and stand-in agent.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it reads the projection once it has caught up, with the harness's own backstop"
)]

use std::time::{Duration, Instant};

use next_acceptance::sentences::dispatch;
use next_acceptance::world::World;

fn step(world: &mut World, text: &str) {
    if let Err(failure) = dispatch(world, text) {
        panic!("{text}: {failure}");
    }
}

/// The list is read from a projection that may be a moment behind the record: it is read until it says `state`, at most the backstop.
fn state_when(world: &mut World, worker: &str, wanted: &str) -> String {
    let until = Instant::now() + world.list_wait;
    loop {
        let state = world
            .worker_row(worker)
            .expect("the worker is listed")
            .state;
        if state.starts_with(wanted) || Instant::now() >= until {
            return state;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "pending: the agent's tool that opens a child is not built (F2): the child never comes up on the new core"]
fn a_worker_whose_turn_an_interrupt_cut_is_idle_when_the_rest_is_answered() {
    let mut world = World::new();
    step(
        &mut world,
        r#"a child "brisk-copper-moth" whose agent has the way interrupt, and is held in a turn on "check the tests" while a command runs"#,
    );
    step(
        &mut world,
        r#"I run 'ctxloom worker send brisk-copper-moth interrupt "now the docs"'"#,
    );
    step(
        &mut world,
        r#"the turn on "check the tests" has ended, cut off"#,
    );
    step(
        &mut world,
        "that command is let finish, if it still runs, and the agent is let go",
    );
    step(
        &mut world,
        r#"its agent received "now the docs" once, in a new turn, though the command never ended by itself"#,
    );
    let state = state_when(&mut world, "brisk-copper-moth", "idle");
    assert!(
        state.starts_with("idle"),
        "everything the worker was given is done, and the list says {state:?}"
    );
}
