//! The real daemon program, with its real composition and no directory of the test's own: a child that is opened in it (by a test-support
//! file that the daemon reads when it starts, since the agent's tool that opens children is not built) is started as a runner of the
//! real program, is given its message, and answers. Every process is ended by the test's world.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it writes the files of its own home"
)]

use next_acceptance::world::World;
use serde_json::json;

pub const CHILD: &str = "brisk-copper-moth";
/// The name the stand-in agent of the child's first session is told by.
pub const PLACE: &str = "brisk-copper-moth_1";

/// What the daemon opens when it starts: an orchestrator, and a child of it that works where the project is.
pub fn open_child_at_start(world: &World) {
    let directory = world.d.project.display().to_string();
    let wanted = json!({
        "orchestrator": "amber-quiet-heron",
        "child": CHILD,
        "role": "default",
        "directory": directory,
        "text": "check the tests",
    });
    std::fs::write(world.d.test.join("open-child.json"), wanted.to_string()).expect("written");
}

#[test]
fn a_child_that_is_opened_in_the_real_daemon_is_started_and_answers() {
    let mut world = World::new();
    world.role("default");
    world.plan(PLACE)["held"] = json!(true);
    world.flush_plan(PLACE).expect("planned");
    open_child_at_start(&world);
    // Any command starts the daemon, which opens the child.
    world.cmd("ctxloom worker list").expect("listed");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    let agent = world.agent(PLACE);
    agent.write("one").expect("written");
    agent.end_turn().expect("ended");
    world.wait_event(PLACE, "turn-ended", 1).expect("answered");
}
