//! A forced stop of a person's own worker ends the worker's agent and everything it started, and leaves the daemon that serves: the same
//! process, with the same number. Real program, bus and stand-in agent.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it reads the processes of its own home"
)]

use next_acceptance::sentences::dispatch;
use next_acceptance::world::World;

fn step(world: &mut World, text: &str) {
    if let Err(failure) = dispatch(world, text) {
        panic!("{text}: {failure}");
    }
}

#[test]
fn a_forced_stop_of_a_persons_own_worker_leaves_the_daemon_with_the_same_number() {
    let mut world = World::new();
    step(
        &mut world,
        "an agent and its runner have 20 seconds to react to a stop",
    );
    step(
        &mut world,
        r#"Alice's own worker "amber-quiet-heron" whose agent is held in a turn and runs a command"#,
    );
    let before: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    assert_eq!(before.len(), 1, "one daemon serves: {before:?}");
    step(
        &mut world,
        r#"I start "ctxloom worker stop amber-quiet-heron""#,
    );
    step(&mut world, "20 seconds passes on ctxloom's clock");
    step(&mut world, "the started command succeeds");
    step(
        &mut world,
        r#"the agent of "amber-quiet-heron" and every command it started have exited"#,
    );
    let after: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    assert_eq!(
        after, before,
        "the daemon is the one that served before the forced stop"
    );
    assert!(
        world.d.daemon_serves(),
        "the daemon still serves after the forced stop"
    );
}
