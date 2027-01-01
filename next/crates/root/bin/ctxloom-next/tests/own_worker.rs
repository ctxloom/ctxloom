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
/// The name the stand-in agent of the worker is told by: the worker's own.
const PLACE: &str = WORKER;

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
    // The agent is gone before the run's end is on record. Her command ends after it has told the daemon, and a resume that comes
    // sooner finds the worker in use: the daemon knows of no end yet, and refuses it at once, as it does a worker that runs.
    assert!(
        world.d.wait_gone(
            terminal.child.id(),
            next_acceptance::agent_handle::deadline()
        ),
        "her command of the closed terminal did not end"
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
    // The command returns when the clear is on record, and not when the program has ended.
    world
        .cmd(&format!("ctxloom worker clear {WORKER}"))
        .expect("asked");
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
    her_command_is_over(&world, &mut terminal);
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
    // The resume begins with an empty conversation.
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let starts = world.agent(PLACE).events_of("start");
    assert_eq!(starts.len(), 2);
    assert_eq!(
        resumes(&starts[1]),
        None,
        "a cleared worker resumes in no conversation: {:?}",
        args_of(&starts[1])
    );
    assert_eq!(
        world.agent(PLACE).events_of("turn-begun").len(),
        1,
        "nothing of the first conversation is given again"
    );
}

/// A message waits behind a turn when the clear is asked, and the person is answered: the message is in the new conversation, once, and
/// the old one does not take it when its turn ends.
#[test]
fn a_message_that_waits_behind_a_turn_when_a_clear_is_asked_is_given_once_and_only_to_the_new_conversation(
) {
    let mut world = world();
    let (mut terminal, _agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    let first = agent_pid(&world, PLACE);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"words that wait behind the turn\""
        ))
        .expect("sent");
    world
        .cmd(&format!("ctxloom worker clear {WORKER}"))
        .expect("asked");
    let agent = world.agent(PLACE);
    agent.write("done").expect("written");
    agent.end_turn().expect("ended");
    assert!(
        world
            .d
            .wait_gone(first, next_acceptance::agent_handle::deadline()),
        "the program is not ended after its turn"
    );
    her_command_is_over(&world, &mut terminal);
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    world
        .wait_event(PLACE, "turn-begun", 2)
        .unwrap_or_else(|e| {
            panic!(
                "{e:?}; the message is not given to the new conversation: {}",
                second.screen()
            )
        });
    let wait_given = |world: &World| {
        world
            .agent(PLACE)
            .events_of("received")
            .iter()
            .filter_map(|e| e["text"].as_str().map(str::to_owned))
            .filter(|t| t.contains("words that wait behind the turn"))
            .count()
    };
    assert!(
        world
            .agent(PLACE)
            .events_of("received")
            .iter()
            .filter(|e| e["text"]
                .as_str()
                .is_some_and(|t| t.contains("words that wait behind the turn")))
            .all(|e| e["pid"].as_u64() != Some(u64::from(first))),
        "the old conversation took the message"
    );
    assert_eq!(wait_given(&world), 1, "once, to one conversation only");
    let starts = world.agent(PLACE).events_of("start");
    assert_eq!(
        resumes(&starts[1]),
        None,
        "the new conversation is a new one: {:?}",
        args_of(&starts[1])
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
    let ran = terminal
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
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

/// The guidance that the stand-in was given by its system prompt, one text for each of its starts, in order.
fn guidance_of(world: &World) -> Vec<String> {
    world
        .agent(PLACE)
        .events_of("guidance")
        .iter()
        .map(|e| e["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn the_whole_guidance_of_the_role_is_in_the_system_prompt_at_the_first_start_and_at_every_resume_and_none_twice(
) {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let mut terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 1)
        .expect("the agent is up");
    let first = agent_pid(&world, PLACE);
    terminal.hang_up();
    assert!(world
        .d
        .wait_gone(first, next_acceptance::agent_handle::deadline()));
    // Her command is over, and the worker with it: a worker whose command still runs is in use.
    assert!(world.d.wait_gone(
        terminal.child.id(),
        next_acceptance::agent_handle::deadline()
    ));
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let given = guidance_of(&world);
    assert_eq!(given.len(), 2, "the system prompt of each start: {given:?}");
    for text in &given {
        assert_eq!(
            text.matches("Always say what you ran.").count(),
            1,
            "each start has the guidance once and whole: {text:?}"
        );
    }
    // Nothing was handed to the agent as a message: the guidance is in the system prompt alone.
    assert!(
        !world
            .agent(PLACE)
            .events_of("received")
            .iter()
            .any(|e| e["text"]
                .as_str()
                .is_some_and(|t| t.contains("Always say what you ran."))),
        "the guidance came as a message too"
    );
}

#[test]
fn a_clear_that_she_types_keeps_the_system_prompt_and_nothing_is_given_again() {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let mut terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 1)
        .expect("the agent is up");
    terminal.type_line("/clear").expect("typed");
    world
        .wait_event(PLACE, "cleared", 1)
        .expect("the program cleared its conversation");
    // The run that goes on has begun, and has had its guidance judged: what it lacks would have been given by now.
    shown_with(&mut world, &["cleared", "  2  "]);
    world.settle();
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "a typed clear is the same process"
    );
    let given = guidance_of(&world);
    assert_eq!(given.len(), 1, "the system prompt is given once");
    assert!(
        given[0].contains("Always say what you ran."),
        "the system prompt lacks the role's guidance: {given:?}"
    );
    assert!(
        world.agent(PLACE).events_of("received").is_empty(),
        "nothing is handed over after the typed clear"
    );
}

/// What `worker show` says of the worker, once it says `wanted`: the list follows the runs over the connection, so it is waited for.
fn shown_with(world: &mut World, wanted: &[&str]) -> String {
    let began = std::time::Instant::now();
    loop {
        world
            .cmd(&format!("ctxloom worker show {WORKER}"))
            .expect("shown");
        let said = world.said().expect("it said").said();
        if wanted.iter().all(|w| said.contains(w)) {
            return said;
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "`worker show` never said {wanted:?}: {said}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn a_clear_that_she_types_ends_the_run_as_cleared_and_the_next_one_goes_on_in_the_same_process() {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    terminal.type_line("/clear").expect("typed");
    world
        .wait_event(PLACE, "cleared", 1)
        .expect("the program cleared its conversation");
    let said = shown_with(&mut world, &["cleared", "  2  "]);
    assert!(
        said.contains("cleared"),
        "the run before is not said to be cleared: {said}"
    );
    assert!(world.d.is_alive(agent), "the agent was ended by the clear");
    assert!(world.d.is_alive(terminal.child.id()), "her command ended");
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "a second process"
    );
}

#[test]
fn a_clear_typed_twice_in_a_row_goes_on_in_the_third_session_in_the_same_process() {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    terminal.type_line("/clear").expect("typed");
    world.wait_event(PLACE, "cleared", 1).expect("cleared");
    shown_with(&mut world, &["cleared", "  2  "]);
    terminal.type_line("/clear").expect("typed");
    world
        .wait_event(PLACE, "cleared", 2)
        .expect("cleared again");
    let said = shown_with(&mut world, &["  3  "]);
    assert_eq!(said.matches("cleared").count(), 2, "{said}");
    assert!(world.d.is_alive(agent), "the agent was ended by a clear");
    assert_eq!(world.agent(PLACE).events_of("start").len(), 1);
}

#[test]
fn a_message_after_a_typed_clear_is_given_once_to_the_agent_that_is_there() {
    let mut world = world();
    let (mut terminal, _agent) = running(&mut world);
    terminal.type_line("/clear").expect("typed");
    world.wait_event(PLACE, "cleared", 1).expect("cleared");
    shown_with(&mut world, &["cleared", "  2  "]);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"after the clear\""
        ))
        .expect("sent");
    world
        .wait_event(PLACE, "turn-begun", 1)
        .unwrap_or_else(|e| panic!("{e:?}; her terminal: {}", terminal.screen()));
    // The agent's turn is the new run's: the list says that the worker works.
    let began = std::time::Instant::now();
    while world.worker_row(WORKER).expect("listed").kind != "working" {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the turn after a typed clear is not the new run's: {:?}",
            world.worker_row(WORKER)
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let received: Vec<String> = world
        .agent(PLACE)
        .events_of("received")
        .iter()
        .filter_map(|e| e["text"].as_str().map(str::to_owned))
        .filter(|t| t.contains("after the clear"))
        .collect();
    assert_eq!(received.len(), 1, "{received:?}");
    assert_eq!(world.agent(PLACE).events_of("start").len(), 1);
}

#[test]
fn a_resume_after_a_typed_clear_goes_on_in_the_conversation_that_the_clear_began() {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    terminal.type_line("/clear").expect("typed");
    world.wait_event(PLACE, "cleared", 1).expect("cleared");
    shown_with(&mut world, &["cleared", "  2  "]);
    let new_conversation = world.agent(PLACE).events_of("cleared")[0]["session"]
        .as_str()
        .map(str::to_owned)
        .expect("the program's new conversation");
    // The program writes a conversation's file with its first turn: until then there is nothing to resume.
    world
        .cmd(&format!("ctxloom worker send {WORKER} wake \"first word\""))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("a turn");
    terminal.hang_up();
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    her_command_is_over(&world, &mut terminal);
    // The agent is gone, but the daemon has not heard of the end until its runner has settled: a resume before that is refused, since the
    // worker is in use (WORKER-RESUME-001), which is what it is. The resume comes when the list says that the worker is stopped.
    waits_for_the_list_to_say_stopped(&mut world);
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let starts = world.agent(PLACE).events_of("start");
    assert_eq!(
        resumes(&starts[1]),
        Some(new_conversation),
        "the resume goes on in the conversation that the clear began; the resume showed: {}",
        second.screen()
    );
}

