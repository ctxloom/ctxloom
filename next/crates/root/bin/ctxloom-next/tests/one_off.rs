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
        said.contains("seat-cli-interrupted") || said.contains("signal 2"),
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
