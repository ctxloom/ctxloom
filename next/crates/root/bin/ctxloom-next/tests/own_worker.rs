//! A person's own worker at the terminal, on the new core (sessions, runs and workers as aggregates; no bus): the real program on a
//! pseudo-terminal, the real daemon, and the stand-in agent. The stand-in of a worker is told by the worker's first session, as a
//! child's is (`NAME_1`).
//!
//! The first three are the owner's scenarios of 30 December: her terminal closed in a turn and the worker resumed; a clear from another
//! window; a start that is refused.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it reads the files of its own home"
)]

use next_acceptance::world::World;
use serde_json::{json, Value};

const WORKER: &str = "amber-quiet-heron";
/// The name the stand-in agent of the worker's first session is told by.
const PLACE: &str = "amber-quiet-heron_1";
/// The name that the stand-in agent of its second session is told by: a clear begins a session.
const NEXT: &str = "amber-quiet-heron_2";

/// A world with one role, one worker name, and a stand-in agent that holds its turn.
fn world() -> World {
    let mut world = World::new();
    world.role("developer");
    world.name_worker(WORKER);
    world.plan(PLACE)["held"] = json!(true);
    world.flush_plan(PLACE).expect("planned");
    world
}

/// The pid of the stand-in agent of the last life of `place`.
fn agent_pid(world: &World, place: &str) -> u32 {
    world
        .runs_of(place)
        .last()
        .map(|r| u32::try_from(r.pid).expect("a pid"))
        .expect("the agent started")
}

/// The first line that a stand-in `start` event gives of how it was started: the arguments.
fn args_of(start: &Value) -> Vec<String> {
    start["args"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn resumes(start: &Value) -> Option<String> {
    let args = args_of(start);
    args.iter()
        .position(|a| a == "--resume")
        .and_then(|i| args.get(i + 1).cloned())
}

#[test]
fn a_terminal_closed_in_a_turn_is_a_stop_and_the_resume_brings_the_conversation_back() {
    let mut world = world();
    let mut terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 1)
        .expect("the agent is up");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    let first = agent_pid(&world, PLACE);
    terminal.hang_up();
    assert!(
        world
            .d
            .wait_gone(first, next_acceptance::agent_handle::deadline()),
        "the agent of a closed terminal is left running"
    );
    // Another window: the resume goes on in the same conversation, and the agent waits for a word.
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let starts = world.agent(PLACE).events_of("start");
    assert_eq!(starts.len(), 2, "two lives of the agent");
    assert_eq!(
        resumes(&starts[1]),
        starts[0]["session"].as_str().map(str::to_owned),
        "the resume goes on in the conversation of the first life"
    );
    assert_eq!(
        world.agent(PLACE).events_of("turn-begun").len(),
        1,
        "the resumed agent waits for a word: nothing is given again"
    );
}

#[test]
fn a_clear_from_another_window_waits_for_the_turn_then_ends_the_program_and_the_resume_starts_empty(
) {
    let mut world = world();
    let terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 1)
        .expect("the agent is up");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    let first = agent_pid(&world, PLACE);
    world
        .start_cmd(&format!("ctxloom worker clear {WORKER}"))
        .expect("started");
    // The turn is not cut: the program is still there until its turn has ended.
    assert!(
        world.d.is_alive(first),
        "a clear that does not wait for the turn cut it"
    );
    let agent = world.agent(PLACE);
    agent.write("done").expect("written");
    agent.end_turn().expect("ended");
    assert!(
        world
            .d
            .wait_gone(first, next_acceptance::agent_handle::deadline()),
        "the program is not ended after its turn"
    );
    world.wait_last_started_ended(next_acceptance::agent_handle::deadline());
    // Her terminal is at the shell: the command ended with the program, and nothing starts by itself.
    assert!(
        terminal.peek().is_some()
            || world.d.wait_gone(
                terminal.child.id(),
                next_acceptance::agent_handle::deadline()
            ),
        "her terminal's command did not end with the program"
    );
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "no second start"
    );
    // The resume begins with an empty conversation: a clear is a session of its own, told to the stand-in by its own name.
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(NEXT, "ready", 1)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let starts = world.agent(NEXT).events_of("start");
    assert_eq!(starts.len(), 1);
    assert_eq!(
        resumes(&starts[0]),
        None,
        "a cleared worker resumes in no conversation: {:?}",
        args_of(&starts[0])
    );
    assert!(
        world.agent(NEXT).events_of("received").is_empty(),
        "nothing of the first conversation is given again"
    );
}

#[test]
fn a_run_whose_start_is_refused_leaves_the_worker_in_the_list_resting_and_says_why() {
    let mut world = World::new();
    // A role whose prompts are off is refused on the host unless the setting lets it.
    world.role("free").prompts_off = true;
    world.name_worker(WORKER);
    let terminal = world
        .d
        .terminal(&["run".into(), "free".into()])
        .expect("a terminal");
    let pid = terminal.child.id();
    assert!(
        world
            .d
            .wait_gone(pid, next_acceptance::agent_handle::deadline()),
        "a refused run does not end"
    );
    let ran = terminal.peek().expect("it ended");
    assert_eq!(ran.code, Some(1), "{}", ran.said());
    assert!(
        ran.said().contains("prompts"),
        "it does not say why: {}",
        ran.said()
    );
    let row = world.worker_row(WORKER).expect("the worker is in the list");
    assert!(
        !row.state.contains("working") && !row.state.contains("starting"),
        "a worker whose start was refused rests: {row:?}"
    );
    assert!(
        world.agent(PLACE).events_of("start").is_empty(),
        "no agent was started"
    );
}
