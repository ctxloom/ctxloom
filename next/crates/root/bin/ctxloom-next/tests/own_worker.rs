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

/// Keeps the stores of the daemon and the runs for a look at what a test that failed left (the directory is removed with the test).
fn keep(world: &World, name: &str) {
    let to = format!("/tmp/claude-1000/f1a/keep-{name}");
    let _ = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            "rm -rf {to}; mkdir -p {to}; cp -r {0}/daemon {0}/workers {to}/",
            world.d.data.display()
        ))
        .output();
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
        .unwrap_or_else(|e| {
            keep(&world, "message");
            panic!("{e:?}; her terminal: {}", terminal.screen())
        });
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

#[test]
fn a_terminal_closed_right_after_a_typed_clear_ends_the_agent_and_the_resume_goes_on() {
    let mut world = world();
    let (mut terminal, agent) = running(&mut world);
    terminal.type_line("/clear").expect("typed");
    world.wait_event(PLACE, "cleared", 1).expect("cleared");
    // No wait for the list: the hang-up may come before or after the run that goes on has begun.
    terminal.hang_up();
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of a closed terminal is left running"
    );
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    world.wait_event(PLACE, "ready", 2).unwrap_or_else(|e| {
        keep(&world, "hangup");
        panic!("{e:?}; the resume showed: {}", second.screen())
    });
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
fn ctrl_c_is_the_programs_and_does_not_end_her_command() {
    let mut world = world();
    let (terminal, agent) = running(&mut world);
    World::signal(&[terminal.child.id()], libc::SIGINT);
    // Nothing comes of it that an event could be waited for: the one wait of this test is the harness's own, for an absence.
    world.settle();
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
    let ran = terminal.peek().expect("it ended");
    assert_eq!(ran.code, Some(128 + libc::SIGTERM), "{}", ran.said());
    assert!(
        ran.said()
            .contains("ctxloom worker resume amber-quiet-heron"),
        "{}",
        ran.said()
    );
}

#[test]
fn a_second_terminal_is_refused_at_once_saying_that_the_worker_is_in_use() {
    let mut world = world();
    let (_first, _agent) = running(&mut world);
    let second = world
        .d
        .terminal(&["worker".into(), "resume".into(), WORKER.into()])
        .expect("a terminal");
    assert!(world
        .d
        .wait_gone(second.child.id(), next_acceptance::agent_handle::deadline()));
    let ran = second.peek().expect("it ended");
    assert_eq!(ran.code, Some(1), "{}", ran.said());
    assert!(ran.said().contains("in use"), "{}", ran.said());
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
    let ran = terminal.peek().expect("it ended");
    assert_eq!(ran.code, Some(128 + libc::SIGKILL), "{}", ran.said());
    assert!(ran.said().contains("worker resume"), "{}", ran.said());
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
    let ran = resume.peek().expect("it ended");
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
    let (_terminal, agent) = running(&mut world);
    idle(&mut world);
    world
        .cmd(&format!("ctxloom worker clear {WORKER}"))
        .expect("cleared");
    assert!(world
        .d
        .wait_gone(agent, next_acceptance::agent_handle::deadline()));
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
