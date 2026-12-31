//! `ctxloom daemon stop --with-agents` with the real program, its bus and the stand-in agent: the agents of an orchestrator and of its
//! child end, the daemon ends, nothing of the home is left running, and when a daemon serves again the workers are stopped, and no agent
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
fn a_stop_with_agents_ends_every_agent_and_the_daemon_and_the_workers_stay_stopped() {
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

    // The next command starts a daemon: the workers are there, stopped, and no agent comes back with it.
    let rows = world.worker_rows().expect("the list");
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|r| r.state == "stopped"), "{rows:?}");
    assert!(
        agents_running(&world).is_empty(),
        "no agent was started by the daemon that came: {:?}",
        world.d.live()
    );
}

/// Review 6. Closing the terminal of a worker is a cut on purpose: the run has the stop first, so that it ends as stopped, and not as
/// a crash ("killed by signal 15") with its message "may be lost".
#[test]
fn closing_the_terminal_ends_the_run_as_stopped_and_not_as_a_crash() {
    let mut world = World::new();
    world
        .start_own("amber-quiet-heron", "developer")
        .expect("a worker of her own, with its agent");
    let pid = world
        .runs_of("amber-quiet-heron")
        .last()
        .map(|r| u32::try_from(r.pid).unwrap_or(0))
        .expect("an agent");
    // The hang-up goes to her command alone: the system's hang-up reaches the program in the same instant, and which of the two the
    // run hears first is no order that a test can have (the program that exits first is an exit, the command that is signalled first is
    // a stop). Here the command is first, as closing the terminal means it.
    let command = world
        .workers
        .get("amber-quiet-heron")
        .and_then(|s| s.terminal.as_ref())
        .expect("her terminal")
        .child
        .id();
    World::signal(&[command], libc::SIGHUP);
    assert!(
        world.d.wait_gone(pid, std::time::Duration::from_secs(20)),
        "the agent ended"
    );
    let mut how = String::new();
    for _ in 0..200 {
        let info = world.worker_info("amber-quiet-heron").expect("worker show");
        how = info.runs.first().map(|r| r.how.clone()).unwrap_or_default();
        if !how.is_empty() && !how.starts_with("working") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(how.starts_with("stopped"), "the run's end: {how:?}");
}

/// A plain stop of a daemon whose bus answers, with no agent: it says "no agents run", which is then known, and ends the daemon.
#[test]
fn a_plain_stop_of_a_daemon_that_is_asked_and_has_no_agent_says_that_none_runs() {
    let mut world = World::new();
    // A first start of a home with no worker answers "no workers" once the bus is there; this starts the daemon.
    let rows = world.worker_rows().expect("the list of a new home");
    assert!(rows.is_empty(), "{rows:?}");
    world
        .cmd("ctxloom daemon stop --format text")
        .expect("the command runs");
    let ran = world.last().expect("said").clone();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(ran.stdout.contains("no agents run"), "{}", ran.said());
    assert!(
        ran.stdout.ends_with("the daemon has ended\n"),
        "{}",
        ran.said()
    );
}

/// The other order of the same closing, forced: the program is gone, and its exit recorded, before her command hears the hang-up. The run
/// then ended by an exit, and nothing in it says that the terminal was closed: the system's hang-up reaches both in one instant, so a
/// closed terminal is "stopped" or "exited" as the race goes.
#[test]
fn a_program_that_exits_before_her_command_hears_the_hang_up_is_an_exit() {
    let mut world = World::new();
    world
        .start_own("amber-quiet-heron", "developer")
        .expect("a worker of her own, with its agent");
    let pid = world
        .runs_of("amber-quiet-heron")
        .last()
        .map(|r| u32::try_from(r.pid).unwrap_or(0))
        .expect("an agent");
    World::signal(&[pid], libc::SIGHUP);
    assert!(world.d.wait_gone(pid, std::time::Duration::from_secs(20)));
    let mut how = String::new();
    for _ in 0..200 {
        let info = world.worker_info("amber-quiet-heron").expect("worker show");
        how = info.runs.first().map(|r| r.how.clone()).unwrap_or_default();
        if !how.is_empty() && !how.starts_with("working") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!how.starts_with("stopped"), "{how:?}");
}
