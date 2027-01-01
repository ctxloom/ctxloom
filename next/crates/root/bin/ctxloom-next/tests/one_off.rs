//! A one-off request as a real process against a real daemon and bus, with the stand-in agent: what ends it from outside. Every
//! process a test starts is ended by the test's world, also when it fails.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it signals the processes of its own home"
)]

use next_acceptance::world::World;
use serde_json::json;

const AGENT: &str = "one-off";

/// A one-off request whose agent is held in its turn.
fn held() -> World {
    let mut world = World::new();
    // A request that names no role runs the role `default`.
    world.role("default");
    world.plan(AGENT)["held"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run --one-shot "check the tests""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    world
}

fn ended_by(signal: i32) -> (Option<i32>, String, u32) {
    let mut world = held();
    let pid = world.started[0].pid();
    let agent = world
        .runs_of(AGENT)
        .last()
        .map(|r| u32::try_from(r.pid).expect("a pid"))
        .expect("the agent started");
    World::signal(&[pid], signal);
    let ran = world.started[0].wait();
    assert!(
        world
            .d
            .wait_gone(agent, next_acceptance::agent_handle::deadline()),
        "the agent of the request is left behind"
    );
    (ran.code, ran.said(), agent)
}

#[test]
fn ctrl_c_ends_the_request_and_its_agent_with_the_code_of_the_signal() {
    let (code, said, _) = ended_by(libc::SIGINT);
    assert_eq!(code, Some(130), "{said}");
    assert!(
        said.contains("worker-cli-interrupted") || said.contains("signal 2"),
        "{said}"
    );
}

#[test]
fn a_closed_terminal_ends_it_the_same_way_with_its_own_code() {
    let (code, said, _) = ended_by(libc::SIGHUP);
    assert_eq!(code, Some(129), "{said}");
}

#[test]
fn a_terminate_ends_it_too() {
    let (code, said, _) = ended_by(libc::SIGTERM);
    assert_eq!(code, Some(143), "{said}");
}

/// The agent answers `text` and ends its turn, at the test's word.
fn answers(world: &World, text: &str) {
    let agent = world.agent(AGENT);
    agent
        .order(&json!({"op":"write","text":text}))
        .expect("written");
    world.wait_event(AGENT, "wrote", 1).expect("wrote");
    agent.order(&json!({"op":"end"})).expect("ended");
}

fn kill(world: &World, pids: &[u32]) {
    World::signal(pids, libc::SIGKILL);
    for pid in pids {
        assert!(
            world
                .d
                .wait_gone(*pid, next_acceptance::agent_handle::deadline()),
            "{pid} is still there"
        );
    }
}

#[test]
fn a_turn_that_the_provider_failed_ends_the_request_with_the_code_of_a_failure_and_says_what_the_provider_said(
) {
    let mut world = held();
    world
        .agent(AGENT)
        .order(&json!({"op":"fail","status":500}))
        .expect("ordered");
    let ran = world.started[0].wait();
    assert_eq!(ran.stdout, "", "no answer is printed");
    assert!(
        matches!(ran.code, Some(code) if code != 0 && code < 128),
        "{:?} {}",
        ran.code,
        ran.said()
    );
    assert!(
        ran.stderr.contains("worker-cli-one-off-failed"),
        "{}",
        ran.said()
    );
    assert!(ran.stderr.contains("the provider failed"), "{}", ran.said());
}

#[test]
fn a_daemon_killed_in_its_turn_and_back_before_its_end_gets_the_record_and_the_answer_is_printed() {
    let mut world = held();
    let daemons: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    assert!(!daemons.is_empty());
    kill(&world, &daemons);
    // The supervisor starts it again after its wait, which is on ctxloom's clock; `daemon start` waits until it serves.
    world
        .pass(std::time::Duration::from_secs(600))
        .expect("the supervisor waits on the clock");
    world.cmd("ctxloom daemon start").expect("a daemon");
    assert!(world.last().expect("ran").succeeded());
    answers(&world, "the tests pass");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(ran.stdout, "the tests pass\n");
    assert!(
        !ran.stderr.contains("daemon is away"),
        "its record reached the daemon: {}",
        ran.stderr
    );
}

/// The logs that the runners of the home's runs have written: a file beside each run's store, named like it (RUN-TERMINAL-005).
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
fn a_daemon_that_is_away_and_back_while_the_request_runs_writes_nothing_of_the_connection_to_its_terminal_and_the_log_of_the_run_has_it(
) {
    let mut world = held();
    let daemons: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    assert!(!daemons.is_empty());
    kill(&world, &daemons);
    // The agent answers while the daemon is away: what the run records of it waits for the daemon, and the runner has that to say.
    world
        .agent(AGENT)
        .order(&json!({"op":"write","text":"the tests pass"}))
        .expect("written");
    world.wait_event(AGENT, "wrote", 1).expect("wrote");
    world
        .agent(AGENT)
        .order(&json!({"op":"end"}))
        .expect("ended");
    wait_for_the_log(&world);
    world
        .pass(std::time::Duration::from_secs(600))
        .expect("the supervisor waits on the clock");
    world.cmd("ctxloom daemon start").expect("a daemon");
    assert!(world.last().expect("ran").succeeded());
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(ran.stdout, "the tests pass\n");
    // What a start goes without is said before the program starts, and is hers; nothing of the connection is said while it runs.
    assert!(
        ran.stderr.lines().all(|line| line.starts_with("note: ")),
        "nothing of ctxloom's own connection is written to her terminal: {}",
        ran.stderr
    );
    // The log is beside the run's store, named like it, and holds what the runner said of the daemon that was away.
    let logs = run_logs(&world);
    assert_eq!(logs.len(), 1, "a log beside the run's store: {logs:?}");
    assert!(
        logs[0]
            .0
            .file_name()
            .is_some_and(|n| n.to_string_lossy().ends_with(".1.log")),
        "named like the run's store: {:?}",
        logs[0].0
    );
    assert!(
        !logs[0].1.is_empty() && logs[0].1.lines().all(|line| line.starts_with("runner: ")),
        "{:?}",
        logs[0].1
    );
}

/// The agent is up and in its turn, and the daemon has not yet been told that it started: the daemon is stopped (not ended) while the
/// runner launches the program, and ended after.
fn held_before_the_daemon_is_told() -> World {
    let mut world = World::new();
    world.role("default");
    world.plan(AGENT)["held"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world.d.moments.hold("start-before-launch").expect("held");
    world
        .start_cmd(r#"ctxloom run --one-shot "check the tests""#)
        .expect("started");
    world
        .d
        .moments
        .wait_held("start-before-launch", 1)
        .expect("the runner is at its launch");
    let daemons: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    assert!(!daemons.is_empty());
    World::signal(&daemons, libc::SIGSTOP);
    world
        .d
        .moments
        .release("start-before-launch")
        .expect("released");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    kill(&world, &daemons);
    world
}

/// The start's own time (120 s, `START_WITHIN`) runs out while the daemon is away, and a daemon that comes back finds it passed for a run
/// whose agent is up and whose start it was never told. The alarm comes late, which is no evidence (SESSION-START-001): the time begins
/// anew, and the request's own report comes before the new end.
#[test]
fn a_daemon_that_was_away_from_before_the_start_was_told_until_after_the_time_of_a_start_does_not_end_the_request_that_lives(
) {
    let mut world = held_before_the_daemon_is_told();
    world
        .pass(std::time::Duration::from_secs(600))
        .expect("the supervisor waits on the clock");
    world.cmd("ctxloom daemon start").expect("a daemon");
    assert!(world.last().expect("ran").succeeded());
    answers(&world, "the tests pass");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(ran.stdout, "the tests pass\n");
}

#[test]
fn a_daemon_that_is_not_back_does_not_hold_the_request_and_it_says_that_the_record_was_not_told() {
    let mut world = held();
    // Neither the daemon nor its supervisor: nothing starts it again.
    let mut gone: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    gone.extend(world.d.runs("supervise").iter().map(|p| p.pid));
    kill(&world, &gone);
    answers(&world, "the tests pass");
    let pid = world.started[0].pid();
    assert!(
        world.d.wait_gone(pid, std::time::Duration::from_secs(60)),
        "the request hangs for a daemon that is away"
    );
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(ran.stdout, "the tests pass\n");
    assert!(ran.stderr.contains("the daemon is away"), "{}", ran.stderr);
    assert!(
        ran.stderr.contains("not told to the daemon"),
        "{}",
        ran.stderr
    );
}

/// The request from standard input, as a real process reads it.
fn with_stdin(world: &mut World, input: &[u8]) -> std::process::Output {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    // A command of the home first: it lays out the project and the files of the home.
    world.cmd("ctxloom config show").expect("ran");
    let mut child = Command::new(env!("CARGO_BIN_EXE_ctxloom-next"))
        .args(["run", "--one-shot", "-"])
        .env_clear()
        .envs(world.d.env())
        .current_dir(&world.d.project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("started");
    let mut stdin = child.stdin.take().expect("piped");
    let input = input.to_vec();
    // A request larger than a pipe holds is written while the program reads: the writer is a thread of its own.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = child.wait_with_output().expect("ended");
    let _ = writer.join();
    out
}

#[test]
fn an_empty_standard_input_and_one_over_the_limit_are_refused_with_a_sentence_and_code_2() {
    let mut world = World::new();
    world.role("default");
    let empty = with_stdin(&mut world, b"\n");
    assert_eq!(empty.status.code(), Some(2), "{empty:?}");
    assert!(String::from_utf8_lossy(&empty.stderr).contains("worker-cli-no-request"));
    let large = with_stdin(&mut world, &vec![b'x'; 2 * 1024 * 1024]);
    let said = String::from_utf8_lossy(&large.stderr).into_owned();
    assert_eq!(large.status.code(), Some(2), "{said}");
    assert!(said.contains("worker-cli-too-large"), "{said}");
    // Nothing was started: no agent of the request ever began.
    assert!(world.agent(AGENT).events_of("start").is_empty());
}

#[test]
fn a_one_off_request_says_at_its_start_what_the_project_holds_back_and_what_it_gives() {
    let mut world = World::new();
    world.d.library.fragment("house", "naming", "NAMING");
    world
        .d
        .library
        .servers
        .push(("house".to_owned(), "search".to_owned()));
    world.d.library.role("default", &["house"]);
    world.d.ensure_project();
    world.role("default");
    world.d.library_roles.push("default".to_owned());
    world.d.library.write(&world.d.project);
    world.plan(AGENT)["held"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run --one-shot "check the tests""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    answers(&world, "the tests pass");
    let ran = world.started[0].wait();
    assert_eq!(ran.stdout, "the tests pass\n", "{}", ran.said());
    // The project is not trusted: the server is held back and named, and the answer alone is on the standard output.
    assert!(
        ran.stderr.contains("note: ")
            && ran.stderr.contains("server search")
            && ran.stderr.contains("held back"),
        "{}",
        ran.stderr
    );
}

#[test]
fn guidance_that_the_library_gained_during_a_request_reaches_its_agent_through_a_hook_as_before() {
    let mut world = World::new();
    world.d.library.fragment("house", "naming", "NAMING");
    world.d.library.role("scribe", &["house"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    world.plan(AGENT)["held"] = json!(true);
    world.plan(AGENT)["hooks"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run scribe --one-shot "check the tests""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    // The person writes one more fragment of the role while its agent works: the next hook of the agent's prompt gives it.
    world.d.library.fragment("house", "tasks", "EXTRA-GUIDANCE");
    world.d.library.write(&world.d.project);
    world
        .agent(AGENT)
        .order(&json!({"op":"hook","event":"UserPromptSubmit","payload":{}}))
        .expect("ordered");
    world
        .wait_event(AGENT, "given", 1)
        .expect("the agent was given what the library gained");
    let given = world
        .agent(AGENT)
        .events_of("given")
        .iter()
        .map(|e| e["text"].to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(given.contains("EXTRA-GUIDANCE"), "{given}");
    assert!(
        !given.contains("NAMING"),
        "what the agent had is not given again: {given}"
    );
    world
        .agent(AGENT)
        .order(&json!({"op":"end"}))
        .expect("ended");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
}

// ---- guidance that changes while the agent runs (RUN-FEED-016 to -018, RUN-LIFE-001): a hook of the stand-in, as Claude calls it

/// A request whose agent is held in a turn, with the role `scribe` that has the fragments `naming` and `errors` of the bundle `house`.
fn guided(texts: &[(&str, &str)]) -> World {
    let mut world = World::new();
    for (name, text) in texts {
        world.d.library.fragment("house", name, text);
    }
    world.d.library.role("scribe", &["house"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    world.plan(AGENT)["held"] = json!(true);
    world.plan(AGENT)["hooks"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run scribe --one-shot "check the tests""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    world
}

/// The person edits the text of a fragment of the library while the agent works.
fn edit_fragment(world: &mut World, name: &str, text: &str) {
    for fragment in world.d.library.bundle("house").iter_mut() {
        if fragment.name == name {
            fragment.text = text.to_owned();
        }
    }
    world.d.library.write(&world.d.project);
}

/// The agent's hook is called, as it is at a prompt (`after` a tool's call if `event` says so), and what it was given by it, in all.
fn hook(world: &World, event: &str) {
    let before = world.agent(AGENT).events_of("hooked").len();
    world
        .agent(AGENT)
        .order(&json!({"op":"hook","event":event,"payload":{}}))
        .expect("ordered");
    world
        .wait_event(AGENT, "hooked", before + 1)
        .expect("the hook is done");
}

/// What the agent was given by hooks, each text, in order.
fn given(world: &World) -> Vec<String> {
    world
        .agent(AGENT)
        .events_of("given")
        .iter()
        .filter(|e| e["by"] == "hook")
        .map(|e| e["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn wait_given(world: &World, count: usize) -> Vec<String> {
    world
        .wait_event(AGENT, "given", count)
        .unwrap_or_else(|_| panic!("the agent was given {count} texts: {:?}", given(world)));
    given(world)
}

#[test]
fn a_changed_fragment_is_told_with_the_words_that_its_earlier_text_no_longer_holds_and_told_once() {
    let mut world = guided(&[("naming", "NAMING ONE"), ("errors", "ERRORS")]);
    edit_fragment(&mut world, "naming", "NAMING TWO");
    hook(&world, "UserPromptSubmit");
    let told = wait_given(&world, 1);
    assert!(
        told[0].starts_with(
            "[ctxloom] Every earlier text of the guidance block \"house#naming\" no longer holds. This one replaces it:"
        ),
        "{told:?}"
    );
    assert!(
        told[0].contains("NAMING TWO") && !told[0].contains("ERRORS"),
        "{told:?}"
    );
    // The next prompt: nothing more, it was told once. (A third hook that is answered with something would be a second text.)
    hook(&world, "UserPromptSubmit");
    assert_eq!(given(&world).len(), 1, "{:?}", given(&world));
    world
        .agent(AGENT)
        .order(&json!({"op":"end"}))
        .expect("ended");
    assert_eq!(world.started[0].wait().code, Some(0));
}

#[test]
fn a_fragment_taken_out_of_the_role_is_told_to_no_longer_hold_and_nothing_replaces_it() {
    let mut world = guided(&[("naming", "NAMING"), ("errors", "ERRORS")]);
    world
        .d
        .library
        .bundle("house")
        .retain(|f| f.name != "errors");
    world.d.library.write(&world.d.project);
    // The fixture writes the fragments that it has and does not take a file away.
    std::fs::remove_file(
        world
            .d
            .project
            .join(".ctxloom/content/bundles/v2/house/fragments/errors.md"),
    )
    .expect("the fragment is taken out of the role's bundle");
    hook(&world, "UserPromptSubmit");
    let told = wait_given(&world, 1);
    assert_eq!(
        told[0],
        "[ctxloom] The guidance block \"house#errors\" no longer holds. Nothing replaces it."
    );
    world
        .agent(AGENT)
        .order(&json!({"op":"end"}))
        .expect("ended");
    assert_eq!(world.started[0].wait().code, Some(0));
}

#[test]
fn a_library_that_cannot_be_read_now_takes_nothing_away_and_says_nothing() {
    let mut world = guided(&[("naming", "NAMING"), ("errors", "ERRORS")]);
    // The project's library is gone from under the agent: what cannot be read is not removed.
    std::fs::remove_dir_all(world.d.project.join(".ctxloom")).expect("removed");
    hook(&world, "UserPromptSubmit");
    assert!(given(&world).is_empty(), "{:?}", given(&world));
    world
        .agent(AGENT)
        .order(&json!({"op":"end"}))
        .expect("ended");
    assert_eq!(world.started[0].wait().code, Some(0));
}

#[test]
fn what_a_compaction_took_comes_again_after_the_next_tool_call_and_the_other_changes_wait_for_the_next_prompt(
) {
    let mut world = guided(&[("naming", "NAMING ONE"), ("errors", "ERRORS ONE")]);
    edit_fragment(&mut world, "naming", "NAMING TWO");
    hook(&world, "UserPromptSubmit");
    assert_eq!(wait_given(&world, 1).len(), 1);
    // The turn goes on, and "errors" changes; a compaction takes what hooks gave.
    edit_fragment(&mut world, "errors", "ERRORS TWO");
    world
        .agent(AGENT)
        .order(&json!({"op":"compact"}))
        .expect("compacted");
    hook(&world, "PostToolUse");
    let told = wait_given(&world, 2);
    assert!(
        told[1].contains("NAMING TWO") && !told[1].contains("ERRORS"),
        "{told:?}"
    );
    hook(&world, "PostToolUse");
    assert_eq!(
        given(&world).len(),
        2,
        "nothing more at the second tool call"
    );
    // The next prompt: the other change, and not the first again.
    hook(&world, "UserPromptSubmit");
    let told = wait_given(&world, 3);
    assert!(
        told[2].contains("ERRORS TWO") && !told[2].contains("NAMING"),
        "{told:?}"
    );
    world
        .agent(AGENT)
        .order(&json!({"op":"end"}))
        .expect("ended");
    assert_eq!(world.started[0].wait().code, Some(0));
}

#[test]
fn a_text_too_long_for_one_answer_comes_in_parts_one_with_each_prompt() {
    let long = "w".repeat(25_000);
    let mut world = guided(&[("naming", "NAMING ONE")]);
    edit_fragment(&mut world, "naming", &long);
    for n in 1..=3 {
        hook(&world, "UserPromptSubmit");
        let told = wait_given(&world, n);
        assert!(
            told[n - 1].chars().count() <= 10_000,
            "{}",
            told[n - 1].chars().count()
        );
    }
    let told = given(&world);
    assert!(
        told[0].contains("NOT IN FORCE YET: piece 1 of 3"),
        "{}",
        &told[0][..200]
    );
    assert!(told[1].contains("NOT IN FORCE YET: piece 2 of 3"));
    assert!(told[2].contains("Piece 3 of 3 of the guidance block \"house#naming\""));
    hook(&world, "UserPromptSubmit");
    assert_eq!(given(&world).len(), 3, "nothing after the last part");
    world
        .agent(AGENT)
        .order(&json!({"op":"end"}))
        .expect("ended");
    assert_eq!(world.started[0].wait().code, Some(0));
}
