//! A check that cannot fail proves nothing. Each check below is given an answer that is right, which it accepts, and one that is
//! wrong, which it must refuse as a wrong answer, never as a missing daemon or a missing step.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: its files are the test's own"
)]

use next_acceptance::driver::Ran;
use next_acceptance::reasons::Why;
use next_acceptance::sentences::dispatch;
use next_acceptance::stand_in::AgentDir;
use next_acceptance::world::World;
use serde_json::{json, Value};

/// A world in which the agent of `seat` has said `events`, each as of the process `pid`.
fn world_with(seat: &str, events: &[(u32, Value)]) -> World {
    let world = World::new();
    let dir = AgentDir::of(&world.d.test, seat);
    dir.create().expect("folder");
    for (pid, event) in events {
        dir.event(*pid, event.clone());
    }
    world
}

fn start(at: u64) -> Value {
    json!({"ev":"start","args":["-p","--session-id","S1"],"at":at,"session":"S1"})
}

fn received(text: &str) -> Value {
    json!({"ev":"received","text":text})
}

#[track_caller]
fn passes(world: &mut World, sentence: &str) {
    if let Err(failure) = dispatch(world, sentence) {
        panic!("a right answer was refused: {sentence}: {failure}");
    }
}

#[track_caller]
fn fails_as_wrong(world: &mut World, sentence: &str) {
    match dispatch(world, sentence) {
        Ok(()) => panic!("a wrong answer was accepted: {sentence}"),
        Err(failure) => assert_eq!(
            failure.why,
            Why::Wrong,
            "refused, but not as a wrong answer: {failure}"
        ),
    }
}

const SEAT: &str = "brisk-copper-moth";

#[test]
fn what_an_agent_received_is_counted_and_ordered() {
    let events = [
        (10, start(0)),
        (10, received("check the tests")),
        (10, received("check the tests")),
        (10, received("now the docs")),
    ];
    let mut world = world_with(SEAT, &events);
    let twice = r#"the agent of "brisk-copper-moth" received "check the tests" 2 times, and "now the docs" once after them"#;
    passes(&mut world, twice);
    // Wrong: the same words were sent once.
    let mut once = world_with(SEAT, &events[..2]);
    fails_as_wrong(&mut once, twice);
    // Wrong: the second message came before the first.
    let backwards = [
        (10, start(0)),
        (10, received("now the docs")),
        (10, received("check the tests")),
        (10, received("check the tests")),
    ];
    fails_as_wrong(&mut world_with(SEAT, &backwards), twice);
}

#[test]
fn each_exactly_once_refuses_a_repeat_and_a_loss() {
    let sentence = r#"the agent of "brisk-copper-moth" received "check the tests" and "now the docs", each exactly once"#;
    let right = [
        (10, start(0)),
        (10, received("check the tests")),
        (10, received("now the docs")),
    ];
    passes(&mut world_with(SEAT, &right), sentence);
    let repeated = [
        (10, start(0)),
        (10, received("check the tests")),
        (10, received("check the tests")),
        (10, received("now the docs")),
    ];
    fails_as_wrong(&mut world_with(SEAT, &repeated), sentence);
    let lost = [(10, start(0)), (10, received("check the tests"))];
    fails_as_wrong(&mut world_with(SEAT, &lost), sentence);
}

#[test]
fn the_order_of_urgency_is_the_order_the_agent_received_them_in() {
    let sentence =
        r#"its agent received "five", "four", "three", "one" and "two", in that order, each once"#;
    let order = ["five", "four", "three", "one", "two"];
    let right: Vec<(u32, Value)> = std::iter::once((10, start(0)))
        .chain(order.iter().map(|t| (10, received(t))))
        .collect();
    let mut world = world_with(SEAT, &right);
    world.cur = SEAT.into();
    passes(&mut world, sentence);
    let swapped = ["four", "five", "three", "one", "two"];
    let wrong: Vec<(u32, Value)> = std::iter::once((10, start(0)))
        .chain(swapped.iter().map(|t| (10, received(t))))
        .collect();
    let mut world = world_with(SEAT, &wrong);
    world.cur = SEAT.into();
    fails_as_wrong(&mut world, sentence);
}

#[test]
fn the_number_of_starts_is_the_number_of_agents_that_began() {
    let sentence = r#"the agent of "brisk-copper-moth" has been started 1 time"#;
    passes(&mut world_with(SEAT, &[(10, start(0))]), sentence);
    fails_as_wrong(
        &mut world_with(SEAT, &[(10, start(0)), (20, start(5))]),
        sentence,
    );
    fails_as_wrong(&mut world_with(SEAT, &[]), sentence);
}

