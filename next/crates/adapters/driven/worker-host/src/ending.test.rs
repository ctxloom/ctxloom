//! Ending a leftover agent: by number and start together, with what it started, and never a process that merely has the
//! number. The system is a scripted one where a refusal or a race has to be forced, and a real one for a real tree.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::*;

/// One process of the scripted system.
#[derive(Clone, Debug)]
struct Fake {
    stat: Stat,
    /// Ignores the stop, and the kill too when `unkillable`.
    ignores_stop: bool,
    unkillable: bool,
    exited: bool,
}

/// The scripted system: processes by number, and every signal that was sent, by the number of the process it reached.
#[derive(Default)]
struct World {
    processes: Mutex<BTreeMap<u32, Fake>>,
    signals: Mutex<Vec<(u32, Signal)>>,
    /// Numbers that are taken by another process as soon as they are opened.
    retaken: Mutex<BTreeMap<u32, Stat>>,
}

fn stat(started: &str, ppid: u32, group: u32) -> Stat {
    Stat {
        started: started.to_string(),
        ppid,
        group,
        session: group,
        zombie: false,
    }
}

fn fake(stat: Stat) -> Fake {
    Fake {
        stat,
        ignores_stop: false,
        unkillable: false,
        exited: false,
    }
}

impl World {
    fn with(processes: &[(u32, Fake)]) -> Arc<World> {
        let world = World::default();
        *world.processes.lock().unwrap() = processes.iter().cloned().collect();
        Arc::new(world)
    }
}

/// A handle of the scripted system: the process it was opened for, by number and start, whatever has that number later.
struct Held {
    pid: u32,
    started: String,
}

impl Kernel for Arc<World> {
    type Handle = Held;

    fn open(&self, pid: u32) -> io::Result<Option<Held>> {
        let processes = self.processes.lock().unwrap();
        let Some(process) = processes.get(&pid) else {
            return Ok(None);
        };
        let held = Held {
            pid,
            started: process.stat.started.clone(),
        };
        drop(processes);
        // The number changes hands right after it was opened.
        if let Some(other) = self.retaken.lock().unwrap().remove(&pid) {
            self.processes.lock().unwrap().insert(pid, fake(other));
        }
        Ok(Some(held))
    }

    fn stat(&self, pid: u32) -> io::Result<Option<Stat>> {
        Ok(self
            .processes
            .lock()
            .unwrap()
            .get(&pid)
            .map(|p| p.stat.clone()))
    }

    fn signal(&self, handle: &Held, signal: Signal) -> io::Result<bool> {
        let mut processes = self.processes.lock().unwrap();
        // Through the handle: only the process it was opened for.
        let Some(process) = processes
            .get_mut(&handle.pid)
            .filter(|p| p.stat.started == handle.started)
        else {
            return Ok(false);
        };
        self.signals.lock().unwrap().push((handle.pid, signal));
        match signal {
            Signal::Stop if !process.ignores_stop => process.exited = true,
            Signal::Kill if !process.unkillable => process.exited = true,
            _ => {}
        }
        Ok(true)
    }

    fn exited(&self, handles: &[&Held], _: Duration) -> io::Result<Vec<bool>> {
        let processes = self.processes.lock().unwrap();
        Ok(handles
            .iter()
            .map(|h| {
                processes
                    .get(&h.pid)
                    .filter(|p| p.stat.started == h.started)
                    .is_none_or(|p| p.exited)
            })
            .collect())
    }

    fn pids(&self) -> io::Result<Vec<u32>> {
        Ok(self.processes.lock().unwrap().keys().copied().collect())
    }
}

fn process(pid: u32, started: &str) -> Process {
    Process {
        pid,
        started: started.to_string(),
        place: String::new(),
    }
}

fn sent(world: &Arc<World>) -> Vec<(u32, Signal)> {
    let mut sent = world.signals.lock().unwrap().clone();
    sent.sort_by_key(|(pid, _)| *pid);
    sent
}

