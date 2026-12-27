//! `ctxloom daemon stop --with-agents` with the real program, its bus and the stand-in agent: the agents of an orchestrator and of its
//! child end, the daemon ends, nothing of the home is left running, and when a daemon serves again the seats are stopped, and no agent
//! comes back. The same sequence as DAEMON-STOP's second scenario, with the count that is true: the child has an orchestrator, and
//! that is an agent too.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test: its processes are the test's own"
)]

use next_acceptance::world::World;

fn agents_running(world: &World) -> Vec<u32> {
    world
        .d
        .live()
        .into_iter()
        .filter(|p| p.argv.iter().any(|a| a.ends_with("stand-in-agent")))
        .map(|p| p.pid)
        .collect()
}

#[test]
fn a_stop_with_agents_ends_every_agent_and_the_daemon_and_the_seats_stay_stopped() {
    let mut world = World::new();
    world
        .launch_child("brisk-copper-moth", None, "developer", "check the tests")
        .expect("a child and its orchestrator, both with an agent");
    assert_eq!(
        agents_running(&world).len(),
        2,
        "the orchestrator's and the child's"
    );

    world
        .cmd("ctxloom daemon stop --with-agents --format text")
        .expect("the command runs");
    let ran = world.last().expect("said").clone();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(
        ran.stdout.contains("ended 2 agents; none run still"),
        "{}",
        ran.said()
    );
    assert!(
        agents_running(&world).is_empty(),
        "no agent runs: {:?}",
        world.d.live()
    );
    assert!(world.d.daemons().is_empty(), "the daemon has ended");

    // The next command starts a daemon: the seats are there, stopped, and no agent comes back with it.
    let rows = world.seat_rows().expect("the list");
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|r| r.state == "stopped"), "{rows:?}");
    assert!(
        agents_running(&world).is_empty(),
        "no agent was started by the daemon that came: {:?}",
        world.d.live()
    );
}
