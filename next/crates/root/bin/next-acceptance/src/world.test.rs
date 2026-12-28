use serde_json::json;

use super::*;

#[test]
fn a_command_line_is_split_as_a_shell_splits_it() {
    assert_eq!(
        split_words(r#"ctxloom worker send brisk-copper-moth wake "check the tests" --id m1"#)
            .expect("words"),
        [
            "ctxloom",
            "worker",
            "send",
            "brisk-copper-moth",
            "wake",
            "check the tests",
            "--id",
            "m1"
        ]
    );
    assert_eq!(
        split_words("a 'b c' \"\"").expect("words"),
        ["a", "b c", ""]
    );
    assert!(split_words("a 'b").is_none());
}

fn event(pid: u64, ev: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut e = json!({"pid": pid, "ev": ev});
    for (k, v) in extra.as_object().expect("object") {
        e[k] = v.clone();
    }
    e
}

#[test]
fn the_lives_of_an_agent_are_told_apart_by_its_starts_and_each_has_what_it_was_given() {
    let events = vec![
        event(10, "start", json!({"args": ["-p"]})),
        event(10, "guidance", json!({"text": "be kind"})),
        event(10, "received", json!({"text": "check the tests"})),
        event(10, "turn-begun", json!({"texts": ["check the tests"]})),
        event(10, "exiting", json!({})),
        event(20, "start", json!({"args": ["--resume", "S1"]})),
        event(20, "received", json!({"text": "now the docs"})),
    ];
    let runs = runs_from(&events);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].received, ["check the tests"]);
    assert_eq!(runs[0].guidance, ["be kind"]);
    assert!(runs[0].exited && !runs[1].exited);
    assert_eq!(runs[1].received, ["now the docs"]);
    assert_eq!(runs[1].args, ["--resume", "S1"]);
}

#[test]
fn a_scenario_whose_program_does_not_exist_ends_at_its_first_worker_for_want_of_a_daemon() {
    let mut world = World::new();
    // The program is put out of reach: since `ctxloom-next` has its commands, `run` meets a daemon where it is found.
    world
        .d
        .set_program(std::path::PathBuf::from("/nonexistent/ctxloom-next"));
    let failure = world.start_own("amber-quiet-heron", "developer");
    // Whether the program is built decides the first word; either way nothing runs, and that is said, quickly.
    let failure = failure.expect_err("no program, no worker");
    assert_eq!(failure.why, Why::NoDaemon, "{failure}");
}

// --- a wait ends at once when the command that was to bring it about has ended with an error ------------------------------------------------

/// A program that fails, as a file of the test's own.
#[allow(
    clippy::disallowed_methods,
    reason = "a test crate: the fake program is a file of the test's own"
)]
fn failing_program(world: &World, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = world.d.root().join("fails");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("the fake program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("executable");
    path
}

fn quickly<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let began = std::time::Instant::now();
    let done = f();
    assert!(
        began.elapsed() < crate::agent_handle::deadline() / 2,
        "{what} waited out its deadline"
    );
    done
}

/// A worker started on a terminal whose command ends with an error is not waited for: the failure quotes the command's exit
/// code and what it said.
#[test]
fn a_wait_for_an_agent_ends_at_once_when_its_terminal_command_ended_with_an_error() {
    let mut world = World::new();
    let program = failing_program(&world, "echo 'no such role' >&2\nexit 1");
    world.d.set_program(program);
    let failure = quickly("the wait", || {
        world.start_own("amber-quiet-heron", "developer")
    })
    .expect_err("the command failed");
    let said = failure.to_string();
    assert!(said.contains("ended with exit code 1"), "{said}");
    assert!(said.contains("no such role"), "{said}");
    assert!(said.contains("run developer"), "{said}");
}

/// The same for a command that was started and goes on, and for one that ran to its end and whose answer no step looked at.
#[test]
fn a_wait_ends_at_once_for_a_started_command_and_for_a_command_not_looked_at() {
    let mut world = World::new();
    let program = failing_program(&world, "echo 'refused' >&2\nexit 2");
    world.d.set_program(program);
    world
        .start_cmd("ctxloom worker send x-y wake hi")
        .expect("started");
    // The process may not have ended yet: a wait that begins before it ends ends when it does, not at the deadline.
    let failure = quickly("the wait", || {
        world.wait_event("amber-quiet-heron", "ready", 1)
    })
    .expect_err("the command failed");
    assert!(failure.to_string().contains("exit code 2"), "{failure}");

    let mut world = World::new();
    let program = failing_program(&world, "echo 'refused' >&2\nexit 1");
    world.d.set_program(program);
    world.cmd("ctxloom worker send x-y wake hi").expect("ran");
    let failure = quickly("the wait", || world.wait_event("x-y", "received", 1))
        .expect_err("the command failed");
    assert!(
        failure.to_string().contains(
            "`ctxloom-next worker send x-y wake hi --format text` ended with exit code 1"
        ),
        "{failure}"
    );

    // A command whose answer a step has read is a command whose failure the scenario meant: the wait is not ended by it.
    let mut world = World::new();
    let program = failing_program(&world, "exit 1");
    world.d.set_program(program);
    world.cmd("ctxloom worker send x-y wake hi").expect("ran");
    let _ = world.last();
    assert!(world.failed_command().is_none());
}

/// A failure that says the program has no such command is "not built", and one that ran and failed is a wrong answer.
#[test]
fn the_reason_of_such_a_failure_is_not_built_or_wrong_by_what_the_command_said() {
    let mut world = World::new();
    let program = failing_program(
        &world,
        "echo \"error: unrecognized subcommand 'run'\" >&2\nexit 2",
    );
    world.d.set_program(program);
    let failure = quickly("the wait", || {
        world.start_own("amber-quiet-heron", "developer")
    })
    .expect_err("the command failed");
    assert_eq!(failure.why, Why::NotBuilt, "{failure}");
    let mut world = World::new();
    let program = failing_program(&world, "echo 'boom' >&2\nexit 1");
    world.d.set_program(program);
    let failure = quickly("the wait", || {
        world.start_own("amber-quiet-heron", "developer")
    })
    .expect_err("the command failed");
    assert_eq!(failure.why, Why::Wrong, "{failure}");
}

#[test]
fn a_scenario_that_moves_the_clock_ends_when_a_worker_was_started_more_than_forty_times() {
    assert!(super::runs_within_bounds("brisk-copper-moth", 21).is_ok());
    assert!(super::runs_within_bounds("brisk-copper-moth", 40).is_ok());
    let failure = super::runs_within_bounds("brisk-copper-moth", 41).unwrap_err();
    assert_eq!(failure.why, Why::Wrong);
    assert!(failure.text.contains("brisk-copper-moth"), "{failure}");
}