const GRACE: Duration = Duration::from_millis(50);

/// The agent and the command it started (its child, in its group) are both asked to stop, and a command that was made a
/// child of the agent's child is found too.
#[test]
fn the_agent_and_everything_it_started_are_ended() {
    let world = World::with(&[
        (10, fake(stat("100", 1, 10))),
        (11, fake(stat("101", 10, 10))),
        (12, fake(stat("102", 11, 10))),
        (99, fake(stat("90", 1, 99))),
    ]);
    let ending = Machine::over(world.clone());
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Ended));
    assert_eq!(
        sent(&world),
        [(10, Signal::Stop), (11, Signal::Stop), (12, Signal::Stop)]
    );
}

/// What was orphaned from the agent but still has its group (its parent died first) is found by the group.
#[test]
fn a_command_whose_parent_is_gone_is_found_by_the_group_of_the_agent() {
    let world = World::with(&[
        (10, fake(stat("100", 1, 10))),
        (13, fake(stat("103", 1, 10))),
    ]);
    let ending = Machine::over(world.clone());
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Ended));
    assert_eq!(sent(&world), [(10, Signal::Stop), (13, Signal::Stop)]);
}

/// A process of a group that the agent does not lead is not the agent's: a terminal worker's agent shares its group with the
/// runner and the person's shell, and only what descends from it is its own.
#[test]
fn the_group_of_an_agent_that_does_not_lead_it_is_left_alone() {
    let world = World::with(&[
        (10, fake(stat("100", 5, 5))),
        (11, fake(stat("101", 10, 5))),
        (5, fake(stat("50", 1, 5))),
    ]);
    let ending = Machine::over(world.clone());
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Ended));
    assert_eq!(sent(&world), [(10, Signal::Stop), (11, Signal::Stop)]);
}

/// Another process that has the number is not the agent: nothing is sent to it, and that is told.
#[test]
fn another_process_with_the_number_is_left_alone() {
    let world = World::with(&[(10, fake(stat("777", 1, 10)))]);
    let ending = Machine::over(world.clone());
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Another));
    assert_eq!(sent(&world), []);
}

/// A number that nobody has is a process that is gone: nothing to end, and nothing is sent.
#[test]
fn a_number_that_nobody_has_is_gone() {
    let world = World::with(&[]);
    let ending = Machine::over(world.clone());
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Gone));
    let mut dead = fake(stat("100", 1, 10));
    dead.stat.zombie = true;
    let world = World::with(&[(10, dead)]);
    assert_eq!(
        Machine::over(world.clone()).end(&process(10, "100"), GRACE),
        Ok(Ended::Gone)
    );
    assert_eq!(sent(&world), []);
}

/// The number is taken by another process between the opening and the reading of its start: it is the other's, and
/// the signal that follows is not sent to it.
#[test]
fn a_number_taken_between_the_look_and_the_kill_is_not_signalled() {
    let world = World::with(&[(10, fake(stat("100", 1, 10)))]);
    world.retaken.lock().unwrap().insert(10, stat("888", 1, 10));
    let ending = Machine::over(world.clone());
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Another));
    assert_eq!(sent(&world), []);
}

/// The agent dies and its number is taken again after the identity was checked (the test lets it happen at the named
/// moment): a signal through the handle reaches nobody, and the other process is untouched.
#[test]
fn a_number_retaken_after_the_check_is_never_reached_by_the_signal() {
    struct Swap(Arc<World>);
    impl Moments for Swap {
        fn reached(&self, moment: Moment) {
            if moment == VERIFIED {
                self.0
                    .processes
                    .lock()
                    .unwrap()
                    .insert(10, fake(stat("999", 1, 10)));
            }
        }
    }
    let world = World::with(&[(10, fake(stat("100", 1, 10)))]);
    let ending = Machine::over(world.clone()).with_moments(Arc::new(Swap(world.clone())));
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Ended));
    assert_eq!(sent(&world), []);
    assert_eq!(world.processes.lock().unwrap()[&10].stat.started, "999");
    assert!(!world.processes.lock().unwrap()[&10].exited);
}