/// Her command is signalled alone, while the run that goes on is being made (its start is held where the run before is on record as
/// cleared): the program is not hung up with it, so that only the runner can end it.
fn signalled_while_the_run_that_goes_on_is_made(signal: i32, code: i32) {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    world.d.moments.hold("runner-cleared").expect("held");
    terminal.type_line("/clear").expect("typed");
    world
        .d
        .wait_held("runner-cleared", 1)
        .expect("the run that goes on is being made");
    World::signal(&[terminal.child.id()], signal);
    // The signal is heard before the hold is let go: nothing of it can be waited for but its own count.
    world.settle();
    world.d.moments.release("runner-cleared").expect("released");
    assert!(
        world.d.wait_gone(
            terminal.child.id(),
            next_acceptance::agent_handle::deadline()
        ),
        "her command did not end"
    );
    // No command returns while the program that it holds is alive: nobody but the command may be what ended it.
    assert!(
        !world.d.is_alive(agent),
        "her command ended and the agent was still running"
    );
    let ran = terminal
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_eq!(ran.code, Some(code), "{}", ran.said());
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
}

#[test]
fn a_terminate_to_her_command_while_the_run_after_a_clear_is_made_ends_the_agent_and_the_resume_goes_on(
) {
    signalled_while_the_run_that_goes_on_is_made(libc::SIGTERM, 128 + libc::SIGTERM);
}

#[test]
fn a_hang_up_of_her_command_alone_while_the_run_after_a_clear_is_made_ends_the_agent_and_the_resume_goes_on(
) {
    signalled_while_the_run_that_goes_on_is_made(libc::SIGHUP, 128 + libc::SIGHUP);
}

#[test]
fn a_daemon_killed_after_the_clear_is_on_record_goes_on_with_the_run_that_the_runner_begins() {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    idle(&mut world);
    world.d.moments.hold("runner-cleared").expect("held");
    terminal.type_line("/clear").expect("typed");
    world
        .d
        .wait_held("runner-cleared", 1)
        .expect("the clear is on record");
    kill_the_daemon(&mut world);
    world.d.moments.release("runner-cleared").expect("released");
    // A command starts the daemon again; what the runner recorded while none served reaches it.
    shown_with(&mut world, &["cleared", "  2  "]);
    idle(&mut world);
    assert!(world.d.is_alive(agent), "the agent went with the daemon");
    assert!(world.d.is_alive(terminal.child.id()), "her command ended");
    assert_eq!(world.agent(PLACE).events_of("start").len(), 1);
}

// A typed clear is on record in the run before and the run that goes on has not begun, and the command is killed: the run that goes on
// is a run whose runner is lost, the worker rests empty, and a resume starts it.
#[test]
fn a_command_killed_after_the_clear_is_on_record_leaves_a_worker_that_resumes_and_starts_empty() {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    idle(&mut world);
    world.d.moments.hold("runner-cleared").expect("held");
    terminal.type_line("/clear").expect("typed");
    world
        .d
        .wait_held("runner-cleared", 1)
        .expect("the clear is on record");
    World::signal(&[terminal.child.id()], libc::SIGKILL);
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the daemon's settler did not end the agent of a command that was killed"
    );
    waits_for_the_list_to_say_stopped(&mut world);
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let starts = world.agent(PLACE).events_of("start");
    assert_eq!(
        resumes(&starts[1]),
        None,
        "the conversation that she cleared is back: {:?}",
        args_of(&starts[1])
    );
}

/// A worker of hers at a terminal, its agent up and in no turn: the terminal and the agent's pid.
fn running(world: &mut World) -> (next_acceptance::driver::Terminal, u32) {
    let terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 1)
        .expect("the agent is up");
    let pid = agent_pid(world, PLACE);
    (terminal, pid)
}

/// Waits until the list says that the worker's run is begun and idle: the daemon has the run's start, and its runner's loss is looked for.
fn idle(world: &mut World) {
    let began = std::time::Instant::now();
    loop {
        let row = world.worker_row(WORKER).expect("the worker is listed");
        if row.kind == "idle" {
            return;
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the worker is not idle: {row:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn the_list_shows_how_long_her_worker_has_been_in_its_state() {
    let mut world = world();
    let (_terminal, _agent) = running(&mut world);
    idle(&mut world);
    world.cmd("ctxloom worker list").expect("listed");
    let said = world.said().expect("it said").said();
    assert!(
        said.lines()
            .any(|l| l.contains(WORKER) && l.contains("idle") && l.contains("<1 min")),
        "the row has no age: {said}"
    );
}

#[test]
fn ctrl_c_is_the_programs_and_does_not_end_her_command() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    World::signal(&[terminal.child.id()], libc::SIGINT);
    // The command still serves her worker: a message that is sent after the signal reaches the program, which only a runner that lives
    // can do.
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"after the signal\""
        ))
        .expect("sent");
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("her command ended with Ctrl-C and nothing was handed over");
    assert!(
        world.d.is_alive(terminal.child.id()),
        "Ctrl-C ended her command"
    );
    assert!(world.d.is_alive(agent), "Ctrl-C ended the program");
}

#[test]
fn a_terminate_to_her_command_is_a_stop_with_the_code_of_the_signal_and_a_line_to_resume() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    World::signal(&[terminal.child.id()], libc::SIGTERM);
    assert!(world.d.wait_gone(
        terminal.child.id(),
        next_acceptance::agent_handle::deadline()
    ));
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    let ran = terminal
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_eq!(ran.code, Some(128 + libc::SIGTERM), "{}", ran.said());
    assert!(
        ran.said()
            .contains("ctxloom worker resume amber-quiet-heron"),
        "{}",
        ran.said()
    );
}

#[test]
fn a_second_terminal_is_refused_at_once_saying_since_when_and_where_the_worker_runs_and_how_to_follow_it(
) {
    let mut world = world();
    let (_first, _agent) = running(&mut world);
    idle(&mut world);
    let asked = std::time::Instant::now();
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    assert!(world
        .d
        .wait_gone(second.child.id(), next_acceptance::agent_handle::deadline()));
    // The grace of a run that is known to be ending is three seconds; a worker that is plainly in use is not waited for at all.
    assert!(
        asked.elapsed() < std::time::Duration::from_secs(2),
        "the refusal was waited for: {:?}",
        asked.elapsed()
    );
    let ran = second
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_eq!(ran.code, Some(1), "{}", ran.said());
    let said = ran.said();
    assert!(said.contains("in use since"), "no since: {said}");
    assert!(said.contains("this machine"), "no place: {said}");
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "no second agent"
    );
}

#[test]
fn an_agent_that_is_killed_leaves_a_worker_that_rests_and_that_she_resumes() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    World::signal(&[agent], libc::SIGKILL);
    assert!(world.d.wait_gone(
        terminal.child.id(),
        next_acceptance::agent_handle::deadline()
    ));
    let ran = terminal
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_eq!(ran.code, Some(128 + libc::SIGKILL), "{}", ran.said());
    assert!(ran.said().contains("worker resume"), "{}", ran.said());
    waits_for_the_list_to_say_stopped(&mut world);
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
}

#[test]
fn a_killed_command_leaves_no_agent_behind_and_the_worker_rests() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    World::signal(&[terminal.child.id()], libc::SIGKILL);
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the daemon's settler did not end the agent of a command that was killed"
    );
    waits_for_the_list_to_say_stopped(&mut world);
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world.wait_event(PLACE, "ready", 2).unwrap_or_else(|e| {
        panic!(
            "{e:?}; the resume showed: {}; the daemon: {}",
            second.screen(),
            std::fs::read_to_string(world.d.data.join("supervisor/daemon.log"))
                .unwrap_or_default()
                .lines()
                .rev()
                .take(15)
                .collect::<Vec<_>>()
                .join("\n")
        )
    });
}

#[test]
fn a_resume_whose_directory_is_gone_is_refused_and_names_it() {
    let mut world = world();
    world.d.ensure_project();
    let (work, elsewhere) = (world.d.project.join("work"), world.d.project.join("else"));
    std::fs::create_dir_all(&work).expect("made");
    std::fs::create_dir_all(&elsewhere).expect("made");
    world.d.works_in = Some(work.clone());
    let (mut terminal, agent) = running(&mut world);
    terminal.hang_up();
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    std::fs::remove_dir_all(&work).expect("removed");
    // She resumes from another directory: the worker works in its own, and that is gone.
    world.d.works_in = Some(elsewhere);
    let resume = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    assert!(world
        .d
        .wait_gone(resume.child.id(), next_acceptance::agent_handle::deadline()));
    let ran = resume
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_eq!(ran.code, Some(1), "{}", ran.said());
    assert!(
        ran.said().contains(&work.display().to_string())
            && ran.said().contains("worker-cli-directory-gone"),
        "{}",
        ran.said()
    );
}

#[test]
fn a_session_after_a_clear_from_outside_is_given_the_whole_guidance_once() {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    world
        .cmd(&format!("ctxloom worker clear {WORKER}"))
        .expect("cleared");
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    // The agent is gone before her command has told the daemon the run's end; a resume that comes sooner finds the worker in use, as the
    // test below forces. So it waits for her command to end.
    assert!(
        world.d.wait_gone(
            terminal.child.id(),
            next_acceptance::agent_handle::deadline()
        ),
        "her command of the cleared run did not end"
    );
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let given = guidance_of(&world);
    assert_eq!(given.len(), 2, "{given:?}");
    for text in &given {
        assert_eq!(
            text.matches("Always say what you ran.").count(),
            1,
            "{text:?}"
        );
    }
}

/// The cause of the wait above, forced: her command is stopped, the agent is killed, and so the agent is gone while the daemon has not
/// heard that the run ended. A resume then is refused as in use, and goes on when her command has told the end.
#[test]
fn a_resume_while_her_command_has_not_told_the_end_of_a_run_whose_agent_is_gone_is_refused_as_in_use(
) {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    let command = terminal.child.id();
    World::signal(&[command], libc::SIGSTOP);
    World::signal(&[agent], libc::SIGKILL);
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    let refused = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    let began = std::time::Instant::now();
    while !refused.screen().contains("worker-in-use") {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "no refusal as in use: {}",
            refused.screen()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    World::signal(&[command], libc::SIGCONT);
    assert!(world
        .d
        .wait_gone(command, next_acceptance::agent_handle::deadline()));
    let _second = resume_for(&mut world, 2);
}

/// The conversation files that the program wrote under the worker's home.
fn conversation_files(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|e| e == "jsonl") {
                found.push(path);
            }
        }
    }
    found
}

