//! "a new run of NAME was started" moves the clock only to the moment that the program says for the worker (the list's "starts
//! again"), and to no other sleeper's: one that is a few seconds away is not the program's restart.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it writes a program of its own"
)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use common::{sleeper, start, world_with, Running};
use next_acceptance::sentences::dispatch;
use next_acceptance::stand_in::AgentDir;
use serde_json::json;
use worker_ports::Clock;

const WORKER: &str = "brisk-copper-moth";

#[test]
fn the_clock_goes_to_the_restart_the_program_says_and_not_to_a_sleeper_a_few_seconds_away() {
    let mut world = world_with(WORKER, &[(7, start(0))]);
    let _running = Running::in_home(&world.d.test);
    let clock = world.d.clock.clone();
    let first = clock.now();
    let at = move |secs| first.checked_add(Duration::from_secs(secs)).unwrap();
    let dir = world.d.bin.join("lists");
    std::fs::create_dir_all(&dir).expect("folder");
    let fifo = dir.join("said");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo")
        .success());
    // The list says when the program starts again at its look; the program's alarm is set when the list was looked at.
    let list = json!([{"name": WORKER, "state": "starts again", "state_kind": "starts-again", "at": next_acceptance::said::rfc3339_text(at(5).since_epoch().as_secs()), "tries": 1}]);
    std::fs::write(dir.join("list"), list.to_string()).expect("file");
    let script = format!(
        "#!/bin/sh\nD='{d}'\ncase \"$*\" in\n\"worker list --format json\") [ -f \"$D/fired\" ] || {{ touch \"$D/fired\"; echo go > \"$D/said\"; }}; cat \"$D/list\";;\n*) exit 0;;\nesac\n",
        d = dir.display()
    );
    let path = world.d.bin.join("ctxloom-next");
    std::fs::write(&path, script).expect("the fake program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("exec");
    world.d.set_program(path);
    let agent = AgentDir::of(&world.d.test, WORKER);
    let other = sleeper(&clock, at(8));
    let (a, b) = (agent.clone(), agent);
    let c1 = clock.clone();
    let late = std::thread::spawn(move || {
        std::fs::read(&fifo).expect("the list said when");
        sleeper(&c1, at(5)).join().expect("alarm");
        a.event(8, json!({"ev": "start"}));
    });
    let after_the_jump = std::thread::spawn(move || {
        other.join().expect("other");
        b.event(9, json!({"ev": "start"}));
    });
    dispatch(
        &mut world,
        &format!(r#"a new run of "{WORKER}" was started"#),
    )
    .expect("started");
    assert_eq!(
        clock.now(),
        at(5),
        "the clock was not moved to the moment that the program said"
    );
    late.join().expect("late");
    drop(after_the_jump);
}
