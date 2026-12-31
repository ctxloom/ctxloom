//! A prompt that a hook of the agent blocks (review of 28 December, suspicion 9): the child's turn ends, as failed and not taken, with
//! what the hook said; the worker is idle and takes its next message; and the person can read that the message was refused. Real program,
//! bus and stand-in agent, which blocks as the real Claude does (measured: no echo, and a `result` that is no error).
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it reads the projection once it has caught up, with the harness's own backstop"
)]

use std::time::{Duration, Instant};

use next_acceptance::sentences::dispatch;
use next_acceptance::world::World;
use serde_json::json;

const CHILD: &str = "brisk-copper-moth";

fn step(world: &mut World, text: &str) {
    if let Err(failure) = dispatch(world, text) {
        panic!("{text}: {failure}");
    }
}

fn until(world: &mut World, what: &str, mut ready: impl FnMut(&mut World) -> bool) {
    let end = Instant::now() + world.list_wait;
    while !ready(world) {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn shown(world: &mut World, line: &str) -> String {
    world.cmd(line).expect("a command");
    let ran = world.last().expect("ran");
    format!("{}{}", ran.stdout, ran.stderr)
}

#[test]
#[ignore = "pending: the agent's tool that opens a child is not built (F2): the child never comes up on the new core"]
fn a_blocked_prompt_ends_the_turn_the_worker_is_idle_and_takes_the_next_message() {
    let mut world = World::new();
    step(
        &mut world,
        r#"a child "brisk-copper-moth" whose agent has answered "check the tests" and is idle"#,
    );
    world
        .agent(CHILD)
        .order(&json!({"op":"block","on":true}))
        .expect("order");
    step(
        &mut world,
        r#"I run 'ctxloom worker send brisk-copper-moth wake "now the docs"'"#,
    );
    // The agent never took it: nothing of it begins a turn, and its refusal is what the person reads.
    until(&mut world, "the refusal is in the transcript", |world| {
        shown(world, &format!("ctxloom worker transcript {CHILD}"))
            .contains("the message was refused, and not taken")
    });
    until(&mut world, "the worker is idle", |world| {
        world
            .worker_row(CHILD)
            .is_ok_and(|row| row.state.starts_with("idle"))
    });
    assert!(
        !world
            .agent(CHILD)
            .events_of("turn-begun")
            .iter()
            .any(|e| e["texts"].to_string().contains("now the docs")),
        "no turn began on the blocked message"
    );
    // The hook lets prompts through again: the next message is taken, once.
    world
        .agent(CHILD)
        .order(&json!({"op":"block","on":false}))
        .expect("order");
    step(
        &mut world,
        r#"I run 'ctxloom worker send brisk-copper-moth wake "then the notes"'"#,
    );
    until(&mut world, "the next message is taken", |world| {
        world
            .agent(CHILD)
            .events_of("turn-begun")
            .iter()
            .any(|e| e["texts"].to_string().contains("then the notes"))
    });
    until(&mut world, "the worker is idle again", |world| {
        world
            .worker_row(CHILD)
            .is_ok_and(|row| row.state.starts_with("idle"))
    });
}