/// Her terminal is closed in a turn, the conversation file is spoilt by `spoil`, and the resume starts empty and says so before the program.
fn resume_after(spoil: impl Fn(&std::path::Path)) {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    terminal.hang_up();
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    assert!(world.d.wait_gone(
        terminal.child.id(),
        next_acceptance::agent_handle::deadline()
    ));
    let files = conversation_files(&world.d.data.join("workers"));
    assert!(!files.is_empty(), "the program wrote no conversation");
    for file in &files {
        spoil(file);
    }
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    let starts = world.agent(PLACE).events_of("start");
    assert_eq!(resumes(&starts[1]), None, "{:?}", args_of(&starts[1]));
    assert!(
        second.screen().contains("empty conversation"),
        "her terminal does not say it: {}",
        second.screen()
    );
}

#[test]
fn a_conversation_that_is_gone_starts_empty_and_her_terminal_says_so() {
    resume_after(|file| std::fs::remove_file(file).expect("removed"));
}

#[test]
fn a_conversation_that_is_half_written_starts_empty_and_her_terminal_says_so() {
    resume_after(|file| {
        std::fs::write(file, "{\"type\":\"user\"}\n{\"type\":\"assis").expect("spoilt");
    });
}

#[test]
fn a_command_killed_before_its_run_has_started_is_looked_for_too_and_the_worker_rests() {
    let mut world = world();
    // Its program calls no hook: the run is begun and its agent up, and nothing has told the daemon that the agent started.
    world.plan(PLACE)["hooks"] = json!(false);
    world.flush_plan(PLACE).expect("planned");
    let (terminal, agent) = running(&mut world);
    World::signal(&[terminal.child.id()], libc::SIGKILL);
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a command that was killed in its start is left running"
    );
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
}

#[test]
fn a_role_with_its_prompts_off_that_the_setting_allows_is_said_on_her_terminal_before_the_program()
{
    let mut world = world();
    world.set_setting(next_acceptance::driver::layout::PROMPTS_OFF_ON_HOST, "true");
    world.role("developer").prompts_off = true;
    let (terminal, _agent) = running(&mut world);
    let screen = terminal.screen();
    assert!(
        screen.contains("the role developer has its permission prompts off, and the setting allows that on the host"),
        "{screen}"
    );
}

/// Kills every daemon of the home outright, and sees that none is left.
fn kill_the_daemon(world: &mut World) {
    let pids: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    assert!(!pids.is_empty(), "no daemon serves");
    World::signal(&pids, libc::SIGKILL);
    for pid in pids {
        assert!(
            world
                .d
                .wait_gone(pid, next_acceptance::agent_handle::deadline()),
            "the daemon {pid} did not die"
        );
    }
}

/// What a new daemon holds of the worker, by every way that she reads it: the list, `show` with its runs, and the transcript, which has
/// `turns` turns.
fn all_there_after_the_daemon_came_back(world: &mut World, turns: usize) {
    let row = world
        .worker_row(WORKER)
        .unwrap_or_else(|e| panic!("the list lost the worker: {e:?}"));
    assert_eq!(row.name, WORKER);
    let shown = world
        .d
        .run(&["worker".into(), "show".into(), WORKER.into()])
        .expect("ran");
    assert!(shown.succeeded(), "show: {}", shown.said());
    let said = world
        .d
        .run(&[
            "worker".into(),
            "transcript".into(),
            "show".into(),
            WORKER.into(),
            "--format".into(),
            "json".into(),
        ])
        .expect("ran");
    let value: Value = serde_json::from_str(&said.said())
        .unwrap_or_else(|e| panic!("transcript is no json ({e}): {}", said.said()));
    assert_eq!(
        value["turns"].as_array().map(Vec::len),
        Some(turns),
        "{value}"
    );
}

#[test]
fn a_daemon_killed_at_the_prompt_leaves_the_agent_going_and_the_new_daemon_has_the_worker() {
    let mut world = world();
    world.plan(PLACE)["held"] = json!(false);
    world.flush_plan(PLACE).expect("planned");
    let (_terminal, agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-ended", 1).expect("answered");
    idle(&mut world);
    kill_the_daemon(&mut world);
    assert!(world.d.is_alive(agent), "the agent went with the daemon");
    // A message while no daemon serves reaches the agent once, when one does (the command starts a daemon by itself).
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"now the docs\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-ended", 2).expect("answered");
    all_there_after_the_daemon_came_back(&mut world, 2);
    assert_eq!(world.agent(PLACE).events_of("turn-begun").len(), 2);
    assert!(world.d.is_alive(agent), "the agent is gone");
}

#[test]
fn a_daemon_killed_in_a_turn_leaves_the_agent_going_and_the_turn_is_read_afterwards() {
    let mut world = world();
    let (_terminal, agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    kill_the_daemon(&mut world);
    assert!(world.d.is_alive(agent), "the agent went with the daemon");
    let agent_handle = world.agent(PLACE);
    agent_handle.write("the tests pass").expect("written");
    agent_handle.end_turn().expect("ended");
    world.wait_event(PLACE, "turn-ended", 1).expect("ended");
    // A command starts the daemon again; what the runner recorded while none served reaches it.
    let began = std::time::Instant::now();
    loop {
        let said = world
            .d
            .run(&[
                "worker".into(),
                "transcript".into(),
                "show".into(),
                WORKER.into(),
            ])
            .expect("ran");
        if said.said().matches("the tests pass").count() == 1 {
            break;
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the turn is not read: {}",
            said.said()
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    all_there_after_the_daemon_came_back(&mut world, 1);
}

/// How many times the agent of the worker was handed `text`, over all its lives.
fn handed(world: &World, text: &str) -> usize {
    world
        .runs_of(PLACE)
        .iter()
        .flat_map(|r| r.received.iter())
        .filter(|got| got.as_str() == text)
        .count()
}

#[test]
fn what_the_conversation_shows_the_agent_took_is_not_given_again_after_her_command_was_killed() {
    let mut world = world();
    world.plan(PLACE)["held"] = json!(false);
    world.flush_plan(PLACE).expect("planned");
    let (terminal, agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"read the plan\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-ended", 1).expect("answered");
    idle(&mut world);
    world
        .agent(PLACE)
        .order(&json!({"op":"hold","on":true}))
        .expect("held");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 2).expect("in a turn");
    World::signal(&[terminal.child.id()], libc::SIGKILL);
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a command that was killed is left running"
    );
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
    world.settle();
    assert_eq!(
        handed(&world, "check the tests"),
        1,
        "the message was handed over again to a conversation that holds it: {:?}",
        world
            .runs_of(PLACE)
            .iter()
            .map(|r| r.received.clone())
            .collect::<Vec<_>>()
    );
}

/// She closes the terminal of a running worker and waits until its agent is gone: the worker rests.
fn rest(world: &mut World, mut terminal: next_acceptance::driver::Terminal, agent: u32) {
    terminal.hang_up();
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a closed terminal is left running"
    );
    her_command_is_over(world, &mut terminal);
}

/// Waits until her command of `terminal` has ended, and reaps it. The agent is gone before the run's end is on record: her command ends
/// after it has told the daemon, and a resume that comes sooner finds the worker in use and is refused (WORKER-RESUME-001). Every resume
/// that is to start an agent comes after this, whatever ended the agent.
fn her_command_is_over(world: &World, terminal: &mut next_acceptance::driver::Terminal) {
    assert!(
        world.d.wait_gone(
            terminal.child.id(),
            next_acceptance::agent_handle::deadline()
        ),
        "her command did not end"
    );
    let _ = terminal.child.try_wait();
}

/// Resumes the worker at a terminal and waits for the agent of its `n`th life.
fn resume_for(world: &mut World, n: usize) -> next_acceptance::driver::Terminal {
    let terminal = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .wait_event(PLACE, "ready", n)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", terminal.screen()));
    terminal
}

/// The argument that follows `flag` in how the agent of its `n`th life was started (1 is the first).
fn flag_of(world: &World, n: usize, flag: &str) -> Option<String> {
    let args = args_of(&world.agent(PLACE).events_of("start")[n - 1]);
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

#[test]
fn a_resume_takes_the_permissions_of_the_role_as_it_is_now_and_keeps_model_and_effort_of_the_opening(
) {
    let mut world = world();
    world.role("developer").permissions = Some(json!({"allow": ["Read"]}));
    world.d.write_files();
    let (terminal, agent) = running(&mut world);
    rest(&mut world, terminal, agent);
    {
        let role = world.role("developer");
        role.model = "model-edited-later".to_owned();
        role.permissions = Some(json!({"allow": ["Read"], "deny": ["Bash(rm:*)"]}));
    }
    world.d.write_files();
    let _second = resume_for(&mut world, 2);
    assert_eq!(
        flag_of(&world, 2, "--model"),
        flag_of(&world, 1, "--model"),
        "the model is as at the opening"
    );
    assert_eq!(
        flag_of(&world, 2, "--model").as_deref(),
        Some("model-of-developer")
    );
    // The program's own settings are the home's, written at each start from the role as it is now.
    let settings = std::fs::read_to_string(
        world
            .d
            .data
            .join("workers")
            .join(format!("{WORKER}_1"))
            .join("home/settings.json"),
    )
    .unwrap_or_default();
    assert!(settings.contains("Bash(rm:*)"), "{settings}");
}

#[test]
fn a_resume_whose_role_is_gone_is_refused_naming_the_role_and_the_worker_rests() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    rest(&mut world, terminal, agent);
    world.d.roles.clear();
    world.d.write_files();
    let resume = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    assert!(world
        .d
        .wait_gone(resume.child.id(), next_acceptance::agent_handle::deadline()));
    let ran = resume
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_ne!(ran.code, Some(0), "{}", ran.said());
    assert!(ran.said().contains("developer"), "{}", ran.said());
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "nothing started"
    );
    let row = world.worker_row(WORKER).expect("listed");
    assert_ne!(row.kind, "working", "{row:?}");
}

#[test]
fn a_resume_whose_role_has_its_prompts_off_without_leave_is_refused_naming_the_role_and_nothing_starts(
) {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    rest(&mut world, terminal, agent);
    world.role("developer").prompts_off = true;
    world.d.write_files();
    let resume = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    assert!(world
        .d
        .wait_gone(resume.child.id(), next_acceptance::agent_handle::deadline()));
    let ran = resume
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_ne!(ran.code, Some(0), "{}", ran.said());
    assert!(ran.said().contains("developer"), "{}", ran.said());
    assert!(ran.said().contains("prompts"), "{}", ran.said());
    assert_eq!(world.agent(PLACE).events_of("start").len(), 1);
}