#[test]
fn what_the_next_run_was_given_is_told_from_the_next_run_alone() {
    let sentence = r#"the agent of the new run received "now the docs" once, and nothing else"#;
    let right = [
        (10, start(0)),
        (10, received("check the tests")),
        (20, start(9)),
        (20, received("now the docs")),
    ];
    let mut world = world_with(SEAT, &right);
    world.cur = SEAT.into();
    passes(&mut world, sentence);
    // Wrong: the new run was given the old message again.
    let again = [
        (10, start(0)),
        (10, received("check the tests")),
        (20, start(9)),
        (20, received("check the tests")),
        (20, received("now the docs")),
    ];
    let mut world = world_with(SEAT, &again);
    world.cur = SEAT.into();
    fails_as_wrong(&mut world, sentence);
}

#[test]
fn an_agent_has_exited_only_when_its_process_is_gone() {
    let sentence = r#"the agent of "brisk-copper-moth" has exited"#;
    // A process that ended: a short-lived `true`, waited for.
    let mut gone = std::process::Command::new("true").spawn().expect("true");
    let dead = gone.id();
    gone.wait().expect("ended");
    passes(&mut world_with(SEAT, &[(dead, start(0))]), sentence);
    // This very test process runs: it has not exited.
    let alive = std::process::id();
    let mut world = world_with(SEAT, &[(alive, start(0))]);
    world.exit_wait = std::time::Duration::from_millis(50);
    fails_as_wrong(&mut world, sentence);
}

#[test]
fn what_a_command_said_is_looked_for_in_what_it_said() {
    let said = |out: &str| Ran {
        line: "ctxloom seat stop x".into(),
        code: Some(0),
        stdout: out.into(),
        ..Ran::default()
    };
    let mut world = World::new();
    world.last = Some(said("no run of it to stop"));
    passes(&mut world, r#"the output contains "no run of it to stop""#);
    world.last = Some(said("stopped"));
    fails_as_wrong(&mut world, r#"the output contains "no run of it to stop""#);
}

#[test]
fn a_command_that_failed_does_not_succeed() {
    let ended = |code| Ran {
        line: "ctxloom seat stop x".into(),
        code: Some(code),
        ..Ran::default()
    };
    let mut world = World::new();
    world.last = Some(ended(0));
    passes(&mut world, "the command succeeds");
    world.last = Some(ended(3));
    fails_as_wrong(&mut world, "the command succeeds");
}

#[test]
fn a_command_that_printed_nothing_is_a_command_the_program_does_not_have() {
    let mut world = World::new();
    world.last = Some(Ran {
        line: "ctxloom config show".into(),
        code: Some(0),
        ..Ran::default()
    });
    let failure =
        dispatch(&mut world, r#"the output contains "5 minutes""#).expect_err("nothing was said");
    assert_eq!(failure.why, Why::NotBuilt);
}

#[test]
fn the_waits_of_a_crashing_child_must_grow_and_stay_under_the_longest() {
    let sentence = "the third wait was longer than the first, and none was longer than 3 minutes";
    let starts = |ats: &[u64]| -> Vec<(u32, Value)> {
        ats.iter()
            .enumerate()
            .map(|(i, at)| (10 + u32::try_from(i).unwrap_or(0), start(*at)))
            .collect()
    };
    let mut right = world_with(SEAT, &starts(&[0, 5_000, 15_000, 35_000]));
    right.cur = SEAT.into();
    passes(&mut right, sentence);
    // Wrong: the waits never grow.
    let mut flat = world_with(SEAT, &starts(&[0, 5_000, 10_000, 15_000]));
    flat.cur = SEAT.into();
    fails_as_wrong(&mut flat, sentence);
    // Wrong: one wait is longer than the longest.
    let mut long = world_with(SEAT, &starts(&[0, 5_000, 15_000, 515_000]));
    long.cur = SEAT.into();
    fails_as_wrong(&mut long, sentence);
}

#[test]
fn nothing_running_in_the_home_is_a_missing_daemon_not_a_wrong_answer() {
    let mut world = World::new();
    let failure = dispatch(&mut world, r#"a ctxloom daemon that serves"#).expect_err("no daemon");
    assert!(
        matches!(failure.why, Why::NoDaemon | Why::NotBuilt),
        "{failure}"
    );
}
