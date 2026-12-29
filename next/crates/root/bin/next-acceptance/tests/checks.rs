//! A check that cannot fail proves nothing. Each check below is given an answer that is right, which it accepts, and one that is
//! wrong, which it must refuse as a wrong answer, never as a missing daemon or a missing step.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: its files are the test's own"
)]

mod common;

use common::{fails_as_wrong, passes, received, start, world_with};
use next_acceptance::driver::Ran;
use next_acceptance::reasons::Why;
use next_acceptance::sentences::dispatch;
use next_acceptance::stand_in::AgentDir;
use next_acceptance::world::World;
use serde_json::{json, Value};

const WORKER: &str = "brisk-copper-moth";

#[test]
fn what_an_agent_received_is_counted_and_ordered() {
    let events = [
        (10, start(0)),
        (10, received("check the tests")),
        (10, received("check the tests")),
        (10, received("now the docs")),
    ];
    let mut world = world_with(WORKER, &events);
    let twice = r#"the agent of "brisk-copper-moth" received "check the tests" 2 times, and "now the docs" once after them"#;
    passes(&mut world, twice);
    // Wrong: the same words were sent once.
    let mut once = world_with(WORKER, &events[..2]);
    fails_as_wrong(&mut once, twice);
    // Wrong: the second message came before the first.
    let backwards = [
        (10, start(0)),
        (10, received("now the docs")),
        (10, received("check the tests")),
        (10, received("check the tests")),
    ];
    fails_as_wrong(&mut world_with(WORKER, &backwards), twice);
}

#[test]
fn each_exactly_once_refuses_a_repeat_and_a_loss() {
    let sentence = r#"the agent of "brisk-copper-moth" received "check the tests" and "now the docs", each exactly once"#;
    let right = [
        (10, start(0)),
        (10, received("check the tests")),
        (10, received("now the docs")),
    ];
    passes(&mut world_with(WORKER, &right), sentence);
    let repeated = [
        (10, start(0)),
        (10, received("check the tests")),
        (10, received("check the tests")),
        (10, received("now the docs")),
    ];
    fails_as_wrong(&mut world_with(WORKER, &repeated), sentence);
    let lost = [(10, start(0)), (10, received("check the tests"))];
    fails_as_wrong(&mut world_with(WORKER, &lost), sentence);
}

#[test]
fn the_order_of_urgency_is_the_order_the_agent_received_them_in() {
    let sentence =
        r#"its agent received "five", "four", "three", "one" and "two", in that order, each once"#;
    let order = ["five", "four", "three", "one", "two"];
    let right: Vec<(u32, Value)> = std::iter::once((10, start(0)))
        .chain(order.iter().map(|t| (10, received(t))))
        .collect();
    let mut world = world_with(WORKER, &right);
    world.cur = WORKER.into();
    passes(&mut world, sentence);
    let swapped = ["four", "five", "three", "one", "two"];
    let wrong: Vec<(u32, Value)> = std::iter::once((10, start(0)))
        .chain(swapped.iter().map(|t| (10, received(t))))
        .collect();
    let mut world = world_with(WORKER, &wrong);
    world.cur = WORKER.into();
    fails_as_wrong(&mut world, sentence);
}

#[test]
fn the_number_of_starts_is_the_number_of_agents_that_began() {
    let sentence = r#"the agent of "brisk-copper-moth" has been started 1 time"#;
    passes(&mut world_with(WORKER, &[(10, start(0))]), sentence);
    fails_as_wrong(
        &mut world_with(WORKER, &[(10, start(0)), (20, start(5))]),
        sentence,
    );
    fails_as_wrong(&mut world_with(WORKER, &[]), sentence);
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
    let mut world = world_with(WORKER, &right);
    world.cur = WORKER.into();
    passes(&mut world, sentence);
    // Wrong: the new run was given the old message again.
    let again = [
        (10, start(0)),
        (10, received("check the tests")),
        (20, start(9)),
        (20, received("check the tests")),
        (20, received("now the docs")),
    ];
    let mut world = world_with(WORKER, &again);
    world.cur = WORKER.into();
    fails_as_wrong(&mut world, sentence);
}

#[test]
fn an_agent_has_exited_only_when_its_process_is_gone() {
    let sentence = r#"the agent of "brisk-copper-moth" has exited"#;
    // A process that ended: a short-lived `true`, waited for.
    let mut gone = std::process::Command::new("true").spawn().expect("true");
    let dead = gone.id();
    gone.wait().expect("ended");
    passes(&mut world_with(WORKER, &[(dead, start(0))]), sentence);
    // This very test process runs: it has not exited.
    let alive = std::process::id();
    let mut world = world_with(WORKER, &[(alive, start(0))]);
    world.exit_wait = std::time::Duration::from_millis(50);
    fails_as_wrong(&mut world, sentence);
}

