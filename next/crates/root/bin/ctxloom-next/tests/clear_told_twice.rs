//! A clear that the program's hook tells twice (the client tries again with one call, also while the first telling is inside its
//! take-over) makes one run that goes on, and not two: the run that went on is in the new conversation already.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: the list is read from a projection with the harness's backstop"
)]

use std::time::{Duration, Instant};

use next_acceptance::sentences::dispatch;
use next_acceptance::world::World;
use serde_json::json;

const WORKER: &str = "amber-quiet-heron";

fn step(world: &mut World, text: &str) {
    if let Err(failure) = dispatch(world, text) {
        panic!("{text}: {failure}");
    }
}

fn runs(world: &mut World) -> String {
    world
        .cmd(&format!("ctxloom worker show {WORKER}"))
        .expect("a command");
    let ran = world.last().expect("ran");
    ran.stdout
        .lines()
        .skip_while(|l| l.trim() != "runs")
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_same_clear_told_again_makes_no_second_run_that_goes_on() {
    told_again(false);
}

#[test]
fn the_same_clear_told_while_the_first_is_inside_its_take_over_makes_no_second_run_either() {
    told_again(true);
}

fn told_again(inside: bool) {
    let mut world = World::new();
    step(
        &mut world,
        r#"Alice's own worker "amber-quiet-heron" that is idle"#,
    );
    world.cur = WORKER.to_owned();
    let moment = "runner-cleared".to_owned();
    if inside {
        world.d.moments.hold(&moment).expect("held");
        world.armed.push(moment.clone());
    }
    step(
        &mut world,
        "Alice types her program's own clear in her terminal",
    );
    if inside {
        world.d.wait_held(&moment, 1).expect("inside the take-over");
    }
    // The hook of the same clear comes again: the same session start, in the conversation that the program is in.
    let told = world.agent(WORKER).events_of("hooked").len();
    world
        .agent(WORKER)
        .order(&json!({"op":"hook","event":"SessionStart","payload":{"source":"clear"}}))
        .expect("order");
    world
        .wait_event(WORKER, "hooked", told + 1)
        .expect("the hook was made");
    if inside {
        world.d.moments.release(&moment).expect("let go");
    }
    let until = Instant::now() + world.list_wait;
    while !runs(&mut world).contains("working") {
        assert!(Instant::now() < until, "the run that goes on never came");
        std::thread::sleep(Duration::from_millis(50));
    }
    if inside {
        world.d.moments.release(&moment).expect("let go");
    }
    let until = Instant::now() + world.list_wait;
    while !runs(&mut world).contains("working") {
        assert!(Instant::now() < until, "the run that goes on never came");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_secs(2));
    let shown = runs(&mut world);
    assert!(
        !shown.lines().any(|l| l.trim_start().starts_with("3 ")),
        "a third run: {shown}"
    );
    // The same clear is told once more, now that the run that goes on has begun and is the run that the hook meets. The telling that
    // makes no run makes no record: the record of the session after this one would name a run that no runner serves, with the number of
    // a process that lives, and the daemon reads such a record as "the runner of that run took its lock" (the watch of a run that is
    // starting, the wait of a start), so a start of that session that the resume's clean-up does not meet would be taken for a lost
    // runner.
    let told = world.agent(WORKER).events_of("hooked").len();
    world
        .agent(WORKER)
        .order(&json!({"op":"hook","event":"SessionStart","payload":{"source":"clear"}}))
        .expect("order");
    world
        .wait_event(WORKER, "hooked", told + 1)
        .expect("the hook was made");
    std::thread::sleep(Duration::from_secs(1));
    let stray = world
        .d
        .data
        .join("workers")
        .join("amber-quiet-heron_3")
        .join("runner.process");
    assert!(
        !stray.exists(),
        "a record of a runner that is not: {}",
        std::fs::read_to_string(&stray).unwrap_or_default()
    );
    // The worker goes on: it takes the next message in the conversation that it is in.
    step(
        &mut world,
        r#"I run 'ctxloom worker send amber-quiet-heron wake "write the docs"'"#,
    );
    world
        .wait_event(WORKER, "turn-ended", 1)
        .expect("the next message is answered");
}
