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

fn started_with_moment(moment: &str) -> World {
    let mut world = World::new();
    world.role("default");
    world.plan(PLACE)["held"] = json!(true);
    world.flush_plan(PLACE).expect("planned");
    open_child_at_start(&world);
    world.d.moments.kill(moment).expect("the kill is set");
    // The daemon starts, opens the child, and is killed (SIGKILL) at the moment; the command that started it may fail. The supervisor
    // starts it again, and the next command finds it.
    let _ = world.cmd("ctxloom worker list");
    world
}

/// The clock of the test home is moved while something sleeps on it, until the agent of the child is in its turn; each look for a sleeper
/// waits for one (nothing sleeps in the test), and the number of moves has a backstop.
fn move_the_clock_until_in_a_turn(world: &mut World) {
    for _ in 0..200 {
        if !world.agent(PLACE).events_of("turn-begun").is_empty() {
            return;
        }
        // The daemon that is back takes a moment to serve: a backstop's pace, so that the moves of the clock are not all spent before it.
        std::thread::sleep(std::time::Duration::from_millis(100));
        world.d.clock.wait_for_sleepers(1).expect("a sleeper");
        world
            .d
            .clock
            .advance(std::time::Duration::from_secs(2))
            .expect("advanced");
    }
}

/// As [`move_the_clock_until_in_a_turn`], for a child that is in its turn already: until the new daemon has been told, which shows in
/// the daemon's list.
fn move_the_clock_while_the_runner_attaches(world: &mut World) {
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        world.d.clock.wait_for_sleepers(1).expect("a sleeper");
        world
            .d
            .clock
            .advance(std::time::Duration::from_secs(2))
            .expect("advanced");
    }
}

fn answered_once(world: &mut World) {
    let _ = world.cmd("ctxloom worker list");
    if let Err(e) = world.wait_event(PLACE, "turn-begun", 1) {
        let log =
            std::fs::read_to_string(world.d.data.join("workers").join(PLACE).join("runner.log"))
                .unwrap_or_default();
        let supervisor =
            std::fs::read_to_string(world.d.data.join("supervisor").join("daemon.log"))
                .unwrap_or_default();
        let tail = |t: &str| t.lines().rev().take(25).collect::<Vec<_>>().join("\n");
        let ps = std::process::Command::new("ps")
            .args(["-eo", "pid,ppid,etimes,args"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| l.contains("session-runner") || l.contains("stand-in"))
                    .map(|l| l.chars().take(200).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let threads = std::process::Command::new("sh").arg("-c").arg("for p in $(pgrep -f 'session-runner brisk'); do for t in /proc/$p/task/*; do echo \"$p $(cat $t/comm) $(cat $t/wchan)\"; done; done").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let files = std::process::Command::new("find")
            .arg(world.d.data.join("workers"))
            .arg(world.d.data.join("daemon"))
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        panic!(
            "in a turn: {e:?}\n{ps}\n{threads}\n{files}\nthe runner said:\n{}\nthe supervisor:\n{}",
            tail(&log),
            tail(&supervisor)
        );
    }
    let agent = world.agent(PLACE);
    agent.write("one").expect("written");
    agent.end_turn().expect("ended");
    world.wait_event(PLACE, "turn-ended", 1).expect("answered");
    assert_eq!(
        world.agent(PLACE).events_of("start").len(),
        1,
        "one agent for the child"
    );
    assert_eq!(
        world
            .agent(PLACE)
            .events_of("received")
            .iter()
            .filter(|e| e["text"] == "check the tests")
            .count(),
        1,
        "nothing is given twice"
    );
}

#[test]
fn a_daemon_killed_after_the_key_and_before_the_spawn_starts_the_runner_when_it_is_back() {
    let mut world = started_with_moment("runner-starting");
    answered_once(&mut world);
}

#[test]
fn a_daemon_killed_after_the_spawn_and_before_its_fact_finds_the_runner_again_and_starts_no_second_agent(
) {
    let mut world = started_with_moment("runner-started");
    // The runner was started while the daemon was going: its first attachment failed, and it attaches again after a pause on the clock of
    // the test home, which the test moves, as often as there is something that sleeps on it, until the runner has attached.
    let _ = world.cmd("ctxloom worker list");
    move_the_clock_until_in_a_turn(&mut world);
    answered_once(&mut world);
}

#[test]
fn a_daemon_killed_in_the_childs_turn_finds_the_runner_again_and_the_turn_ends_once() {
    let mut world = World::new();
    world.role("default");
    world.plan(PLACE)["held"] = json!(true);
    world.flush_plan(PLACE).expect("planned");
    open_child_at_start(&world);
    world.cmd("ctxloom worker list").expect("listed");
    world.wait_event(PLACE, "turn-begun", 1).expect("in a turn");
    let daemons: Vec<u32> = world.d.daemons().iter().map(|p| p.pid).collect();
    assert!(!daemons.is_empty(), "a daemon serves");
    World::signal(&daemons, libc::SIGKILL);
    // The runner attaches again to the daemon that is back, after pauses on the clock of the test home, which the test moves.
    let _ = world.cmd("ctxloom worker list");
    move_the_clock_while_the_runner_attaches(&mut world);
    answered_once(&mut world);
}
