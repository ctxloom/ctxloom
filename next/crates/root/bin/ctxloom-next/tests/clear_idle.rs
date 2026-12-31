//! After a clear the new conversation begins with nothing to hand over, so nothing is written to its agent, which says nothing then
//! (Claude's stream is silent until it is written to): the worker is shown as started and idle, takes the next message, and a stop works.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: the list is read from a projection with the harness's backstop"
)]

use std::time::{Duration, Instant};

use next_acceptance::sentences::dispatch;
use next_acceptance::world::World;

const CHILD: &str = "brisk-copper-moth";

fn step(world: &mut World, text: &str) {
    if let Err(failure) = dispatch(world, text) {
        panic!("{text}: {failure}");
    }
}

#[test]
#[ignore = "pending: the agent's tool that opens a child is not built (F2): the child never comes up on the new core"]
fn a_cleared_child_with_nothing_to_hand_over_is_idle_takes_the_next_message_and_stops() {
    let mut world = World::new();
    step(&mut world, r#"an open, idle child "brisk-copper-moth""#);
    world
        .cmd(&format!("ctxloom worker clear {CHILD}"))
        .expect("a command");
    world
        .wait_event(CHILD, "start", 2)
        .expect("the new conversation's agent runs");
    let until = Instant::now() + world.list_wait;
    let mut state = String::new();
    while Instant::now() < until {
        state = world.worker_row(CHILD).expect("listed").state;
        if state.starts_with("idle") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        state.starts_with("idle"),
        "the cleared worker is shown as {state:?}"
    );
    step(
        &mut world,
        r#"I run 'ctxloom worker send brisk-copper-moth wake "write the docs"'"#,
    );
    world
        .wait_event(CHILD, "turn-ended", 1)
        .expect("the next message is answered");
    world
        .cmd(&format!("ctxloom worker stop {CHILD}"))
        .expect("a command");
    let ran = world.last().expect("ran");
    assert!(ran.succeeded(), "the stop: {}{}", ran.stdout, ran.stderr);
}
