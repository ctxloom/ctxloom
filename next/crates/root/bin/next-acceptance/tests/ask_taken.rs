//! The stand-in agent says `asking` before its ask has left it (it starts the program's tool server first), and the program reads
//! its clock for the time of the ask only when the ask has come: a step that says "a child that has asked" returns once the program
//! has the ask, or a scenario that then moves the clock moves the time of the ask with it (RUN-ASK-002 was red once for it: 45
//! seconds waited for a moment that never came).

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it writes a program of its own"
)]

mod common;

use common::{world_with, Answers};
use serde_json::json;

const WORKER: &str = "brisk-copper-moth";

#[test]
fn a_child_that_has_asked_is_one_whose_ask_the_program_has_taken() {
    let mut world = world_with(
        WORKER,
        &[(7, json!({"ev":"asking","tool":"Bash","input":{}}))],
    );
    let counter = world.d.bin.join("reads");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n\"inbox list --format json\") n=$(cat '{c}' 2>/dev/null || echo 0); echo $((n+1)) > '{c}'; if [ \"$n\" -lt 2 ]; then echo '[]'; else echo '[{{\"name\":\"a-b\",\"kind\":\"permission\",\"from\":\"{w}\",\"what\":\"x\"}}]'; fi;;\n*) exit 0;;\nesac\n",
        c = counter.display(),
        w = WORKER
    );
    Answers(Vec::new()).install(&mut world, "ctxloom-next");
    let path = world.d.bin.join("ctxloom-next");
    std::fs::write(&path, script).expect("the fake program");
    world.wait_ask_taken(WORKER).expect("the ask is taken");
    let reads: u32 = std::fs::read_to_string(&counter)
        .expect("the inbox was read")
        .trim()
        .parse()
        .expect("a number");
    assert!(
        reads >= 3,
        "returned after {reads} reads of the inbox, before it held the ask"
    );
}