#[test]
fn a_resume_gives_the_guidance_as_it_is_now_and_her_terminal_says_what_changed() {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let (terminal, agent) = running(&mut world);
    rest(&mut world, terminal, agent);
    world.role("developer").guidance = vec!["Always say what you saw.".to_owned()];
    world.d.write_files();
    let second = resume_for(&mut world, 2);
    let given = guidance_of(&world);
    assert!(given[1].contains("Always say what you saw."), "{given:?}");
    assert!(!given[1].contains("Always say what you ran."), "{given:?}");
    let screen = second.screen();
    assert!(
        screen.contains(
            "the guidance guidance-developer#g00 changed since the worker was last started"
        ),
        "{screen}"
    );
}

#[test]
fn the_first_resume_after_a_typed_clear_says_what_the_role_brings_differently() {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let (mut terminal, agent) = running(&mut world);
    terminal.type_line("/clear").expect("typed");
    world.wait_event(PLACE, "cleared", 1).expect("cleared");
    shown_with(&mut world, &["cleared", "  2  "]);
    rest(&mut world, terminal, agent);
    world.role("developer").guidance = vec!["Always say what you saw.".to_owned()];
    world.d.write_files();
    let second = resume_for(&mut world, 2);
    let screen = second.screen();
    assert!(
        screen.contains(
            "the guidance guidance-developer#g00 changed since the worker was last started"
        ),
        "after a clear nothing of the role is said: {screen}"
    );
}

#[test]
fn the_first_resume_after_two_typed_clears_says_what_the_role_brings_differently() {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let (mut terminal, agent) = running(&mut world);
    terminal.type_line("/clear").expect("typed");
    world.wait_event(PLACE, "cleared", 1).expect("cleared");
    shown_with(&mut world, &["cleared", "  2  "]);
    terminal.type_line("/clear").expect("typed");
    world
        .wait_event(PLACE, "cleared", 2)
        .expect("cleared again");
    shown_with(&mut world, &["  3  "]);
    rest(&mut world, terminal, agent);
    world.role("developer").guidance = vec!["Always say what you saw.".to_owned()];
    world.d.write_files();
    let second = resume_for(&mut world, 2);
    let screen = second.screen();
    assert!(
        screen.contains(
            "the guidance guidance-developer#g00 changed since the worker was last started"
        ),
        "after two clears nothing of the role is said: {screen}"
    );
}

/// One hook of the stand-in agent, as Claude calls it, waited for until it is done and what it gave is in the conversation.
fn hook_of(world: &World, event: &str) {
    let before = world.agent(PLACE).events_of("hooked").len();
    world
        .agent(PLACE)
        .order(&json!({"op":"hook","event":event,"payload":{}}))
        .expect("ordered");
    world
        .wait_event(PLACE, "hooked", before + 1)
        .expect("the hook is done");
}

