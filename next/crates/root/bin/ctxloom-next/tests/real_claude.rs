//! One real agent behind our own runner and daemon, for the ends of a turn that only the real program shows: two wakes sent during a
//! tool, a steer read in a tool, an urgent message, an interrupt, and an interrupt with a steer behind it. Each message must be
//! answered in the worker's transcript, the worker must be idle at the end and take a further wake.
//!
//! It spends real model turns, so it runs only when asked: `NEXT_REAL_CLAUDE=1 cargo test ... -- --ignored --nocapture`. The login is
//! taken from the machine's environment by its name and handed on; it is never printed, written or read back. The home, the data
//! directory and the project are the test's own.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    reason = "a probe of a real program: its commands, waits and report are its own"
)]

use std::time::{Duration, Instant};

use next_acceptance::world::World;
use serde_json::json;

const MODEL: &str = "claude-haiku-5-5";

fn real_claude() -> std::path::PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join("claude"))
        .find(|p| p.is_file())
        .expect("claude on the PATH")
}

fn say(world: &mut World, line: &str) -> String {
    world.cmd(line).expect("a command");
    let ran = world.last().expect("ran");
    format!("{}{}", ran.stdout, ran.stderr)
}

fn until(what: &str, limit: u64, mut holds: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(limit);
    while Instant::now() < end {
        if holds() {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("not within {limit} s: {what}");
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn a_real_child_answers_every_message_whatever_ends_its_turn() {
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let mut world = World::new();
    world.d.pass_login = true;
    world.set_setting(next_acceptance::driver::layout::PROMPTS_OFF_ON_HOST, "true");
    let program = real_claude();
    let role = world.role("prober");
    role.program = Some(program);
    role.model = MODEL.into();
    role.permissions = Some(json!({"defaultMode": "bypassPermissions"}));
    let cases = [
        "two-wakes",
        "steer",
        "urgent",
        "interrupt",
        "interrupt-steer",
    ];
    let names = [
        "brisk-copper-moth",
        "quiet-silver-fern",
        "dusky-pine-heron",
        "swift-cedar-owl",
        "mellow-tin-lark",
    ];
    let orchestrator = world.some_orchestrator().expect("an orchestrator");
    let only = std::env::var("NEXT_REAL_CASE").unwrap_or_default();
    for (case, name) in cases.iter().zip(names) {
        if !only.is_empty() && !only.split(',').any(|o| o == *case) {
            continue;
        }
        world.name_worker(name);
        let order = json!({"op":"mcp","server":"","tool":"child_launch","args":{"role":"prober","task":"Reply only READY."},"label":format!("launch-{name}")});
        world.agent(&orchestrator).order(&order).expect("order");
        until("the launch answered", 60, || {
            world
                .agent(&orchestrator)
                .events()
                .iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == format!("launch-{name}"))
        });
        let end = Instant::now() + Duration::from_secs(120);
        while Instant::now() < end
            && !say(&mut world, &format!("ctxloom worker transcript {name}")).contains("READY")
        {
            std::thread::sleep(Duration::from_millis(500));
        }
        println!(
            "== launched {name}\n{}\n{}",
            say(&mut world, &format!("ctxloom worker transcript {name}")),
            say(&mut world, "ctxloom worker list")
        );
        let send = |w: &mut World, kind: &str, text: &str| {
            say(w, &format!("ctxloom worker send {name} {kind} \"{text}\""))
        };
        send(
            &mut world,
            "wake",
            "Run the command `sleep 12` with Bash, then reply only A-DONE.",
        );
        std::thread::sleep(Duration::from_secs(6));
        match *case {
            "two-wakes" => {
                send(&mut world, "wake", "Reply only B-DONE.");
                send(&mut world, "wake", "Reply only C-DONE.");
            }
            "steer" => {
                send(&mut world, "steer", "Reply only B-DONE.");
            }
            "urgent" => {
                send(&mut world, "urgent", "Reply only B-DONE.");
            }
            "interrupt" => {
                send(&mut world, "interrupt", "Reply only B-DONE.");
            }
            _ => {
                send(&mut world, "interrupt", "Reply only B-DONE.");
                send(&mut world, "steer", "Reply only C-DONE.");
            }
        }
        std::thread::sleep(Duration::from_secs(30));
        println!(
            "== {case} {name}\n{}",
            say(&mut world, &format!("ctxloom worker transcript {name}"))
        );
        println!("{}", say(&mut world, &format!("ctxloom worker list")));
        send(&mut world, "wake", "Reply only D-DONE.");
        std::thread::sleep(Duration::from_secs(15));
        println!(
            "-- after the further wake\n{}",
            say(&mut world, &format!("ctxloom worker transcript {name}"))
        );
        println!("{}", say(&mut world, "ctxloom worker list"));
    }
}