/// An agent that ignores the stop is killed after the grace, and so is what it started.
#[test]
fn an_agent_that_ignores_the_stop_is_killed() {
    let mut stubborn = fake(stat("100", 1, 10));
    stubborn.ignores_stop = true;
    let world = World::with(&[(10, stubborn), (11, fake(stat("101", 10, 10)))]);
    let ending = Machine::over(world.clone());
    assert_eq!(ending.end(&process(10, "100"), GRACE), Ok(Ended::Ended));
    assert_eq!(
        sent(&world),
        [(10, Signal::Stop), (10, Signal::Kill), (11, Signal::Stop)]
    );
}

/// A process that survives the kill is an error that names its number, never a success.
#[test]
fn an_agent_that_cannot_be_ended_is_an_error_with_its_number() {
    let mut stuck = fake(stat("100", 1, 10));
    stuck.ignores_stop = true;
    stuck.unkillable = true;
    let world = World::with(&[(42, stuck)]);
    let error = Machine::over(world)
        .end(&process(42, "100"), GRACE)
        .unwrap_err();
    assert_eq!(error.pid, 42);
}

/// The identity of a process that a runner started itself is its number and the start the system says.
#[test]
fn a_process_is_identified_by_number_and_start() {
    let world = World::with(&[(10, fake(stat("100", 1, 10)))]);
    let ending = Machine::over(world);
    assert_eq!(ending.identify(10), Ok(process(10, "100")));
    let unknown = ending.identify(11).unwrap_err();
    assert_eq!(unknown.pid, 11);
    assert!(
        unknown.gone,
        "no such process is a process that is gone, not one that cannot be told"
    );
}

/// What `/proc/<pid>/stat` says is read from the last `)`, since the name may hold anything.
#[test]
fn a_stat_line_is_read_from_its_last_parenthesis() {
    let line =
        "4242 (a) b (c) S 1 4242 4242 34816 4242 4194304 0 0 0 0 0 0 0 0 20 0 1 0 991122 1 2 3";
    let stat = real::parse_stat(line).unwrap();
    assert_eq!(
        (
            stat.started.as_str(),
            stat.ppid,
            stat.group,
            stat.session,
            stat.zombie
        ),
        ("991122", 1, 4242, 4242, false)
    );
    assert!(
        real::parse_stat("4242 (x) Z 1 4242 4242 0 0 0 0 0 0 0 0 0 0 20 0 1 0 5 1")
            .unwrap()
            .zombie
    );
    assert_eq!(real::parse_stat("garbage"), None);
}

/// Lines read from a kernel (6.12) while children were being waited for: about one in 400 looks so.
#[test]
fn a_process_that_is_just_being_cleared_away_is_no_longer_there() {
    assert!(real::cleared_away("4242 (claude) Z 0 -1 -1 0 -1 4 0 0"));
    assert!(real::cleared_away("4242 (a) -1 (b) X 0 -1 -1 0 -1 4 0 0"));
    // One that is over and not waited for yet still has both.
    assert!(!real::cleared_away("4242 (x) Z 1 4242 4242 0 -1 4 0 0"));
    assert!(!real::cleared_away(
        "4242 (x -1 -1) S 1 4242 4242 0 -1 4 0 0"
    ));
    assert!(!real::cleared_away("garbage"));
}

// ---- the real system: a real tree of processes, on Linux ----

