//! What the tests of the checks share: a world in which an agent has said something, and a program that answers a command as the
//! test says.

#![allow(
    dead_code,
    clippy::disallowed_methods,
    reason = "a test crate: each test file uses some of this, and its files are the test's own"
)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command};

use next_acceptance::reasons::Why;
use next_acceptance::sentences::dispatch;
use next_acceptance::stand_in::AgentDir;
use next_acceptance::world::World;
use serde_json::{json, Value};
use worker_ports::{At, Clock};
use worker_test_support::SharedClock;

/// A world in which the agent of `worker` has said `events`, each as of the process `pid`.
pub fn world_with(worker: &str, events: &[(u32, Value)]) -> World {
    let world = World::new();
    let dir = AgentDir::of(&world.d.test, worker);
    dir.create().expect("folder");
    for (pid, event) in events {
        dir.event(*pid, event.clone());
    }
    world
}

pub fn start(at: u64) -> Value {
    json!({"ev":"start","args":["-p","--session-id","S1"],"at":at,"session":"S1"})
}

pub fn received(text: &str) -> Value {
    json!({"ev":"received","text":text})
}

#[track_caller]
pub fn passes(world: &mut World, sentence: &str) {
    if let Err(failure) = dispatch(world, sentence) {
        panic!("a right answer was refused: {sentence}: {failure}");
    }
}

#[track_caller]
pub fn fails_as_wrong(world: &mut World, sentence: &str) {
    match dispatch(world, sentence) {
        Ok(()) => panic!("a wrong answer was accepted: {sentence}"),
        Err(failure) => assert_eq!(
            failure.why,
            Why::Wrong,
            "refused, but not as a wrong answer: {failure}"
        ),
    }
}

/// A program that answers the command line `args` (as the program is called, without `--json` unless given) with `out` and the
/// exit code `code`, and any other command with nothing and code 0.
pub struct Answers(pub Vec<(String, String, i32)>);

impl Answers {
    pub fn install(&self, world: &mut World, name: &str) {
        let mut script = String::from("#!/bin/sh\ncase \"$*\" in\n");
        for (args, out, code) in &self.0 {
            script.push_str(&format!(
                "\"{args}\") cat <<'END_OF_ANSWER'\n{out}\nEND_OF_ANSWER\nexit {code};;\n"
            ));
        }
        script.push_str("*) exit 0;;\nesac\n");
        let path = world.d.bin.join(name);
        std::fs::write(&path, script).expect("the fake program");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("exec");
        world.d.set_program(path);
    }
}

/// A world whose program answers as `answers` say.
pub fn world_that_hears(
    worker: &str,
    events: &[(u32, Value)],
    answers: &[(&str, &str, i32)],
) -> World {
    let mut world = world_with(worker, events);
    let answers = Answers(
        answers
            .iter()
            .map(|(a, o, c)| ((*a).to_string(), (*o).to_string(), *c))
            .collect(),
    );
    answers.install(&mut world, "ctxloom-next");
    world
}

/// A process of the test home, so that something runs there; ended with the test, also when it fails.
pub struct Running(Child);

impl Running {
    pub fn in_home(test: &Path) -> Running {
        Running(
            Command::new("sleep")
                .arg("300")
                .env(worker_test_support::TEST_HOME_VARIABLE, test)
                .spawn()
                .expect("sleep"),
        )
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Sleeps on the shared clock until `at`, in a thread of its own; the sleeper is on the clock when this returns. Gives the time at
/// which it woke.
pub fn sleeper(clock: &SharedClock, at: At) -> std::thread::JoinHandle<At> {
    let clock: &'static SharedClock = Box::leak(Box::new(clock.clone()));
    let asleep = clock.sleep_until(at);
    std::thread::spawn(move || {
        futures::executor::block_on(asleep);
        clock.now()
    })
}
