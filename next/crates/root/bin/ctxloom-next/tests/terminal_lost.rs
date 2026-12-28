//! A worker of a person whose terminal runner cannot start its agent tells its worker so, and the worker is free: a resume that follows is
//! not refused as "in use" by a run that never began its agent. Real program, bus and stand-in agent.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: the harness reads what the commands printed"
)]

use next_acceptance::world::World;

const WORKER: &str = "amber-quiet-heron";

#[test]
fn a_resume_after_a_start_whose_agent_could_not_be_started_is_not_refused_as_in_use() {
    let mut world = World::new();
    // The program of the role is not there yet: the runner of the terminal cannot start its agent. The worker keeps the program it was
    // opened with, so what is found later is found at the same place.
    let later = world.d.bin.join("claude-later");
    world.role("developer").program = Some(later.clone());
    world.name_worker(WORKER);
    world.flush_plan(WORKER).expect("planned");
    let terminal = world
        .d
        .terminal(&["run".into(), "developer".into()])
        .expect("a terminal");
    // The command ends by itself: the agent it was to run is not there.
    let pid = terminal.child.id();
    assert!(
        world
            .d
            .wait_gone(pid, next_acceptance::agent_handle::deadline()),
        "the command of a worker whose agent cannot start did not end"
    );
    assert!(
        world.agent(WORKER).events_of("start").is_empty(),
        "no agent was started"
    );
    // The program is found now: the worker resumes, in a terminal of its own, and is not taken to be in use by the run that failed.
    std::fs::copy(world.d.agent_program_for("developer"), &later).expect("the program appears");
    world
        .resume_from_another_terminal(WORKER)
        .expect("the resume is asked for");
    let said = world.last().expect("a command ran").stderr.clone();
    let came = world.wait_event(WORKER, "ready", 1);
    assert!(
        came.is_ok(),
        "the worker's agent did not come up in the terminal that resumed it; the resume said: {said:?}"
    );
    assert!(
        !said.to_lowercase().contains("in use"),
        "the resume was refused as in use: {said}"
    );
}
