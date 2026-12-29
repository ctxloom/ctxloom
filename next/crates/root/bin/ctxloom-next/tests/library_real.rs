//! A real agent (Haiku) behind our own runner and daemon, in a project whose role has three fragments, one from a second bundle: it is
//! asked which fragments it has, by name, and the answer is compared with what the run was given; then one fragment is edited, and the
//! agent is given the new block under the same name.
//!
//! It spends real model turns, so it runs only when asked: `NEXT_REAL_CLAUDE=1 just next-test -p ctxloom-next --features test-support
//! library_real -- --ignored --nocapture`. The login is taken from the machine's environment by its name and handed on; it is never
//! printed, written or read back. The home, the data directory and the project are the test's own.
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
const CHILD: &str = "brisk-copper-moth";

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

/// The names in the blocks of what was given: `<fragment name="...">`.
fn names_in(text: &str) -> Vec<String> {
    text.split("<fragment name=\"")
        .skip(1)
        .filter_map(|rest| rest.split_once("\">").map(|(name, _)| name.to_owned()))
        .collect()
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn a_real_agent_names_the_fragments_it_was_given_and_gets_an_edited_one_under_the_same_name() {
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let mut world = World::new();
    world.d.pass_login = true;
    world.d.real_agent = true;
    // No title is asked of a model: this probe spends its turns on the question alone.
    world.set_setting("title.model", "");
    world.d.library.model = Some(MODEL.to_owned());
    world.d.library.fragment(
        "house",
        "naming",
        "Naming: call every variable after what it holds. The code word of this fragment is NAMING-ORIGINAL-71.",
    );
    world.d.library.fragment(
        "house",
        "errors",
        "Errors: say what failed and what to do next. The code word of this fragment is ERRORS-83.",
    );
    world.d.library.fragment(
        "extra",
        "speed",
        "Speed: measure before you change. The code word of this fragment is SPEED-95.",
    );
    world.d.library.role("scribe", &["house", "extra"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    let orchestrator = world.some_orchestrator().expect("an orchestrator");
    world.name_worker(CHILD);
    let order = json!({"op":"mcp","server":"","tool":"child_launch","args":{"role":"scribe","task":"Reply only READY."},"label":"launch"});
    world.agent(&orchestrator).order(&order).expect("order");
    until("the launch answered", 60, || {
        world
            .agent(&orchestrator)
            .events()
            .iter()
            .any(|e| e["ev"] == "mcp-answered" && e["label"] == "launch")
    });
    let transcript = format!("ctxloom worker transcript {CHILD}");
    until("the first answer", 180, || {
        say(&mut world, &transcript).contains("READY")
    });
    // What the run was given: the file that ctxloom wrote for the agent, and the blocks in it by name.
    let file = world
        .d
        .data
        .join(format!("workers/{CHILD}/home/ctxloom-context.md"));
    let given = std::fs::read_to_string(&file).expect("what the agent was given");
    let record = names_in(&given);
    println!("== the run was given the blocks {record:?}");
    say(
        &mut world,
        &format!("ctxloom worker send {CHILD} wake \"Look at your instructions. List the value of the name attribute of every fragment block in them, one per line, and nothing else.\""),
    );
    std::thread::sleep(Duration::from_secs(40));
    let first = say(&mut world, &transcript);
    println!("== the agent's answer\n{first}");
    for name in &record {
        println!("   {name}: {}", first.contains(name.as_str()));
    }
    // One fragment is edited; the next prompt carries the new block, under the name it had.
    std::fs::write(
        world
            .d
            .project
            .join(".ctxloom/content/bundles/v2/house/fragments/naming.md"),
        "Naming: call every variable after what it holds, and every function after what it does. The code word of this fragment is NAMING-EDITED-72.\n",
    )
    .expect("an edit by hand");
    say(
        &mut world,
        &format!("ctxloom worker send {CHILD} wake \"Did you get a new or corrected fragment block after your first message? Give its name attribute and its code word, or NONE.\""),
    );
    std::thread::sleep(Duration::from_secs(40));
    let second = say(&mut world, &transcript);
    println!("== after the edit\n{second}");
    println!(
        "   the edited block under the same name: {}",
        second.contains("NAMING-EDITED-72") && second.contains("house#naming")
    );
}