/// What the agent was given by hooks, each text, in order.
fn given_by_hooks(world: &World) -> Vec<String> {
    world
        .agent(PLACE)
        .events_of("given")
        .iter()
        .filter(|e| e["by"] == "hook")
        .map(|e| e["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// RUN-FEED-019: the program goes on after a clear that she types with the guidance that it was started with, and what hooks gave is gone
/// from the new conversation. The first prompt of it brings what changed since the start, once.
#[test]
fn after_a_clear_that_she_types_the_first_prompt_brings_the_guidance_that_changed_since_the_start_once(
) {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let (mut terminal, _agent) = running(&mut world);
    world.role("developer").guidance = vec!["Always say what you saw.".to_owned()];
    world.d.write_files();
    // Told before the clear, in the first conversation.
    hook_of(&world, "UserPromptSubmit");
    assert_eq!(
        given_by_hooks(&world).len(),
        1,
        "{:?}",
        given_by_hooks(&world)
    );
    terminal.type_line("/clear").expect("typed");
    world.wait_event(PLACE, "cleared", 1).expect("cleared");
    shown_with(&mut world, &["cleared", "  2  "]);
    // The first prompt of the new conversation: the agent has the start's text again, and is told what changed since, once.
    hook_of(&world, "UserPromptSubmit");
    let told = given_by_hooks(&world);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[1].starts_with("[ctxloom] Every earlier text of the guidance block")
            && told[1].contains("Always say what you saw."),
        "{told:?}"
    );
    hook_of(&world, "UserPromptSubmit");
    assert_eq!(given_by_hooks(&world).len(), 2, "once");
}

/// WORKER-GOON-001, RUN-LIFE-001: a resumed conversation has the system prompt it began with, whatever the new launch says; the run is told
/// what that holds by its file, and the first prompt brings the difference.
#[test]
fn a_resumed_conversation_is_told_at_its_first_prompt_what_the_role_says_now_and_it_did_not_begin_with(
) {
    let mut world = world();
    world.role("developer").guidance = vec!["Always say what you ran.".to_owned()];
    world.d.write_files();
    let (terminal, agent) = running(&mut world);
    rest(&mut world, terminal, agent);
    world.role("developer").guidance = vec!["Always say what you saw.".to_owned()];
    world.d.write_files();
    let _second = resume_for(&mut world, 2);
    hook_of(&world, "UserPromptSubmit");
    let told = given_by_hooks(&world);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("[ctxloom] Every earlier text of the guidance block")
            && told[0].contains("Always say what you saw."),
        "{told:?}"
    );
    hook_of(&world, "UserPromptSubmit");
    assert_eq!(given_by_hooks(&world).len(), 1, "once");
}

/// What the list says of the worker: `starting` is a state that nothing alarms, so it must not be one that lasts.
fn waits_to_rest(world: &mut World) {
    let began = std::time::Instant::now();
    loop {
        let row = world.worker_row(WORKER).expect("the worker is listed");
        if row.kind != "starting" && row.kind != "working" {
            return;
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the worker is in {:?} for ever: no alarm is set for a start at a terminal, and nothing else ended it",
            row.kind
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

// Seen red: with no alarm for a start at a terminal, the daemon looks at a run only once its runner has taken the lock, and a command
// that dies before that leaves the session `starting` for ever. Its way out needs the daemon to know the command (its process, sent with
// the request, or the connection of the door's call kept open until the lock is taken): a change of the wire that a page has to name.
#[test]
fn a_command_killed_before_its_runner_took_the_lock_leaves_no_start_for_ever() {
    let mut world = world();
    world.d.moments.hold("runner-before-lock").expect("held");
    let terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .d
        .wait_held("runner-before-lock", 1)
        .expect("the runner is held before its lock");
    World::signal(&[terminal.child.id()], libc::SIGKILL);
    // The moment is let go of, so that the resume that follows is not held by it: nothing that was held is waiting for it any more.
    world
        .d
        .moments
        .release("runner-before-lock")
        .expect("released");
    waits_to_rest(&mut world);
    // The worker rests: a resume starts it.
    let _second = resume_for(&mut world, 1);
}

fn agents_running(world: &World) -> Vec<u32> {
    world
        .d
        .live()
        .into_iter()
        .filter(|p| p.argv.iter().any(|a| a.ends_with("stand-in-agent")))
        .map(|p| p.pid)
        .collect()
}

#[test]
fn a_daemon_stop_names_the_agents_of_the_new_core_and_with_agents_ends_her_worker_and_a_one_off_request(
) {
    let mut world = world();
    world.role("default");
    world.plan("one-off")["held"] = json!(true);
    world.flush_plan("one-off").expect("planned");
    let (_terminal, _agent) = running(&mut world);
    world
        .start_cmd(r#"ctxloom run --one-shot "check the tests""#)
        .expect("started");
    world
        .wait_event("one-off", "turn-begun", 1)
        .expect("in a turn");
    assert_eq!(agents_running(&world).len(), 2);
    // Without the flag nothing ends, and the agents that run are told.
    world
        .cmd("ctxloom daemon stop --format text")
        .expect("the command runs");
    let said = world.last().expect("said").clone();
    assert_eq!(agents_running(&world).len(), 2, "{}", said.said());
    assert!(
        said.said().contains('2') && said.said().contains("agent"),
        "{}",
        said.said()
    );
    // The daemon ended; a command starts one again, which finds the agents that went on.
    world.cmd("ctxloom worker list").expect("the list");
    world
        .cmd("ctxloom daemon stop --with-agents --format text")
        .expect("the command runs");
    let said = world.last().expect("said").clone();
    assert!(
        said.stdout.contains("ended 2 agents; none run still"),
        "{}",
        said.said()
    );
    assert!(agents_running(&world).is_empty(), "{:?}", world.d.live());
}

/// Opens the worker and rests it: the next start is a resume.
fn rested(world: &mut World) {
    let (terminal, agent) = running(world);
    rest(world, terminal, agent);
    waits_for_the_list_to_say_stopped(world);
}

/// Waits until the list says that the worker is stopped.
fn waits_for_the_list_to_say_stopped(world: &mut World) {
    // Nothing of the life before is left: the list says that the worker is stopped, which it does once the runner that settles what the
    // life left is done.
    let began = std::time::Instant::now();
    while world
        .worker_row(WORKER)
        .map_or(true, |r| r.kind != "stopped")
    {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the life before is not over: {:?}",
            world
                .d
                .live()
                .iter()
                .map(|p| p.argv.join(" "))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn two_terminals_that_resume_the_worker_at_once_start_exactly_one_agent() {
    let mut world = world();
    rested(&mut world);
    // The first resume is held where its runner has its start and has not taken the lock: the second crosses with it.
    world.d.moments.hold("runner-before-lock").expect("held");
    let first = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world
        .d
        .wait_held("runner-before-lock", 1)
        .expect("the first runner is held");
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    // Which of the two the session records first is the one that holds the worker; the other is told that it is in use. The held runner is
    // the one that settles the run before, so the first terminal has not necessarily been recorded when the second is begun.
    let began = std::time::Instant::now();
    let (told, holder) = loop {
        if let Some(ran) = first.peek() {
            break (ran.said(), &second);
        }
        if let Some(ran) = second.peek() {
            break (ran.said(), &first);
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "neither terminal is told: {} / {}; starts {}; {:?}",
            first.screen(),
            second.screen(),
            world.agent(PLACE).events_of("start").len(),
            world
                .d
                .live()
                .iter()
                .map(|p| p.argv[1..].join(" "))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(
        told.contains("worker-in-use") || told.contains("in use"),
        "{told}"
    );
    assert!(
        holder.peek().is_none(),
        "the other terminal holds the worker and goes on: {}",
        holder.screen()
    );
    world
        .d
        .moments
        .release("runner-before-lock")
        .expect("released");
    world.wait_event(PLACE, "ready", 2).unwrap_or_else(|e| {
        panic!(
            "{e:?}; the first showed: {}; the second: {}",
            first.screen(),
            second.screen()
        )
    });
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        2,
        "exactly one more start"
    );
}

// Red on some runs (it passed once): a stop that crosses with a start that has no alarm leaves the session `starting`; the same gap as
// the command killed before its lock (the door's call kept open is the way out that is not built).
#[test]
fn a_stop_from_outside_before_the_program_has_started_leaves_the_worker_resting_and_starts_nothing()
{
    let mut world = world();
    world.d.moments.hold("runner-before-lock").expect("held");
    let terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .d
        .wait_held("runner-before-lock", 1)
        .expect("the runner is held");
    // The ask is on the session's record before the runner is let go on to take the lock.
    world.d.moments.hold("door-recorded-ask").expect("held");
    world
        .start_cmd(&format!("ctxloom worker stop {WORKER}"))
        .expect("started");
    world
        .d
        .wait_held("door-recorded-ask", 1)
        .expect("the ask is on record");
    world
        .d
        .moments
        .release("runner-before-lock")
        .expect("released");
    world
        .d
        .moments
        .release("door-recorded-ask")
        .expect("released");
    assert!(
        world.d.wait_gone(
            terminal.child.id(),
            next_acceptance::agent_handle::deadline()
        ),
        "her command goes on after a stop: {}",
        terminal.screen()
    );
    waits_to_rest(&mut world);
    // Whether a program was started for the start that the stop came before is not forced: the run is told to begin and then to stop
    // as two commands, and the program's start can come between them. What holds is that it does not run on, and that the worker
    // rests and is resumed.
    assert!(
        agents_running(&world).is_empty(),
        "an agent runs after the stop"
    );
    let readied = world.agent(PLACE).events_of("ready").len();
    let _second = resume_for(&mut world, readied + 1);
}

#[test]
fn a_clear_from_outside_before_the_program_has_started_leaves_no_session_starting_and_the_resume_starts_empty(
) {
    let mut world = world();
    world.d.moments.hold("runner-before-lock").expect("held");
    let terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    world
        .d
        .wait_held("runner-before-lock", 1)
        .expect("the runner is held");
    // The ask is on the session's record before the runner is let go on to take the lock.
    world.d.moments.hold("door-recorded-ask").expect("held");
    world
        .start_cmd(&format!("ctxloom worker clear {WORKER}"))
        .expect("started");
    world
        .d
        .wait_held("door-recorded-ask", 1)
        .expect("the ask is on record");
    world
        .d
        .moments
        .release("runner-before-lock")
        .expect("released");
    world
        .d
        .moments
        .release("door-recorded-ask")
        .expect("released");
    assert!(
        world.d.wait_gone(
            terminal.child.id(),
            next_acceptance::agent_handle::deadline()
        ),
        "her command goes on after a clear: {}",
        terminal.screen()
    );
    waits_to_rest(&mut world);
    // Whether a program was started for the start that the clear came before is not forced: the run is told to begin and then to end
    // as two commands, and the program's start can come between them. What holds is that it does not run on.
    assert!(
        agents_running(&world).is_empty(),
        "an agent runs after the clear"
    );
    // The resume that the name promises: it starts, and in a new conversation (the program's start number is not counted: the one
    // that the clear raced with may have been one).
    let readied = world.agent(PLACE).events_of("ready").len();
    let _second = resume_for(&mut world, readied + 1);
}

/// Her worker is in a turn; the daemon, her command and the agent are killed together, outright. Nothing of the worker is left running.
fn everything_killed_in_a_turn(world: &mut World) -> u32 {
    let (terminal, agent) = running(world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    // Nothing that starts a daemon again is left: the supervisor starts a killed daemon after five seconds of the machine's time, and a
    // daemon that lives settles the lost run at once, whatever the test has done to its record by then. It is the first to go, so that
    // it cannot start one while the others are being killed.
    let supervisors: Vec<u32> = world.d.runs("supervise").iter().map(|p| p.pid).collect();
    World::signal(&supervisors, libc::SIGKILL);
    for pid in &supervisors {
        assert!(
            world
                .d
                .wait_gone(*pid, next_acceptance::agent_handle::deadline()),
            "the supervisor {pid} did not die"
        );
    }
    let daemons: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    let mut all = daemons.clone();
    // Her command is the runner of the run: the process that holds the lock, which is not the one that the terminal started.
    all.extend(world.runner_of(WORKER));
    all.extend([terminal.child.id(), agent]);
    World::signal(&all, libc::SIGKILL);
    for pid in all {
        assert!(
            world
                .d
                .wait_gone(pid, next_acceptance::agent_handle::deadline()),
            "the process {pid} did not die"
        );
    }
    assert!(
        world.d.runs("supervise").is_empty() && world.d.daemons().is_empty(),
        "a supervisor or a daemon is left to settle the run"
    );
    agent
}

#[test]
fn a_daemon_a_command_and_an_agent_killed_together_leave_a_worker_that_the_list_says_is_stopped_and_that_resumes_in_its_conversation(
) {
    let mut world = world();
    everything_killed_in_a_turn(&mut world);
    // A command starts the daemon again; nothing of hers is done after that, and the list says that the worker is stopped.
    world.cmd("ctxloom worker list").expect("the list");
    waits_for_the_list_to_say_stopped(&mut world);
    let second = resume_for(&mut world, 2);
    let starts = world.agent(PLACE).events_of("start");
    assert_eq!(
        resumes(&starts[1]),
        starts[0]["session"].as_str().map(str::to_owned),
        "the resume goes on in the conversation of the first life: {}",
        second.screen()
    );
}

/// Spoils the newest run record of the worker, as a disk that failed would: no database, and long enough to be the header of one.
fn spoil_the_record(world: &World) -> std::path::PathBuf {
    // The runs of a session lie where the session's name, with the dot of its number as an underscore, has its place.
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(world.d.data.join("workers"))
        .expect("the workers")
        .flatten()
        .filter(|place| place.file_name().to_string_lossy().starts_with(WORKER))
        .flat_map(|place| {
            std::fs::read_dir(place.path().join("runs"))
                .into_iter()
                .flatten()
        })
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    files.sort();
    let file = files.pop().expect("a run record");
    for extra in ["-wal", "-shm"] {
        let mut beside = file.clone().into_os_string();
        beside.push(extra);
        let _ = std::fs::remove_file(beside);
    }
    std::fs::write(
        &file,
        b"this is not a database, and it is long enough to be taken for the header of one",
    )
    .expect("spoiled");
    file
}

#[test]
fn a_record_spoiled_while_everything_was_killed_is_said_to_be_damaged_and_set_aside_and_the_resume_goes_on(
) {
    let mut world = world();
    everything_killed_in_a_turn(&mut world);
    let file = spoil_the_record(&world);
    world.cmd("ctxloom worker list").expect("the list");
    // She resumes: the settling of the lost run finds the record damaged, and nothing starts.
    let refused = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    let began = std::time::Instant::now();
    while !refused.screen().contains("set-aside-record") {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "she is not told to set the record aside: {}",
            refused.screen()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        world.agent(PLACE).events_of("ready").len() == 1,
        "a start went on"
    );
    // The list says what is the matter with it, and not "idle". The screen has the refusal from the session's own record; the row comes
    // through the worker's policy a moment later, and is waited for. What it said before is kept, to show what the wait was for.
    let mut seen: Vec<String> = Vec::new();
    let began = std::time::Instant::now();
    loop {
        let kind = world.worker_row(WORKER).expect("listed").kind;
        if seen.last() != Some(&kind) {
            seen.push(kind.clone());
        }
        if kind == "damaged" {
            break;
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the list never says damaged; it said {seen:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    world
        .cmd(&format!("ctxloom worker set-aside-record {WORKER}"))
        .expect("set aside");
    let said = world.last().expect("said").clone();
    assert!(said.succeeded(), "{}", said.said());
    assert!(
        said.said().contains(&file.display().to_string()),
        "she is not told which record: {}",
        said.said()
    );
    // The resume that follows is not refused for the damage that is mended.
    let _second = resume_for(&mut world, 2);
}

/// Starts a stop or a clear of the person's and waits until it is on the session's record. The command returns from `start_cmd` before the
/// daemon has the ask, and the time that it gives the run is read from ctxloom's clock when the daemon takes it: a clock that is moved
/// before that is moved before the time is set, and what the test moves it to never comes. The call is let go at once; what is asked of
/// the test is that the record is there.
fn start_and_wait_until_recorded(world: &mut World, line: &str) {
    world.d.moments.hold("door-recorded-ask").expect("held");
    world.start_cmd(line).expect("started");
    world
        .d
        .wait_held("door-recorded-ask", 1)
        .expect("the ask is on record");
    world
        .d
        .moments
        .release("door-recorded-ask")
        .expect("released");
}

/// A runner that does not react at all (frozen) cannot end its agent when she stops the worker: when the time of the stop is over, the
/// daemon ends the runner by force, and the agent goes with it.
#[test]
fn a_frozen_runner_is_ended_by_force_when_the_time_of_a_stop_is_over_and_its_agent_goes_with_it() {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    // Her command is the runner of the run.
    let runner = vec![terminal.child.id()];
    World::signal(&runner, libc::SIGSTOP);
    start_and_wait_until_recorded(&mut world, &format!("ctxloom worker stop {WORKER}"));
    world
        .pass_asleep(std::time::Duration::from_secs(35))
        .expect("the time of the stop passes");
    for pid in runner.iter().copied().chain([agent]) {
        assert!(
            world
                .d
                .wait_gone(pid, next_acceptance::agent_handle::deadline()),
            "the process {pid} is left: the frozen runner was not ended by force"
        );
    }
    let _ = terminal.child.try_wait();
}

/// The end of a turn is in the agent's conversation, and the runner is killed before it has told the daemon: the next run gives the
/// message again to nobody.
#[test]
fn a_turn_that_ended_just_before_its_runner_was_killed_is_not_given_to_the_agent_again() {
    let mut world = world();
    let (_terminal, agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    // The runner is frozen: it cannot hear the end of the turn. The conversation has it.
    // Her command and the runner that it forks (both of `ctxloom run`): the end is told to neither.
    let runner: Vec<u32> = world.d.runs("run").into_iter().map(|p| p.pid).collect();
    assert!(!runner.is_empty(), "no runner");
    World::signal(&runner, libc::SIGSTOP);
    let handle = world.agent(PLACE);
    handle.write("the tests pass").expect("written");
    handle.end_turn().expect("ended");
    world.wait_event(PLACE, "turn-ended", 1).expect("ended");
    World::signal(&runner, libc::SIGKILL);
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a killed runner is left running"
    );
    let second = resume_for(&mut world, 2);
    world.settle();
    assert_eq!(
        handed(&world, "check the tests"),
        1,
        "a message whose turn had ended was given again: {:?}; {}",
        world
            .runs_of(PLACE)
            .iter()
            .map(|r| r.received.clone())
            .collect::<Vec<_>>(),
        second.screen()
    );
    assert_eq!(world.agent(PLACE).events_of("turn-begun").len(), 1);
    // The turn on the answered message is over in the conversation, so nobody waits for it: the next message is given at once.
    the_message_after_is_given(&mut world, "check the tests", &second.screen());
}

/// The runner is killed after the run has decided to hand a message over and before it wrote it to the agent: the conversation does not
/// hold the message. Nothing starts by itself for her worker, nothing is put in her inbox, and the run that she resumes is given the
/// message once.
#[test]
fn a_crash_before_the_agent_took_the_message_leaves_her_worker_resting_and_the_resume_gives_it_once(
) {
    let mut world = world();
    let (_terminal, agent) = running(&mut world);
    world
        .d
        .moments
        .kill("hand-over-before-write")
        .expect("the kill is set");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a runner that was killed is left running"
    );
    waits_to_rest(&mut world);
    world.settle();
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "something started for her worker by itself"
    );
    assert_eq!(handed(&world, "check the tests"), 0, "it was written");
    let entries = world.inbox().expect("the inbox");
    assert!(
        entries.is_empty(),
        "her inbox is not empty after a crash of her own worker: {entries:?}"
    );
    // She resumes: the conversation does not hold the message, so it is given, once.
    let _second = resume_for(&mut world, 2);
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("the message is given to the resumed agent");
    world.settle();
    assert_eq!(
        handed(&world, "check the tests"),
        1,
        "{:?}",
        world
            .runs_of(PLACE)
            .iter()
            .map(|r| r.received.clone())
            .collect::<Vec<_>>()
    );
}

/// The daemon was killed while her worker runs, and she resumes from a second window: the second runner finds the lock held and leaves.
/// The first run is not ended by that: the new daemon still has it as working, and a message reaches its agent.
#[test]
fn a_second_runner_that_leaves_because_the_lock_is_held_does_not_end_the_first_run() {
    let mut world = world();
    let (_first, agent) = running(&mut world);
    idle(&mut world);
    kill_the_daemon(&mut world);
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    assert!(
        world
            .d
            .wait_gone(second.child.id(), next_acceptance::agent_handle::deadline()),
        "the second terminal stays: {}",
        second.screen()
    );
    let said = second
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended")
        .said();
    assert!(said.contains("in use"), "the second is not told: {said}");
    assert!(
        world.d.is_alive(agent),
        "the agent of the first run is gone"
    );
    // The first run is as it was at the daemon: begun, and not ended.
    idle(&mut world);
    world.settle();
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "no second agent"
    );
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"still there\""
        ))
        .expect("sent");
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("the first agent is given the message");
    assert!(world.d.is_alive(agent));
}

/// A runner of the worker's session still holds the lock of its place (it has not let go of it yet): the resume finds the lock held and
/// waits, no agent begins beside it, and the agent of the resume begins when the lock is free.
#[test]
fn a_resume_that_finds_the_lock_held_waits_and_its_agent_begins_only_when_it_is_free() {
    use worker_ports::RunnerLock as _;
    let mut world = world();
    rested(&mut world);
    // The lock that is held below stands for the runner before, which is a runner of a run that is over. The list says "stopped" while the
    // runner that settles the lost run is still to come; a lock taken before it has settled is one that it finds held by the run that it
    // is to settle, and it leaves with nothing done (the session then stays unsettled and the resume has nothing to wait for).
    let began = std::time::Instant::now();
    while world.worker_info(WORKER).map_or(true, |i| {
        i.runs.last().is_none_or(|r| r.how.starts_with("working"))
    }) {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the run before is never settled"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The place of the session that the resume goes on in: the lock of the runner before it.
    let places = worker_host::Places::at(world.d.data.clone()).expect("the places");
    let fs: std::sync::Arc<dyn file_system::Fs> = std::sync::Arc::new(
        file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"),
    );
    let locks = worker_host::FileLocks::new(places, fs);
    let place = worker_ports::WorkerName::from(format!("{WORKER}_1"));
    // The runner that rested the worker may still be letting go of the lock: it is taken when it is free.
    let began = std::time::Instant::now();
    let held = loop {
        match locks.take(&place) {
            Ok(held) => break held,
            Err(e) => assert!(
                began.elapsed() < next_acceptance::agent_handle::deadline(),
                "the lock is not free: {e:?}"
            ),
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    // The resume has not given up and has begun nothing, for as long as the lock is held.
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert!(
        world.d.is_alive(second.child.id()),
        "the resume ended while the lock was held: {}",
        second.screen()
    );
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "an agent began beside the old runner: {}",
        second.screen()
    );
    drop(held);
    world
        .pass(std::time::Duration::from_secs(10))
        .expect("the time passes");
    world
        .wait_event(PLACE, "ready", 2)
        .unwrap_or_else(|e| panic!("{e:?}; the resume showed: {}", second.screen()));
}

/// A runner that is sent to settle the lost run and finds the lock held by another (a process of the run's own place that is not it)
/// leaves with nothing done; the session does not stay unsettled for ever: when the time given for the settling is over it says what it
/// knows, and the worker is then not "working" any more.
#[test]
fn a_settling_runner_that_finds_the_lock_held_leaves_and_the_session_frees_itself_when_the_time_for_settling_is_over(
) {
    use worker_ports::RunnerLock as _;
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    world.d.moments.hold("runner-before-lock").expect("held");
    // Not `rest`: her command is not waited for, since the run that it ends is the one that the runner that settles is to find lost.
    let mut terminal = terminal;
    terminal.hang_up();
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a closed terminal is left running"
    );
    let _ = terminal.child.try_wait();
    drop(terminal);
    world
        .d
        .wait_held("runner-before-lock", 1)
        .expect("the settling runner is held");
    let places = worker_host::Places::at(world.d.data.clone()).expect("the places");
    let fs: std::sync::Arc<dyn file_system::Fs> = std::sync::Arc::new(
        file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"),
    );
    let locks = worker_host::FileLocks::new(places, fs);
    let place = worker_ports::WorkerName::from(format!("{WORKER}_1"));
    let began = std::time::Instant::now();
    let held = loop {
        match locks.take(&place) {
            Ok(held) => break held,
            Err(e) => assert!(
                began.elapsed() < next_acceptance::agent_handle::deadline(),
                "the lock is not free: {e:?}"
            ),
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    world
        .d
        .moments
        .release("runner-before-lock")
        .expect("released");
    // The runner leaves with nothing done, and the run stays unsettled while the time for settling is not over.
    world
        .pass(std::time::Duration::from_secs(5))
        .expect("the time passes");
    let still = world.worker_info(WORKER).expect("shown");
    assert!(
        still
            .runs
            .last()
            .is_some_and(|r| r.how.starts_with("working")),
        "the run was settled with the lock held: {:?}",
        still.runs
    );
    // Each time that the time for settling is over the runner is asked for again; after the third the session gives up, and the list says so.
    let mut kinds = Vec::new();
    for _ in 0..6 {
        world
            .pass(std::time::Duration::from_secs(70))
            .expect("the time passes");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let kind = world.worker_row(WORKER).expect("listed").kind;
        kinds.push(kind.clone());
        if kind == "given-up" {
            break;
        }
    }
    assert!(
        kinds.last().is_some_and(|k| k == "given-up"),
        "the session does not give up the settling while the lock is held: {kinds:?}"
    );
    drop(held);
}

/// Her yes to the project, as the first start has it.
fn trust_the_project(world: &mut World) {
    let mut terminal = world
        .d
        .terminal(&["project".into(), "trust".into()])
        .expect("a terminal");
    terminal
        .wait(next_acceptance::driver::deadline(), |s| s.contains("[y/N]"))
        .expect("the question");
    terminal.type_line("y").expect("an answer");
    let began = std::time::Instant::now();
    while !terminal.screen().contains("Trusted:") {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the yes was not kept: {}",
            terminal.screen()
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// The file of her settings, changed as she changes it with an editor while no command runs: `change` is given what it holds.
fn edit_her_settings(world: &World, change: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    let file = next_acceptance::driver::layout::settings_file(&world.d.data);
    let mut held: serde_json::Map<String, Value> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    change(&mut held);
    std::fs::write(&file, Value::Object(held).to_string()).expect("her settings are written");
}

/// Whether the agent of its `n`th life was started with the switch that leaves out the project's own settings.
fn started_without_the_projects_settings(world: &World, n: usize) -> bool {
    let args = args_of(&world.agent(PLACE).events_of("start")[n - 1]);
    args.windows(2)
        .any(|w| w[0] == "--setting-sources" && w[1] == "user")
}

#[test]
fn a_yes_to_the_project_that_she_takes_back_between_two_starts_is_not_the_right_of_the_second_agent(
) {
    let mut world = world();
    trust_the_project(&mut world);
    let (terminal, agent) = running(&mut world);
    assert!(
        !started_without_the_projects_settings(&world, 1),
        "the first start is not trusted"
    );
    rest(&mut world, terminal, agent);
    waits_for_the_list_to_say_stopped(&mut world);
    edit_her_settings(&world, |held| {
        held.remove(worker_config::TRUST_PROJECTS);
    });
    let _second = resume_for(&mut world, 2);
    assert!(
        started_without_the_projects_settings(&world, 2),
        "the second agent has the project's own settings after the yes was taken back: {:?}",
        args_of(&world.agent(PLACE).events_of("start")[1])
    );
}

#[test]
fn a_leave_for_prompts_off_that_she_takes_back_between_two_starts_refuses_the_second_and_no_agent_begins(
) {
    let mut world = world();
    world.set_setting(next_acceptance::driver::layout::PROMPTS_OFF_ON_HOST, "true");
    world.role("developer").prompts_off = true;
    let (terminal, agent) = running(&mut world);
    rest(&mut world, terminal, agent);
    waits_for_the_list_to_say_stopped(&mut world);
    world.set_setting(
        next_acceptance::driver::layout::PROMPTS_OFF_ON_HOST,
        "false",
    );
    world.d.write_files();
    let resume = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    assert!(world
        .d
        .wait_gone(resume.child.id(), next_acceptance::agent_handle::deadline()));
    let ran = resume
        .ended(next_acceptance::agent_handle::deadline())
        .expect("it ended");
    assert_ne!(ran.code, Some(0), "{}", ran.said());
    assert!(ran.said().contains("developer"), "{}", ran.said());
    assert!(ran.said().contains("prompts"), "{}", ran.said());
    world.settle();
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "an agent began with prompts off after the leave was taken back"
    );
}

#[test]
fn a_stop_behind_a_message_that_cannot_be_given_still_reaches_the_run() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    // The runner is held where it is about to write the message to the agent: the message cannot be given, and it does not end.
    world
        .d
        .moments
        .hold("hand-over-before-write")
        .expect("held");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world
        .d
        .wait_held("hand-over-before-write", 1)
        .expect("the runner is held with the message in its hand");
    world
        .cmd(&format!("ctxloom worker stop {WORKER}"))
        .expect("the stop is asked");
    let ended = world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline());
    // Whatever the outcome, nothing stays held for the next test.
    let _ = world.d.moments.release("hand-over-before-write");
    assert!(
        ended,
        "the stop did not reach the run: its agent goes on behind the message that cannot be given"
    );
    waits_for_the_list_to_say_stopped(&mut world);
    drop(terminal);
}

/// The stand-in is held in its turns (`world`): a wake that comes while a turn runs waits for that turn's end, as the page says (a wake is
/// handed over when the turn has ended). Whether the second of two waiting messages is handed over before the run has heard that the first
/// one's turn began depends on which report reaches the run first, so the test ends the turn once it has begun, and in either order both
/// are given, once and in order.
#[test]
fn two_messages_that_wait_for_a_run_when_the_daemon_is_killed_and_started_arrive_once_and_in_order()
{
    let mut world = world();
    rested(&mut world);
    for text in ["first words", "second words"] {
        world
            .cmd(&format!("ctxloom worker send {WORKER} wake \"{text}\""))
            .expect("sent");
        // The clock that ctxloom reads stands still in a test, and the moment of a message is that clock's: the second is sent a moment
        // later, as it is in a home whose clock runs. Of two messages of one moment the order is the run's to say by what reaches it
        // first, which is no order that a person sent them in.
        world
            .d
            .clock
            .advance(std::time::Duration::from_secs(1))
            .expect("the clock moves");
    }
    kill_the_daemon(&mut world);
    // The resume starts a daemon again, and the run that it makes is given what waited.
    let _second = resume_for(&mut world, 2);
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("a turn begins on the first");
    world
        .agent(PLACE)
        .order(&json!({"op":"end"}))
        .expect("the turn ends");
    world
        .wait_event(PLACE, "received", 2)
        .expect("both messages are given");
    world.settle();
    let runs = world.runs_of(PLACE);
    assert_eq!(
        runs.last().map(|r| r.received.clone()),
        Some(vec!["first words".to_owned(), "second words".to_owned()]),
        "{:?}",
        runs.iter().map(|r| r.received.clone()).collect::<Vec<_>>()
    );
    assert_eq!(handed(&world, "first words"), 1);
    assert_eq!(handed(&world, "second words"), 1);
}

/// The order forced: the turn on the first message has begun and is held when the second is sent. A wake waits behind that turn, and is
/// given once the turn has ended.
#[test]
fn a_wake_that_comes_in_a_turn_that_is_held_is_given_when_the_turn_has_ended_and_not_before() {
    let mut world = world();
    rested(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"first words\""
        ))
        .expect("sent");
    kill_the_daemon(&mut world);
    let _second = resume_for(&mut world, 2);
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("a turn begins on the first");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"second words\""
        ))
        .expect("sent");
    world.settle();
    assert_eq!(handed(&world, "second words"), 0, "given in a held turn");
    world
        .agent(PLACE)
        .order(&json!({"op":"end"}))
        .expect("the turn ends");
    world
        .wait_event(PLACE, "received", 2)
        .expect("the second is given after the end");
    assert_eq!(handed(&world, "first words"), 1);
    assert_eq!(handed(&world, "second words"), 1);
}

/// The logs of the home's runs, each beside its run's store (RUN-TERMINAL-005).
fn run_logs(world: &World) -> Vec<(std::path::PathBuf, String)> {
    let mut found = Vec::new();
    let mut open = vec![world.d.data.join("workers")];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|e| e == "log")
                && path
                    .parent()
                    .and_then(|p| p.file_name())
                    .is_some_and(|n| n == "runs")
            {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                found.push((path, text));
            }
        }
    }
    found
}

/// Waits, with the daemon still away, until the runner has said something of it: angzarr reports that an event had to wait only when
/// its quick tries are spent, which takes a few seconds of the machine's own time and is not the test's clock.
fn wait_for_the_log(world: &World) {
    let began = std::time::Instant::now();
    while run_logs(world).iter().all(|(_, text)| text.is_empty()) {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the runner said nothing of the daemon that is away"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_daemon_that_is_away_and_back_while_her_agent_runs_writes_nothing_of_the_connection_to_her_terminal_and_the_log_of_the_run_has_it(
) {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    idle(&mut world);
    kill_the_daemon(&mut world);
    // She types a turn of her own while the daemon is away: what the run records waits for it.
    terminal.type_line("check the tests").expect("typed");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    world
        .agent(PLACE)
        .order(&json!({"op":"write","text":"the tests pass"}))
        .expect("written");
    world.wait_event(PLACE, "wrote", 1).expect("wrote");
    world
        .agent(PLACE)
        .order(&json!({"op":"end"}))
        .expect("ended");
    wait_for_the_log(&world);
    world
        .pass(std::time::Duration::from_secs(600))
        .expect("the supervisor waits on the clock");
    world.cmd("ctxloom daemon start").expect("a daemon");
    assert!(world.last().expect("ran").succeeded());
    // Everything is told to the daemon again: the list has the run as it is.
    idle(&mut world);
    assert!(world.d.is_alive(agent), "the agent went with the daemon");
    let after = terminal.screen();
    assert!(
        !after.contains("runner:") && !after.contains("ANGZARR"),
        "ctxloom wrote of its connection over the screen of the program: {after}"
    );
    let logs = run_logs(&world);
    assert_eq!(logs.len(), 1, "a log beside the run's store: {logs:?}");
    assert!(
        logs[0].1.contains("runner: "),
        "the log has what the runner said of the daemon that was away: {:?}",
        logs[0].1
    );
}

// --- the mailbox and the run, killed at each step of a hand-over (the table of "The agent's reactor without a ledger", section 4) -----
//
// Each moment is forced, never left to load: a process that is stopped cannot hear; a moment of the runner that is held keeps it between
// two steps; a kill at the moment is a kill outright. What the next run does is asked after each: the message is given once, or not again
// when the conversation holds it, and the message that comes after it is given too, so that nothing is blocked for ever.

/// The runner's pids, the agent's and her command's: what her worker runs as.
fn runner_and_command(world: &World, terminal: &next_acceptance::driver::Terminal) -> Vec<u32> {
    let mut all = world.runner_of(WORKER);
    all.push(terminal.child.id());
    all.sort_unstable();
    all.dedup();
    all
}

/// One message more is sent to the worker that runs, and is given, once: nothing was blocked for ever by what came before it.
fn the_message_after_is_given(world: &mut World, owed: &str, screen: &str) {
    let after = "and the notes after it";
    world
        .cmd(&format!("ctxloom worker send {WORKER} wake \"{after}\""))
        .expect("sent");
    let began = std::time::Instant::now();
    while handed(world, after) == 0 {
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the message after {owed} was not given: {:?}; {screen}",
            world
                .runs_of(PLACE)
                .iter()
                .map(|r| r.received.clone())
                .collect::<Vec<_>>()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    world.settle();
    assert_eq!(handed(world, after), 1, "{after} is given once");
}

/// The resume, and one message after the one that is owed, which is given and answered: nothing was blocked.
fn resumed_and_not_blocked(world: &mut World, owed: &str, held: bool) {
    let second = resume_for(world, 2);
    if held {
        world
            .wait_event(PLACE, "turn-begun", 1)
            .unwrap_or_else(|e| panic!("{e:?}: {owed} was not given; {}", second.screen()));
        world.agent(PLACE).end_turn().expect("ended");
    }
    the_message_after_is_given(world, owed, &second.screen());
}

/// The runner is stopped before the daemon's post reaches it, and is killed: the run never heard of the message, so it is owed, and the
/// next run is given it, once. Nothing starts by itself for her worker.
#[test]
fn a_runner_killed_before_the_run_heard_of_a_message_leaves_it_owed_and_the_resume_gives_it_once() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    let all = runner_and_command(&world, &terminal);
    World::signal(&all, libc::SIGSTOP);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    World::signal(&all, libc::SIGKILL);
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a runner that was killed is left running"
    );
    waits_to_rest(&mut world);
    assert_eq!(world.agent(PLACE).events_of("start").len(), 1);
    assert_eq!(handed(&world, "check the tests"), 0);
    let second = resume_for(&mut world, 2);
    world
        .wait_event(PLACE, "turn-begun", 1)
        .unwrap_or_else(|e| panic!("{e:?}: it was not given; {}", second.screen()));
    assert_eq!(handed(&world, "check the tests"), 1);
    world.agent(PLACE).end_turn().expect("ended");
    world.wait_event(PLACE, "turn-ended", 1).expect("answered");
}

/// The runner has written the message into the program's socket and is killed before it has said so; the program was stopped and never
/// read it, so its conversation does not hold it. The next run gives it once.
#[test]
fn a_runner_killed_after_writing_to_a_program_that_never_read_it_leaves_it_owed_and_the_resume_gives_it_once(
) {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    let all = runner_and_command(&world, &terminal);
    world.d.moments.hold("hand-over-after-write").expect("held");
    World::signal(&[agent], libc::SIGSTOP);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world
        .d
        .wait_held("hand-over-after-write", 1)
        .expect("the runner is held with the message written");
    World::signal(&all, libc::SIGKILL);
    World::signal(&[agent], libc::SIGKILL);
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    assert_eq!(handed(&world, "check the tests"), 0, "the program read it");
    waits_to_rest(&mut world);
    let second = resume_for(&mut world, 2);
    world
        .wait_event(PLACE, "turn-begun", 1)
        .unwrap_or_else(|e| panic!("{e:?}: it was not given; {}", second.screen()));
    assert_eq!(handed(&world, "check the tests"), 1);
}

/// The runner has written the message, the program has taken it up (its conversation holds it, in a turn that is open), and the runner is
/// killed before it has said that it gave it. The next run does not give it again.
#[test]
fn a_runner_killed_between_giving_a_message_and_saying_so_does_not_give_it_again_and_blocks_nothing(
) {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    let all = runner_and_command(&world, &terminal);
    world.d.moments.hold("hand-over-after-write").expect("held");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world
        .d
        .wait_held("hand-over-after-write", 1)
        .expect("the runner is held with the message written");
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("the program has taken it up");
    World::signal(&all, libc::SIGKILL);
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
    waits_to_rest(&mut world);
    resumed_and_not_blocked(&mut world, "check the tests", false);
    assert_eq!(
        handed(&world, "check the tests"),
        1,
        "the conversation held it, and it was given again: {:?}",
        world
            .runs_of(PLACE)
            .iter()
            .map(|r| r.received.clone())
            .collect::<Vec<_>>()
    );
}

/// The daemon is killed after it took the message and while the runner, stopped, has not heard of it: a new daemon brings the message
/// again, and the run that wakes hears it twice and gives it once.
#[test]
fn a_daemon_killed_after_it_took_a_message_and_before_the_stopped_runner_heard_it_gives_it_once() {
    let mut world = world();
    let (terminal, _agent) = running(&mut world);
    idle(&mut world);
    let all = runner_and_command(&world, &terminal);
    World::signal(&all, libc::SIGSTOP);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    kill_the_daemon(&mut world);
    World::signal(&all, libc::SIGCONT);
    // A command starts a daemon again: its policy brings the message again to the run that lives.
    world.cmd("ctxloom worker list").expect("the list");
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("the message is given");
    world.settle();
    assert_eq!(handed(&world, "check the tests"), 1);
    assert_eq!(world.agent(PLACE).events_of("turn-begun").len(), 1);
}

/// The daemon is killed between the runner's giving and its saying so: what the runner reports waits in its own store, and the message
/// is neither lost nor given again when a daemon is back.
#[test]
fn a_daemon_killed_between_the_giving_and_the_report_of_it_leaves_the_message_given_once_and_answered(
) {
    let mut world = world();
    let (_terminal, _agent) = running(&mut world);
    idle(&mut world);
    world.d.moments.hold("hand-over-after-write").expect("held");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world
        .d
        .wait_held("hand-over-after-write", 1)
        .expect("the runner is held with the message written");
    kill_the_daemon(&mut world);
    world
        .d
        .moments
        .release("hand-over-after-write")
        .expect("released");
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("the program took it up");
    world.agent(PLACE).write("the tests pass").expect("written");
    world.agent(PLACE).end_turn().expect("ended");
    world.wait_event(PLACE, "turn-ended", 1).expect("answered");
    // A command starts the daemon again; the reports of the run reach it, in their order. The list says "idle" from the run's beginning, before
    // the report of the turn has come: what is waited for is the turn itself, in the transcript, and then the list.
    world.cmd("ctxloom worker list").expect("the list");
    let began = std::time::Instant::now();
    loop {
        let said = world
            .d
            .run(&[
                "worker".into(),
                "transcript".into(),
                "show".into(),
                WORKER.into(),
            ])
            .expect("ran");
        if said.said().matches("the tests pass").count() == 1 {
            break;
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the turn is not read: {}",
            said.said()
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let began = std::time::Instant::now();
    loop {
        let row = world.worker_row(WORKER).expect("listed");
        if row.kind == "idle" {
            break;
        }
        assert!(
            began.elapsed() < next_acceptance::agent_handle::deadline(),
            "the worker is {:?}, not idle",
            row.kind
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    all_there_after_the_daemon_came_back(&mut world, 1);
    assert_eq!(handed(&world, "check the tests"), 1);
    // Answered: it is not owed any more, so a kill of the runner now and a resume give it nothing.
    assert_eq!(world.agent(PLACE).events_of("turn-begun").len(), 1);
}

/// The daemon, her command and the agent are all killed while the runner is held between the giving and the report of it, with the
/// program in the turn on the message: the next run does not give it again, and the message after it is given.
#[test]
fn everything_killed_between_the_giving_and_the_report_of_it_does_not_give_the_message_again() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    idle(&mut world);
    world.d.moments.hold("hand-over-after-write").expect("held");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world
        .d
        .wait_held("hand-over-after-write", 1)
        .expect("the runner is held with the message written");
    world
        .wait_event(PLACE, "turn-begun", 1)
        .expect("the program took it up");
    let supervisors: Vec<u32> = world.d.runs("supervise").iter().map(|p| p.pid).collect();
    World::signal(&supervisors, libc::SIGKILL);
    for pid in &supervisors {
        assert!(world
            .d
            .wait_gone(*pid, next_acceptance::agent_handle::deadline()));
    }
    let mut all: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    all.extend(runner_and_command(&world, &terminal));
    all.push(agent);
    World::signal(&all, libc::SIGKILL);
    for pid in all {
        assert!(
            world
                .d
                .wait_gone(pid, next_acceptance::agent_handle::deadline()),
            "the process {pid} did not die"
        );
    }
    world.cmd("ctxloom worker list").expect("the list");
    waits_for_the_list_to_say_stopped(&mut world);
    resumed_and_not_blocked(&mut world, "check the tests", false);
    assert_eq!(handed(&world, "check the tests"), 1);
}

/// What was assumed of a run that is over: the daemon's policy is told "refused" for a message sent to a run that has ended, with the
/// daemon killed in between. The message is owed; nothing starts by itself for her worker (a refused post starts no session that was
/// stopped); the resume gives it once.
#[test]
fn a_message_sent_to_a_run_that_is_over_while_the_daemon_is_killed_is_owed_and_nothing_starts_by_itself(
) {
    let mut world = world();
    rested(&mut world);
    kill_the_daemon(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    kill_the_daemon(&mut world);
    world.cmd("ctxloom worker list").expect("the list");
    waits_for_the_list_to_say_stopped(&mut world);
    world.settle();
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "a start by itself"
    );
    let second = resume_for(&mut world, 2);
    world
        .wait_event(PLACE, "turn-begun", 1)
        .unwrap_or_else(|e| panic!("{e:?}: it was not given; {}", second.screen()));
    assert_eq!(handed(&world, "check the tests"), 1);
}

/// A steer goes into the turn that runs: the program reads it inside that turn, at her terminal as in a child.
#[test]
fn a_steer_sent_to_her_worker_in_a_turn_is_given_to_the_agent_in_that_turn() {
    let mut world = world();
    let (_terminal, _agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"read the plan\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} steer \"and the docs\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "joined", 1).unwrap_or_else(|e| {
        panic!(
            "{e:?}: the run said: {:?}; the list: {:?}",
            run_logs(&world),
            world.worker_row(WORKER)
        )
    });
}

/// RUN-TERMINAL-007 with the stand-in (the scenario itself is a probe of the real program): Esc ends the turn by the hook `Interrupt`, and
/// the wake that waits is given in a turn of its own, at once; what the turn had taken is not given again.
#[test]
fn esc_at_her_terminal_ends_the_turn_and_the_wake_that_waits_is_given_and_nothing_again() {
    let mut world = world();
    let (_terminal, _agent) = running(&mut world);
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"check the tests\""
        ))
        .expect("sent");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    world
        .cmd(&format!(
            "ctxloom worker send {WORKER} wake \"now the docs\""
        ))
        .expect("sent");
    world
        .agent(PLACE)
        .order(&json!({"op":"esc"}))
        .expect("ordered");
    world
        .wait_event(PLACE, "turn-begun", 2)
        .unwrap_or_else(|e| panic!("{e:?}: the wake that waited was not given after Esc"));
    assert_eq!(handed(&world, "now the docs"), 1);
    world.settle();
    assert_eq!(handed(&world, "check the tests"), 1);
    assert_eq!(handed(&world, "now the docs"), 1);
}

/// An urgent message ends the turn at its next point and is the next turn, and an interrupt is given as the urgent one at a terminal, which
/// cannot cut a running tool: each is one write, and neither waits for the turn's end like a wake.
#[test]
fn an_urgent_message_and_an_interrupt_at_her_terminal_end_the_turn_and_begin_the_next() {
    for way in ["urgent", "interrupt"] {
        let mut world = world();
        let (_terminal, _agent) = running(&mut world);
        world
            .cmd(&format!(
                "ctxloom worker send {WORKER} wake \"check the tests\""
            ))
            .expect("sent");
        world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
        world
            .cmd(&format!(
                "ctxloom worker send {WORKER} {way} \"now the docs\""
            ))
            .expect("sent");
        world
            .wait_event(PLACE, "turn-begun", 2)
            .unwrap_or_else(|e| panic!("{way}: {e:?}: waited for the turn's end like a wake"));
        assert_eq!(handed(&world, "now the docs"), 1, "{way}");
    }
}