#[cfg(target_os = "linux")]
mod linux {
    /// With the real host: a program that was started, has exited and was reaped (what the program's own wait does) before it is identified is
    /// gone, which is told apart from a process that cannot be read.
    #[test]
    fn a_real_process_that_exited_and_was_reaped_before_it_is_identified_is_gone() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        let error = HostEnding::new(real_fs()).identify(pid).unwrap_err();
        assert!(error.gone, "{error:?}");
    }

    use std::io::{BufRead, BufReader};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Command, Stdio};

    use test_dir::TestDir;
    use worker_test_support::TestMoments;

    use super::*;
    use crate::tests::real_fs;

    /// A shell in a group of its own that starts `sleep` and waits for it; `trap` is what it does first.
    struct Tree {
        shell: Child,
        sleeper: u32,
    }

    impl Tree {
        fn start(trap: &str) -> Tree {
            let script = format!("{trap} sleep 600 & echo $!; wait");
            let mut shell = Command::new("sh")
                .args(["-c", &script])
                .process_group(0)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut line = String::new();
            BufReader::new(shell.stdout.take().unwrap())
                .read_line(&mut line)
                .unwrap();
            Tree {
                shell,
                sleeper: line.trim().parse().unwrap(),
            }
        }

        /// A handle on the sleeper, opened before anything is done to it.
        fn watch_sleeper(&self) -> <real::Linux as Kernel>::Handle {
            real::Linux::new(real_fs())
                .open(self.sleeper)
                .unwrap()
                .unwrap()
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = self.shell.kill();
            let _ = self.shell.wait();
            // SAFETY: a signal to a number this test started.
            unsafe { libc::kill(self.sleeper as i32, libc::SIGKILL) };
        }
    }

    fn gone(handle: &<real::Linux as Kernel>::Handle) -> bool {
        real::Linux::new(real_fs())
            .exited(&[handle], Duration::ZERO)
            .unwrap()[0]
    }

    /// A real agent (a shell) and the command it started (`sleep`): both are gone when the end returns, though the
    /// test knew the agent only by its number and start as the system says them.
    #[test]
    fn a_real_agent_and_the_command_it_started_are_ended() {
        let mut tree = Tree::start("");
        let sleeper = tree.watch_sleeper();
        let ending = HostEnding::new(real_fs());
        let agent = ending.identify(tree.shell.id()).unwrap();
        assert_eq!(
            ending.end(&agent, Duration::from_secs(10)),
            Ok(Ended::Ended)
        );
        assert!(gone(&sleeper));
        assert_eq!(tree.shell.wait().unwrap().signal(), Some(libc::SIGTERM));
    }

    /// The numbers in use are listed while processes come and go: one that exits during the listing is no error of it. The
    /// crossing lies inside the system's own listing and cannot be forced from here, so this presses for it: about one
    /// listing in fifty met it under this load when it still was an error. A pass alone proves little, a failure all.
    #[test]
    fn processes_that_exit_while_they_are_listed_are_no_error() {
        let linux = real::Linux::new(real_fs());
        let over = std::sync::atomic::AtomicBool::new(false);
        let failed = std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while !over.load(std::sync::atomic::Ordering::Relaxed) {
                        Command::new("true").status().unwrap();
                    }
                });
            }
            let failed = (0..200).find_map(|_| linux.pids().err());
            over.store(true, std::sync::atomic::Ordering::Relaxed);
            failed
        });
        assert!(failed.is_none(), "{failed:?}");
    }

    /// An agent and a command that ignore the stop are killed once the grace has passed.
    #[test]
    fn a_real_agent_that_ignores_the_stop_is_killed() {
        let mut tree = Tree::start("trap '' TERM;");
        let sleeper = tree.watch_sleeper();
        let ending = HostEnding::new(real_fs());
        let agent = ending.identify(tree.shell.id()).unwrap();
        assert_eq!(
            ending.end(&agent, Duration::from_millis(200)),
            Ok(Ended::Ended)
        );
        assert!(gone(&sleeper));
        assert_eq!(tree.shell.wait().unwrap().signal(), Some(libc::SIGKILL));
    }

    /// A live process that has the number of the agent but another start is not signalled.
    #[test]
    fn a_real_process_with_the_number_but_another_start_is_left_alone() {
        let mut tree = Tree::start("");
        let ending = HostEnding::new(real_fs());
        let mut agent = ending.identify(tree.shell.id()).unwrap();
        agent.started.push('0');
        assert_eq!(
            ending.end(&agent, Duration::from_millis(50)),
            Ok(Ended::Another)
        );
        assert!(tree.shell.try_wait().unwrap().is_none());
    }

    /// The agent exits by itself and is reaped: its number is nobody's, and ending it finds it gone.
    #[test]
    fn a_real_agent_that_is_gone_is_found_gone() {
        let mut shell = Command::new("sh").args(["-c", "exit 0"]).spawn().unwrap();
        let ending = HostEnding::new(real_fs());
        let agent = ending
            .identify(shell.id())
            .unwrap_or(process(shell.id(), "0"));
        shell.wait().unwrap();
        assert_eq!(
            ending.end(&agent, Duration::from_millis(50)),
            Ok(Ended::Gone)
        );
    }

    /// The agent exits for good after its identity was checked and before the first signal (held at the named moment):
    /// that is not an error, and the signal goes to nobody.
    #[test]
    fn a_real_agent_that_dies_between_the_look_and_the_kill_is_no_error() {
        let home = TestDir::new("worker-host-ending");
        let moments = TestMoments::open(home.path()).unwrap();
        moments.hold(VERIFIED.name()).unwrap();
        let mut tree = Tree::start("");
        let ending = Arc::new(HostEnding::with_moments(
            real_fs(),
            Arc::new(moments.clone()),
        ));
        let agent = ending.identify(tree.shell.id()).unwrap();
        let ender = {
            let ending = Arc::clone(&ending);
            std::thread::spawn(move || ending.end(&agent, Duration::from_secs(10)))
        };
        moments.wait_held(VERIFIED.name(), 1).unwrap();
        tree.shell.kill().unwrap();
        tree.shell.wait().unwrap();
        moments.release(VERIFIED.name()).unwrap();
        assert!(ender.join().unwrap().is_ok());
    }

    /// A kept program is held by number and start, signalled through the hold, and a number with another start (or a
    /// number nobody has) is not held at all, so it is never signalled.
    #[test]
    fn a_pinned_process_is_signalled_through_its_hold_and_a_stranger_is_not_held() {
        let mut tree = Tree::start("");
        let ending = HostEnding::new(real_fs());
        let who = ending.identify(tree.shell.id()).unwrap();
        let other = Process {
            started: format!("{}0", who.started),
            ..who.clone()
        };
        assert!(Pinned::open(real_fs(), &other).unwrap().is_none());
        let pinned = Pinned::open(real_fs(), &who).unwrap().unwrap();
        assert_eq!(pinned.pid(), who.pid);
        assert!(pinned.terminate().unwrap());
        assert_eq!(tree.shell.wait().unwrap().signal(), Some(libc::SIGTERM));
        // Gone and reaped: the hold is of a process that is no more, and nothing is sent to whatever has the number.
        assert!(!pinned.kill().unwrap());
        assert!(Pinned::open(real_fs(), &who).unwrap().is_none());
    }

    /// The number of a thread is no process that can be held (the system refuses to hold it): it is nobody's, the way a
    /// number that was taken again by a thread of some other program is.
    #[test]
    fn the_number_of_a_thread_is_no_process() {
        let (told, heard) = std::sync::mpsc::channel();
        let (let_go, wait) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            // SAFETY: gettid takes nothing and gives a number.
            told.send(unsafe { libc::syscall(libc::SYS_gettid) } as u32)
                .unwrap();
            let _ = wait.recv();
        });
        let tid = heard.recv().unwrap();
        assert!(real::Linux::new(real_fs()).open(tid).unwrap().is_none());
        let_go.send(()).unwrap();
        thread.join().unwrap();
    }
}