#[test]
fn what_a_command_said_is_looked_for_in_what_it_said() {
    let said = |out: &str| Ran {
        line: "ctxloom worker stop x".into(),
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
    let ended = |code, out: &str| Ran {
        line: "ctxloom worker stop x".into(),
        code: Some(code),
        stdout: out.into(),
        ..Ran::default()
    };
    let mut world = World::new();
    world.last = Some(ended(0, "stopped"));
    passes(&mut world, "the command succeeds");
    world.last = Some(ended(3, "no such worker"));
    fails_as_wrong(&mut world, "the command succeeds");
}

#[test]
fn a_command_that_ends_with_0_and_says_nothing_is_a_program_that_does_nothing() {
    let mut world = World::new();
    world.last = Some(Ran {
        line: "ctxloom worker stop x".into(),
        code: Some(0),
        ..Ran::default()
    });
    let failure = dispatch(&mut world, "the command succeeds").expect_err("it did nothing");
    assert_eq!(failure.why, Why::NoDaemon, "{failure}");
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
    let mut right = world_with(WORKER, &starts(&[0, 5_000, 15_000, 35_000]));
    right.cur = WORKER.into();
    passes(&mut right, sentence);
    // Wrong: the waits never grow.
    let mut flat = world_with(WORKER, &starts(&[0, 5_000, 10_000, 15_000]));
    flat.cur = WORKER.into();
    fails_as_wrong(&mut flat, sentence);
    // Wrong: one wait is longer than the longest.
    let mut long = world_with(WORKER, &starts(&[0, 5_000, 15_000, 515_000]));
    long.cur = WORKER.into();
    fails_as_wrong(&mut long, sentence);
}

#[test]
fn nothing_running_in_the_home_is_a_missing_daemon_not_a_wrong_answer() {
    let mut world = World::new();
    // The program is put out of reach: since `ctxloom-next` has its commands, `worker list` starts a daemon where it is found.
    world
        .d
        .set_program(std::path::PathBuf::from("/nonexistent/ctxloom-next"));
    let failure = dispatch(&mut world, r#"a ctxloom daemon that serves"#).expect_err("no daemon");
    assert!(
        matches!(failure.why, Why::NoDaemon | Why::NotBuilt),
        "{failure}"
    );
}

const FORGED: &str = r#"no message from "quiet-silver-fern" reaches their orchestrator"#;

/// A world with `amber-quiet-heron`, whose child `WORKER` claimed to be `quiet-silver-fern`, and what the orchestrator was given.
fn forged_world(given: &[&str]) -> World {
    let events: Vec<(u32, Value)> = std::iter::once((10, start(0)))
        .chain(given.iter().map(|text| (10, received(text))))
        .collect();
    let mut world = world_with("amber-quiet-heron", &events);
    world.workers.insert(
        WORKER.into(),
        next_acceptance::world::Worker {
            own: false,
            orchestrator: Some("amber-quiet-heron".into()),
            role: "developer".into(),
            terminal: None,
        },
    );
    world.forger = Some(WORKER.into());
    world
}

fn from(worker: &str, text: &str) -> String {
    format!(r#"<message id="m" from="{worker}" way="wake">{text}</message>"#)
}

#[test]
fn a_forged_sender_is_refused_only_when_the_channel_is_shown_to_work() {
    let proof = from(WORKER, "the channel works");
    // Right: the forged message came as the child's own, and the proof arrived.
    passes(&mut forged_world(&[&from(WORKER, "hello"), &proof]), FORGED);
    // Wrong: the forged message arrived as from the one it claimed.
    fails_as_wrong(
        &mut forged_world(&[&from("quiet-silver-fern", "hello"), &proof]),
        FORGED,
    );
    // Wrong: nobody's message arrives with a sender at all, so a forgery could not be told.
    fails_as_wrong(&mut forged_world(&["the channel works"]), FORGED);
    // Wrong: the proof carries another's name.
    fails_as_wrong(
        &mut forged_world(&[&from("quiet-silver-fern", "the channel works")]),
        FORGED,
    );
}

const ROLES: &str = r#"the roles "reviewer" and "developer", which differ in program, model, permissions and guidance, and "developer" is the default"#;
const AS_REVIEWER: &str =
    r#"its agent runs with the program, the model, the permissions and the guidance of "reviewer""#;

fn role_world(program: &str, model: &str, permissions: Value, guidance: &str) -> World {
    let begun = json!({"ev":"start","args":["-p","--model",model],"at":0,
        "env":{"STAND_IN_PROGRAM":program},"home_settings":{"permissions":permissions}});
    let mut world = world_with(
        WORKER,
        &[(10, begun), (10, json!({"ev":"guidance","text":guidance}))],
    );
    passes(&mut world, ROLES);
    world.cur = WORKER.into();
    world
}

#[test]
fn a_worker_runs_as_its_role_only_when_program_model_permissions_and_guidance_are_its() {
    let allow = |tool: &str| json!({"allow": [tool]});
    let guidance = "guidance of the role reviewer";
    passes(
        &mut role_world("reviewer", "model-of-reviewer", allow("Read"), guidance),
        AS_REVIEWER,
    );
    // Wrong: each of the three that a role of `agents:` can differ in, one at a time, is the default role's. The program is `claude` for
    // every such role (its `command` is refused), so the roles are not told apart by it.
    let wrongs = [
        role_world("reviewer", "model-of-developer", allow("Read"), guidance),
        role_world("reviewer", "model-of-reviewer", allow("Bash"), guidance),
        role_world(
            "reviewer",
            "model-of-reviewer",
            allow("Read"),
            "guidance of the role developer",
        ),
    ];
    for mut world in wrongs {
        fails_as_wrong(&mut world, AS_REVIEWER);
    }
}

#[test]
fn an_agent_that_never_started_is_not_one_that_is_not_running() {
    let mut world = World::new();
    fails_as_wrong(&mut world, r#"no agent of "brisk-copper-moth" is running"#);
    fails_as_wrong(
        &mut world,
        r#"no new agent of "brisk-copper-moth" was started"#,
    );
    passes(&mut world, r#"no agent of "brisk-copper-moth" was started"#);
    let mut one = world_with(WORKER, &[(10, start(0))]);
    passes(
        &mut one,
        r#"no new agent of "brisk-copper-moth" was started"#,
    );
    let mut two = world_with(WORKER, &[(10, start(0)), (20, start(5))]);
    fails_as_wrong(
        &mut two,
        r#"no new agent of "brisk-copper-moth" was started"#,
    );
}

/// T2. "The agent and every command it started have exited" looks at the commands too: one that still runs is a wrong answer, and an
/// agent that was never started is no answer at all, unless its start was held and stopped before it.
#[test]
fn every_command_the_agent_started_is_looked_at_and_an_agent_never_started_is_not_one_that_exited()
{
    const SENTENCE: &str =
        r#"the agent of "brisk-copper-moth" and every command it started have exited"#;
    let gone = {
        let mut child = std::process::Command::new("true")
            .spawn()
            .expect("a process");
        let pid = child.id();
        child.wait().expect("ended");
        pid
    };
    let command =
        |pid: u32| json!({"ev":"command-started","name":"command-1","command_pid":pid,"tool":true});
    // The agent is gone and so is its command.
    let mut right = world_with(WORKER, &[(gone, start(0)), (gone, command(gone))]);
    passes(&mut right, SENTENCE);
    // The agent is gone and its command runs (this very process stands for it).
    let mut wrong = world_with(
        WORKER,
        &[(gone, start(0)), (gone, command(std::process::id()))],
    );
    wrong.exit_wait = std::time::Duration::from_millis(50);
    fails_as_wrong(&mut wrong, SENTENCE);
    // No agent was started, and nothing held its start.
    let mut none = World::new();
    fails_as_wrong(&mut none, SENTENCE);
}

/// T4. "Exactly once" waits for a repeat that is on its way: a second copy that comes a moment after the first is a wrong answer.
#[test]
fn a_message_that_comes_twice_a_moment_apart_is_not_received_exactly_once() {
    const SENTENCE: &str =
        r#"the agent of "brisk-copper-moth" received "now the docs" exactly once"#;
    let mut once = world_with(WORKER, &[(7, start(0)), (7, received("now the docs"))]);
    passes(&mut once, SENTENCE);
    let mut twice = world_with(WORKER, &[(7, start(0)), (7, received("now the docs"))]);
    let dir = AgentDir::of(&twice.d.test, WORKER);
    let late = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        dir.event(7, received("now the docs"));
    });
    fails_as_wrong(&mut twice, SENTENCE);
    late.join().expect("the late one was written");
}
