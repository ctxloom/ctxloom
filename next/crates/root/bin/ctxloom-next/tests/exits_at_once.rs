//! An agent that is told as started when its process runs must still be told as failed when it exits at once: no login, a wrong
//! option, a `--resume` of a conversation that is gone. What the person then reads, and that the worker starts again afterwards.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    reason = "a test crate: its programs, files and waits are its own"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::time::{Duration, Instant};

use next_acceptance::world::World;
use serde_json::json;

const CHILD: &str = "brisk-copper-moth";

fn program(world: &World, name: &str, body: &str) -> std::path::PathBuf {
    let path = world.d.bin.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("a program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("executable");
    path
}

fn say(world: &mut World, line: &str) -> String {
    world.cmd(line).expect("a command");
    let ran = world.last().expect("ran");
    format!("{}{}", ran.stdout, ran.stderr)
}

/// A child of a role whose program is `program`, launched by an orchestrator; what `worker show` says once its run has ended.
fn launched_and_gone(world: &mut World) -> String {
    let orchestrator = world.some_orchestrator().expect("an orchestrator");
    world.name_worker(CHILD);
    let order = json!({"op":"mcp","server":"","tool":"child_launch","args":{"role":"quick","task":"check the tests"},"label":"launch"});
    world.agent(&orchestrator).order(&order).expect("order");
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end
        && !world
            .agent(&orchestrator)
            .events()
            .iter()
            .any(|e| e["ev"] == "mcp-answered" && e["label"] == "launch")
    {
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut shown = String::new();
    let end = Instant::now() + Duration::from_secs(12);
    while Instant::now() < end {
        shown = say(world, &format!("ctxloom worker show {CHILD}"));
        if shown.contains("exited") || shown.contains("could not") {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    shown
}

#[test]
#[ignore = "pending: the agent's tool that opens a child is not built (F2): the child never comes up on the new core"]
fn an_agent_that_exits_at_once_is_a_run_that_failed_and_the_person_reads_how() {
    for (name, body, code) in [
        ("no login", "echo 'Not logged in' >&2; exit 1", "1"),
        (
            "a wrong option",
            "echo 'error: unknown option' >&2; exit 2",
            "2",
        ),
    ] {
        let mut world = World::new();
        let quick = program(&world, "fails-at-once", body);
        world.role("quick").program = Some(quick);
        let shown = launched_and_gone(&mut world);
        println!("== {name}\n{shown}");
        assert!(
            shown.contains(&format!("code {code}")),
            "{name}: the run does not say that its agent exited with code {code}: {shown}"
        );
    }
}

#[test]
#[ignore = "pending: the agent's tool that opens a child is not built (F2): the child never comes up on the new core"]
fn a_conversation_no_message_reached_is_not_resumed_and_the_worker_starts_in_a_new_one() {
    let mut world = World::new();
    let gone = program(&world, "fails-at-once", "echo 'Not logged in' >&2; exit 1");
    world.role("quick").program = Some(gone.clone());
    let shown = launched_and_gone(&mut world);
    assert!(shown.contains("code 1"), "{shown}");
    // The login is there now: the same program, at the same place, is the stand-in.
    world.role("quick");
    let stand_in = world.d.agent_program_for("quick");
    world.d.write_files();
    std::fs::copy(&stand_in, &gone).expect("the program is there now");
    // It crashed, and starts again by itself when its wait has passed.
    world
        .pass(Duration::from_secs(600))
        .expect("the wait passes");
    world
        .wait_event(CHILD, "ready", 1)
        .expect("the worker's agent came up in a new conversation, and was not asked to resume the one that is not there");
}
