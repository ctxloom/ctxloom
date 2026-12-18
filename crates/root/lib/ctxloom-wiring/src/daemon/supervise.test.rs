//! The supervisor on a world of the test's own: a virtual clock, a script of
//! server lives, and a stop or a health answer raised at a chosen time. No
//! test waits; each race is forced by the clock, the exit or the answer.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use coded_diagnostic::Report;
use ctxloom_compose::daemon::Health;

use super::{
    backoff, classify, crashes_after, run, Ended, Exited, Means, Misread, Phase, Seen, Server,
    BACKOFF_FIRST, BACKOFF_MAX, CRASH_CAP, GRACE, HEALTHY_RESET, HEALTH_EVERY, LOOK_EVERY,
    START_BOUND,
};

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// What a server's health says `since` it was started.
type Looks = Box<dyn Fn(Duration) -> Seen>;

/// One server the supervisor will spawn: how long it lives and how it ends
/// on its own, and what it says of its health while it does.
struct Life {
    lasts: Option<Duration>,
    how: Exited,
    looks: Looks,
}

fn ready() -> Seen {
    Seen {
        health: Health::Ready,
        phase: Some(Phase::Serving),
    }
}

/// A server that serves and ends as `how` after `lasts`.
fn serving(lasts: Duration, how: Exited) -> Life {
    Life {
        lasts: Some(lasts),
        how,
        looks: Box::new(|_| ready()),
    }
}

/// A server that is seen serving, and crashes a look later.
fn crashing() -> Life {
    serving(LOOK_EVERY, Exited::Crashed("exit 32".into()))
}

/// A server that crashes before it is ever looked at.
fn crashing_unseen() -> Life {
    serving(Duration::ZERO, Exited::Crashed("exit 32".into()))
}

/// A server that serves for ever, until `looks` says otherwise.
fn forever(looks: impl Fn(Duration) -> Seen + 'static) -> Life {
    Life {
        lasts: None,
        how: Exited::Clean,
        looks: Box::new(looks),
    }
}

struct State {
    spawned_at: Duration,
    life: Life,
    ended: Option<Exited>,
}

struct World {
    clock: Cell<Duration>,
    lives: RefCell<std::collections::VecDeque<Life>>,
    states: RefCell<Vec<State>>,
    stop_at: Cell<Option<Duration>>,
    replaced: Cell<bool>,
    said: RefCell<Vec<String>>,
    recorded: RefCell<Vec<Option<u32>>>,
    killed: RefCell<Vec<u32>>,
    terminated: RefCell<Vec<u32>>,
    /// The pids captured, and what was done to the server, in order.
    captured: RefCell<Vec<u32>>,
    order: RefCell<Vec<&'static str>>,
    /// How long one look takes (a health check that times out costs its
    /// whole bound); the clock moves by it.
    look_cost: Cell<Duration>,
    /// A kill that leaves the process there.
    kill_fails: Cell<bool>,
    /// A server that does not stop when asked.
    deaf: Cell<bool>,
    /// The home config's misreading, while it does not read.
    misread: RefCell<Option<Misread>>,
    /// The pids of the servers that recorded, themselves, that they served.
    proved: RefCell<Vec<u32>>,
}

struct Fake<'a> {
    world: &'a World,
    index: usize,
}

impl Server for Fake<'_> {
    fn id(&self) -> u32 {
        100 + u32::try_from(self.index).expect("few spawns")
    }

    fn exited(&mut self) -> Option<Exited> {
        let now = self.world.clock.get();
        let mut states = self.world.states.borrow_mut();
        let state = &mut states[self.index];
        if state.ended.is_none() {
            if let Some(lasts) = state.life.lasts {
                if now >= state.spawned_at + lasts {
                    state.ended = Some(state.life.how.clone());
                }
            }
        }
        state.ended.clone()
    }
}

impl World {
    fn new(lives: Vec<Life>) -> World {
        World {
            clock: Cell::new(Duration::ZERO),
            lives: RefCell::new(lives.into()),
            states: RefCell::new(Vec::new()),
            stop_at: Cell::new(None),
            replaced: Cell::new(false),
            said: RefCell::new(Vec::new()),
            recorded: RefCell::new(Vec::new()),
            killed: RefCell::new(Vec::new()),
            terminated: RefCell::new(Vec::new()),
            captured: RefCell::new(Vec::new()),
            order: RefCell::new(Vec::new()),
            look_cost: Cell::new(Duration::ZERO),
            kill_fails: Cell::new(false),
            deaf: Cell::new(false),
            misread: RefCell::new(None),
            proved: RefCell::new(Vec::new()),
        }
    }

    fn spawns(&self) -> usize {
        self.states.borrow().len()
    }

    fn spawned_at(&self, index: usize) -> Duration {
        self.states.borrow()[index].spawned_at
    }

    fn end_process(&self, pid: u32, how: Exited) -> Result<(), String> {
        let mut states = self.states.borrow_mut();
        let state = &mut states[usize::try_from(pid - 100).expect("a pid of ours")];
        state.ended.get_or_insert(how);
        Ok(())
    }

    fn run(&self) -> Ended {
        let spawn = || -> Result<Box<dyn Server + '_>, String> {
            let life = self
                .lives
                .borrow_mut()
                .pop_front()
                .ok_or("the script ran out of servers")?;
            let mut states = self.states.borrow_mut();
            states.push(State {
                spawned_at: self.clock.get(),
                life,
                ended: None,
            });
            Ok(Box::new(Fake {
                world: self,
                index: states.len() - 1,
            }))
        };
        let look = |pid: u32| {
            self.clock.set(self.clock.get() + self.look_cost.get());
            let states = self.states.borrow();
            let state = &states[usize::try_from(pid - 100).expect("a pid of ours")];
            (state.life.looks)(self.clock.get() - state.spawned_at)
        };
        let wait = |span: Duration| self.clock.set(self.clock.get() + span);
        let now = || self.clock.get();
        let asked = || self.stop_at.get().is_some_and(|at| self.clock.get() >= at);
        let terminate = |pid: u32| {
            self.terminated.borrow_mut().push(pid);
            match self.deaf.get() {
                true => Ok(()),
                false => self.end_process(pid, Exited::Clean),
            }
        };
        let capture = |pid: u32| {
            self.captured.borrow_mut().push(pid);
            self.order.borrow_mut().push("capture");
            vec![
                format!("thread of {pid}: parked"),
                "second thread".to_string(),
            ]
        };
        let kill = |pid: u32| {
            self.order.borrow_mut().push("kill");
            self.killed.borrow_mut().push(pid);
            match self.kill_fails.get() {
                true => Err("not permitted".to_string()),
                false => self.end_process(pid, Exited::Crashed("killed".into())),
            }
        };
        let replaced = || self.replaced.get();
        let record = |pid: Option<u32>| self.recorded.borrow_mut().push(pid);
        let say = |line: &str| self.said.borrow_mut().push(line.to_string());
        let served = |pid: u32| self.proved.borrow().contains(&pid);
        let configured = || match self.misread.borrow().clone() {
            Some(misread) => Err(misread),
            None => Ok(()),
        };
        run(&Means {
            configured: &configured,
            spawn: &spawn,
            look: &look,
            wait: &wait,
            now: &now,
            asked_to_stop: &asked,
            terminate: &terminate,
            kill: &kill,
            capture: &capture,
            replaced: &replaced,
            record: &record,
            served: &served,
            say: &say,
        })
    }
}

/// A home config that does not read ends supervision before any server starts, naming why; nothing
/// is waited on (owner ruling D26, 2026-12-05).
#[test]
fn a_home_config_that_does_not_read_ends_supervision_before_any_server_starts() {
    let world = World::new(vec![serving(secs(5), Exited::Clean)]);
    let misread = Misread(Report::new("library-application-config-unparsable"));
    *world.misread.borrow_mut() = Some(misread.clone());
    assert_eq!(world.run(), Ended::Misconfigured(misread));
    assert_eq!(world.spawns(), 0, "no server was started");
    assert_eq!(world.clock.get(), Duration::ZERO, "nothing was waited on");
}

/// The exit codes: 0 ends supervision, the lock held by another ends it, and anything else, a
/// failure's 32, a panic's 101 or a signal's, is a crash.
#[test]
fn an_exit_is_classified_by_its_code() {
    assert_eq!(classify(Some(0), "exit 0"), Exited::Clean);
    let held = ctxloom_compose::LibError::DaemonInstanceHeld {
        lock: String::new(),
    };
    let held = cli_support::ExitClass::exit(&held).code(false);
    assert_eq!(classify(Some(i32::from(held)), "x"), Exited::Held);
    for (code, how) in [
        (Some(32), "exit 32"),
        (Some(101), "exit 101"),
        (None, "signal 9"),
    ] {
        assert_eq!(classify(code, how), Exited::Crashed(how.to_string()));
    }
}

/// A signal, a panic (101) and exit 32 are crashes: the server is started again, and supervision
/// ends only when one exits 0 (owner ruling 2).
#[test]
fn a_crash_by_a_signal_a_panic_or_a_failure_is_restarted() {
    let crash = |how: &str| serving(secs(5), Exited::Crashed(how.to_string()));
    let world = World::new(vec![
        crash("signal 9"),
        crash("exit 101"),
        crash("exit 32"),
        serving(secs(5), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(world.spawns(), 4, "each crash was followed by a start");
}

/// A clean exit (a plain or drain stop, or its idle end) ends supervision: nothing is started
/// again.
#[test]
fn a_clean_exit_ends_supervision() {
    let world = World::new(vec![serving(secs(5), Exited::Clean), crashing()]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(world.spawns(), 1);
}

/// A server that lost the lock to another is not restarted: its spawner reads the exit as another
/// daemon to wait for.
#[test]
fn a_server_that_lost_the_lock_is_not_restarted() {
    let world = World::new(vec![serving(secs(1), Exited::Held), crashing()]);
    assert_eq!(world.run(), Ended::Held);
    assert_eq!(world.spawns(), 1);
}

/// The cap: five crashes with no healthy service between and the supervisor gives up, saying why
/// and the last cause, and starts no sixth.
#[test]
fn a_crash_loop_stops_the_supervisor() {
    let world = World::new((0..8).map(|_| crashing()).collect());
    let Ended::CrashLoop(why) = world.run() else {
        panic!("the loop was not given up on");
    };
    assert_eq!(world.spawns(), CRASH_CAP);
    assert!(why.contains(&format!("{CRASH_CAP} crashes")), "{why}");
    assert!(
        why.contains(&format!("{} minutes", HEALTHY_RESET.as_secs() / 60)),
        "the healthy span that clears the count is said: {why}"
    );
    assert!(why.contains("exit 32"), "the last cause is said: {why}");
}

/// A server that served healthily for the reset span before it crashed clears the count: crashes
/// with such service between are no loop.
#[test]
fn crashes_after_healthy_service_are_no_loop() {
    let healthy = HEALTHY_RESET + secs(1);
    let mut lives: Vec<Life> = (0..CRASH_CAP * 2)
        .map(|_| serving(healthy, Exited::Crashed("exit 32".into())))
        .collect();
    lives.push(serving(secs(1), Exited::Clean));
    let world = World::new(lives);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(world.spawns(), CRASH_CAP * 2 + 1);
}

/// The loop that was observed: each cycle is a server that serves for a moment, is judged wedged
/// and killed, then waits its backoff. A cycle takes longer than a minute, so a count per minute
/// never held five; the count of crashes with no healthy service between does.
#[test]
fn wedge_cycles_longer_than_a_minute_each_still_trip_the_cap() {
    let wedged = || {
        forever(|since| match since < secs(5) {
            true => ready(),
            false => answers(Health::Down, None),
        })
    };
    let world = World::new((0..CRASH_CAP * 2).map(|_| wedged()).collect());
    let Ended::CrashLoop(why) = world.run() else {
        panic!("the wedge loop was not given up on");
    };
    assert_eq!(world.spawns(), CRASH_CAP);
    assert!(why.contains("did not serve"), "{why}");
    let spanned = world.clock.get();
    assert!(
        spanned > secs(60) + secs(4 * 5),
        "the cycles were slower than the old window could count: {spanned:?}"
    );
}

/// A crash after healthy service starts the count again: three crashes, an hour served, then three
/// more are six crashes in all but never five without service between, and the backoff after the
/// long one is the first.
#[test]
fn a_crash_after_an_hour_of_service_starts_again_from_one() {
    let mut lives: Vec<Life> = (0..3).map(|_| crashing()).collect();
    lives.push(serving(secs(3600), Exited::Crashed("exit 32".into())));
    lives.extend((0..3).map(|_| crashing()));
    lives.push(serving(secs(1), Exited::Clean));
    let world = World::new(lives);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(world.spawns(), 8);
    let waited = world.spawned_at(4) - world.spawned_at(3) - secs(3600);
    assert!(
        waited <= BACKOFF_FIRST + LOOK_EVERY * 2,
        "the count restarted, so the wait is the first backoff: {waited:?}"
    );
}

/// Service just short of the reset span does not clear the crash count.
#[test]
fn service_just_short_of_the_reset_span_does_not_clear_the_count() {
    let mut lives: Vec<Life> = (0..CRASH_CAP - 1).map(|_| crashing()).collect();
    lives.push(serving(
        HEALTHY_RESET - secs(10),
        Exited::Crashed("exit 32".into()),
    ));
    lives.push(serving(secs(1), Exited::Clean));
    let world = World::new(lives);
    assert!(matches!(world.run(), Ended::CrashLoop(_)));
    assert_eq!(world.spawns(), CRASH_CAP);
}

/// The service that clears the count is unbroken: a server that was Ready for most of the span,
/// answered not-Ready once, and was Ready again only briefly before it crashed has not served the
/// span.
#[test]
fn a_break_in_the_service_restarts_the_reckoning_of_it() {
    let broken_at = HEALTHY_RESET - secs(60);
    let mut lives: Vec<Life> = (0..CRASH_CAP - 1).map(|_| crashing()).collect();
    lives.push(Life {
        lasts: Some(HEALTHY_RESET + secs(60)),
        how: Exited::Crashed("exit 32".into()),
        looks: Box::new(
            move |since| match since >= broken_at && since < broken_at + secs(4) {
                true => answers(Health::Warming, Some(Phase::Serving)),
                false => ready(),
            },
        ),
    });
    lives.push(serving(secs(1), Exited::Clean));
    let world = World::new(lives);
    assert!(matches!(world.run(), Ended::CrashLoop(_)));
    assert_eq!(world.spawns(), CRASH_CAP);
}

/// The count's rule, alone: a crash is the next of the run unless the server before it served
/// healthily for the reset span, which makes it the first.
#[test]
fn the_count_grows_unless_the_server_served_the_reset_span() {
    assert_eq!(crashes_after(0, Duration::ZERO), 1);
    assert_eq!(crashes_after(3, Duration::ZERO), 4);
    assert_eq!(crashes_after(3, HEALTHY_RESET - Duration::from_nanos(1)), 4);
    assert_eq!(crashes_after(3, HEALTHY_RESET), 1);
    assert_eq!(crashes_after(3, HEALTHY_RESET * 6), 1);
}

/// The backoff: a restart waits 1 s after the first crash of the window, then doubles, to a
/// ceiling.
#[test]
fn the_backoff_doubles_to_a_ceiling() {
    assert_eq!(backoff(1), BACKOFF_FIRST);
    assert_eq!(backoff(2), BACKOFF_FIRST * 2);
    assert_eq!(backoff(3), BACKOFF_FIRST * 4);
    assert_eq!(backoff(40), BACKOFF_MAX);
    let world = World::new(vec![
        crashing(),
        crashing(),
        crashing(),
        serving(secs(1), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    let gaps: Vec<Duration> = (1..4)
        .map(|i| world.spawned_at(i) - world.spawned_at(i - 1))
        .collect();
    assert_eq!(
        gaps,
        vec![
            secs(1) + LOOK_EVERY,
            secs(2) + LOOK_EVERY,
            secs(4) + LOOK_EVERY
        ]
    );
}

/// A stop asked while the server is in its backoff ends supervision there: no server is started
/// after it (an install's stop ends it).
#[test]
fn a_stop_asked_in_the_backoff_ends_supervision_without_a_restart() {
    let world = World::new(vec![crashing(), crashing()]);
    world.stop_at.set(Some(LOOK_EVERY + BACKOFF_FIRST / 2));
    assert_eq!(world.run(), Ended::Stopped);
    assert_eq!(world.spawns(), 1);
}

/// A stop asked while the server runs asks the server to stop, and its exit is a stop, not a crash:
/// it is not restarted.
#[test]
fn a_stop_asked_while_the_server_runs_ends_it_and_is_not_a_crash() {
    let world = World::new(vec![forever(|_| ready()), crashing()]);
    world.stop_at.set(Some(secs(30)));
    assert_eq!(world.run(), Ended::Stopped);
    assert_eq!(world.spawns(), 1);
    assert_eq!(*world.terminated.borrow(), vec![100], "asked to stop");
    assert!(world.killed.borrow().is_empty(), "it stopped when asked");
}

/// The stop and the server's kill race: the server was killed (by `daemon stop`, after it signalled
/// the supervisor) and the supervisor was asked in the same look. It is a stop, never a crash to
/// restart.
#[test]
fn a_server_that_exits_as_the_stop_is_asked_is_not_restarted() {
    let world = World::new(vec![
        serving(secs(10), Exited::Crashed("signal 9".into())),
        crashing(),
    ]);
    world.stop_at.set(Some(secs(10)));
    assert_eq!(world.run(), Ended::Stopped);
    assert_eq!(world.spawns(), 1);
}

/// A server that does not stop when asked is killed after the grace.
#[test]
fn a_server_deaf_to_the_stop_is_killed_after_the_grace() {
    let world = World::new(vec![forever(|_| ready())]);
    world.deaf.set(true);
    world.stop_at.set(Some(secs(1)));
    assert_eq!(world.run(), Ended::Stopped);
    assert_eq!(*world.terminated.borrow(), vec![100]);
    assert_eq!(*world.killed.borrow(), vec![100]);
    assert!(world.clock.get() >= secs(1) + GRACE, "the grace was waited");
}

/// The supervisor never re-executes a replaced binary: it ends, and says so, instead of starting
/// the old executable's server again (ruling 2).
#[test]
fn a_replaced_executable_is_not_started_again() {
    let world = World::new(vec![crashing(), serving(secs(1), Exited::Clean)]);
    // Replaced while the first server runs.
    world.replaced.set(true);
    assert_eq!(world.run(), Ended::Replaced);
    assert_eq!(world.spawns(), 0);
    assert!(
        world.said.borrow().iter().any(|l| l.contains("replaced")),
        "it said why: {:?}",
        world.said.borrow()
    );
}

/// The pid of the running server is recorded when it starts and cleared when it is gone, for
/// `daemon stop` to find.
#[test]
fn the_servers_pid_is_recorded_while_it_runs() {
    let world = World::new(vec![crashing(), serving(secs(1), Exited::Clean)]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(
        *world.recorded.borrow(),
        vec![Some(100), None, Some(101), None]
    );
}

/// The look that first finds the server serving is said once, with its pid: the supervisor's
/// observable that a server it supervises has served, which a kill of the server is forced after.
#[test]
fn the_first_look_that_finds_the_server_serving_is_said_once() {
    let world = World::new(vec![serving(secs(30), Exited::Clean)]);
    assert_eq!(world.run(), Ended::Clean);
    let said = world.said.borrow();
    let serving: Vec<&String> = said
        .iter()
        .filter(|line| line.contains("serving"))
        .collect();
    assert_eq!(serving, ["the server (pid 100) is serving"], "{said:?}");
}

fn answers(health: Health, phase: Option<Phase>) -> Seen {
    Seen { health, phase }
}

/// A server that answered and then stops answering its health is killed after the grace (never
/// before it) and restarted as a crash (U2).
#[test]
fn a_server_that_stops_answering_is_killed_after_the_grace_and_restarted() {
    let silent_from = secs(20);
    let world = World::new(vec![
        forever(move |since| match since < silent_from {
            true => ready(),
            false => answers(Health::Down, None),
        }),
        serving(secs(1), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(*world.killed.borrow(), vec![100], "its pid was killed");
    assert_eq!(world.spawns(), 2, "and a server started again");
    let silent_looks = world.spawned_at(1) - BACKOFF_FIRST;
    assert!(
        silent_looks >= silent_from + GRACE,
        "killed no sooner than the grace after it fell silent: {silent_looks:?}"
    );
    assert!(
        silent_looks <= silent_from + GRACE + HEALTH_EVERY + secs(1),
        "and soon after it: {silent_looks:?}"
    );
}

/// A server that goes quiet and answers again within the grace is left alone.
#[test]
fn a_server_that_answers_again_within_the_grace_is_not_killed() {
    let world = World::new(vec![
        forever(
            |since| match since >= secs(20) && since < secs(20) + GRACE - secs(4) {
                true => answers(Health::Down, None),
                false => ready(),
            },
        ),
        crashing(),
    ]);
    world.stop_at.set(Some(secs(120)));
    assert_eq!(world.run(), Ended::Stopped);
    assert!(world.killed.borrow().is_empty());
    assert_eq!(world.spawns(), 1);
}

/// NOT_SERVING while the phase says SERVING is a wedge: killed and restarted.
#[test]
fn not_serving_while_the_phase_is_serving_is_a_wedge() {
    for health in [Health::Stalled, Health::Warming] {
        let world = World::new(vec![
            forever(move |since| match since < secs(10) {
                true => ready(),
                false => answers(health, Some(Phase::Serving)),
            }),
            serving(secs(1), Exited::Clean),
        ]);
        assert_eq!(world.run(), Ended::Clean, "{health:?}");
        assert_eq!(*world.killed.borrow(), vec![100], "{health:?}");
    }
}

/// NOT_SERVING while draining or stopping is a stop in progress, never a wedge: over any time the
/// server is left alone, and its own exit ends supervision (U2).
#[test]
fn not_serving_while_draining_or_stopping_is_left_alone() {
    for (health, phase) in [
        (Health::Warming, Phase::Leaving),
        (Health::Stalled, Phase::Leaving),
    ] {
        let leaves = secs(3600);
        let world = World::new(vec![
            Life {
                lasts: Some(leaves),
                how: Exited::Clean,
                looks: Box::new(move |since| match since < secs(10) {
                    true => ready(),
                    false => answers(health, Some(phase)),
                }),
            },
            crashing(),
        ]);
        assert_eq!(world.run(), Ended::Clean, "{health:?}");
        assert!(world.killed.borrow().is_empty(), "{health:?}");
        assert_eq!(world.spawns(), 1);
    }
}

/// A server last seen leaving that then falls silent (its listener went before it did) is a stop in
/// progress too.
#[test]
fn silence_after_leaving_is_left_alone() {
    let world = World::new(vec![Life {
        lasts: Some(secs(3600)),
        how: Exited::Clean,
        looks: Box::new(|since| match since < secs(10) {
            true => answers(Health::Warming, Some(Phase::Leaving)),
            false => answers(Health::Down, None),
        }),
    }]);
    assert_eq!(world.run(), Ended::Clean);
    assert!(world.killed.borrow().is_empty());
}

/// STARTING is waited on up to the start bound, then it is a wedge (killed after the grace); before
/// the bound it is never one.
#[test]
fn a_server_starting_past_the_start_bound_is_a_wedge() {
    let starting = || answers(Health::Warming, Some(Phase::Starting));
    let world = World::new(vec![Life {
        lasts: Some(START_BOUND - secs(1)),
        how: Exited::Clean,
        looks: Box::new(move |_| starting()),
    }]);
    assert_eq!(world.run(), Ended::Clean);
    assert!(world.killed.borrow().is_empty(), "within the bound");

    // The second server of the run: a first one that never served is no
    // restart's to speak of (see below).
    let world = World::new(vec![
        crashing(),
        forever(move |_| starting()),
        serving(secs(1), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(*world.killed.borrow(), vec![101]);
    // The first crash is out of the window by then: the backoff is the first.
    let killed_at = world.spawned_at(2) - backoff(1) - world.spawned_at(1);
    assert!(killed_at >= START_BOUND + GRACE, "{killed_at:?}");
    assert!(
        killed_at <= START_BOUND + GRACE + HEALTH_EVERY + secs(1),
        "{killed_at:?}"
    );
}

/// A server that never answers at all is a start that hangs: the same start bound applies.
#[test]
fn a_server_that_never_answers_is_a_wedge_past_the_start_bound() {
    let world = World::new(vec![
        crashing(),
        forever(|_| answers(Health::Down, None)),
        serving(secs(1), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(*world.killed.borrow(), vec![101]);
    assert!(world.spawned_at(2) - world.spawned_at(1) >= START_BOUND + GRACE);
}

/// A kill that does not take (the process is still there) is no restart: the server is looked at
/// again, and killed again after another grace.
#[test]
fn a_wedged_server_that_survives_the_kill_is_not_restarted_over() {
    let world = World::new(vec![
        forever(|since| match since < secs(5) {
            true => ready(),
            false => answers(Health::Down, None),
        }),
        crashing(),
    ]);
    world.kill_fails.set(true);
    world.stop_at.set(Some(secs(60)));
    assert_eq!(world.run(), Ended::Stopped);
    assert_eq!(world.spawns(), 1, "never started over a live server");
    assert!(world.killed.borrow().len() >= 2, "killed again");
}

/// A kill that cannot be sent says why, once for each attempt, beside "still there": a log that
/// names only the server that did not go cannot tell a server that outlives a kill from a kill that
/// was never sent (a `PATH` without `kill` was the second, ninety times over).
#[test]
fn a_kill_that_could_not_be_sent_says_why() {
    let world = World::new(vec![forever(|since| match since < secs(5) {
        true => ready(),
        false => answers(Health::Down, None),
    })]);
    world.kill_fails.set(true);
    world.stop_at.set(Some(secs(60)));
    assert_eq!(world.run(), Ended::Stopped);
    let said = world.said.borrow();
    let unsent = said
        .iter()
        .filter(|l| l.contains("the kill could not be sent: not permitted"))
        .count();
    assert!(unsent >= 2, "each attempt says why: {said:?}");
}

/// A FIRST server that exits before it was ever seen serving ends supervision, naming why; a second
/// start would be the same start (owner ruling D26, 2026-12-05).
#[test]
fn a_first_server_that_never_served_is_not_restarted() {
    let world = World::new(vec![crashing_unseen(), serving(secs(1), Exited::Clean)]);
    let Ended::NeverServed(why) = world.run() else {
        panic!("the first server's end was not told");
    };
    assert!(why.contains("exit 32"), "the cause is said: {why}");
    assert_eq!(world.spawns(), 1);
    assert_eq!(world.clock.get(), Duration::ZERO, "no backoff was waited");
}

/// A first server that recorded, itself, that it served is a server that served, whether or not a
/// look found it so before it was killed: it is restarted, not abandoned.
#[test]
fn a_first_server_that_proved_it_served_and_is_killed_before_a_look_is_restarted() {
    let world = World::new(vec![
        Life {
            how: Exited::Crashed("killed".into()),
            ..crashing_unseen()
        },
        serving(secs(1), Exited::Clean),
    ]);
    world.proved.borrow_mut().push(100);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(world.spawns(), 2, "restarted once");
}

/// A server's proof is its own: another's record does not make the first one a server that served.
#[test]
fn a_first_server_is_not_judged_served_by_another_servers_proof() {
    let world = World::new(vec![crashing_unseen(), serving(secs(1), Exited::Clean)]);
    world.proved.borrow_mut().push(101);
    assert!(matches!(world.run(), Ended::NeverServed(_)));
    assert_eq!(world.spawns(), 1);
}

/// The same holds for a first server that never came up and was killed as wedged.
#[test]
fn a_first_server_killed_as_wedged_before_it_served_is_not_restarted() {
    let world = World::new(vec![
        forever(|_| answers(Health::Down, None)),
        serving(secs(1), Exited::Clean),
    ]);
    assert!(matches!(world.run(), Ended::NeverServed(_)));
    assert_eq!(*world.killed.borrow(), vec![100]);
    assert_eq!(world.spawns(), 1);
}

/// Only the first server is held to it: a later one that crashes unseen is a crash like any other,
/// restarted under the backoff.
#[test]
fn a_later_server_that_never_served_is_restarted() {
    let world = World::new(vec![
        crashing(),
        crashing_unseen(),
        serving(secs(1), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(world.spawns(), 3);
}

/// The next wedge names its own cause: the look that made the supervisor suspect is in the log,
/// with its health and phase, when the suspicion began.
#[test]
fn the_look_that_made_it_suspect_is_said() {
    let world = World::new(vec![
        forever(|since| match since < secs(5) {
            true => ready(),
            false => answers(Health::Down, None),
        }),
        serving(secs(1), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    let said = world.said.borrow();
    let suspect = said
        .iter()
        .find(|l| l.contains("looks wedged"))
        .unwrap_or_else(|| panic!("the suspicion is said: {said:?}"));
    assert!(
        suspect.contains("pid 100") && suspect.contains("Down") && suspect.contains("phase"),
        "{suspect}"
    );
    let killing = said
        .iter()
        .find(|l| l.contains("is wedged: killing it"))
        .expect("the kill is said");
    assert!(
        killing.contains("Down"),
        "the look is with the kill: {killing}"
    );
}

/// A server that exits on its own (its idle exit) withdraws its advertisement before its process is
/// gone: a supervisor that looks in between finds no advertisement, which is a server leaving, not
/// one wedged. Nothing is said of a wedge and nothing killed.
#[test]
fn a_server_that_withdrew_its_advertisement_after_serving_is_not_called_wedged() {
    let world = World::new(vec![Life {
        lasts: Some(secs(9)),
        how: Exited::Clean,
        looks: Box::new(|since| match since < secs(5) {
            true => ready(),
            false => answers(Health::Down, Some(Phase::Withdrawn)),
        }),
    }]);
    assert_eq!(world.run(), Ended::Clean);
    let said = world.said.borrow();
    assert!(said.iter().all(|l| !l.contains("wedged")), "{said:?}");
    assert!(world.killed.borrow().is_empty());
}

/// A server that has never been seen serving has no advertisement either, and is judged by its
/// start's bound as before: withdrawn is no licence to hang.
#[test]
fn a_server_never_seen_serving_with_no_advertisement_is_still_killed_past_its_start() {
    let world = World::new(vec![forever(|_| {
        answers(Health::Down, Some(Phase::Withdrawn))
    })]);
    assert!(matches!(world.run(), Ended::NeverServed(_)));
    assert_eq!(*world.killed.borrow(), vec![100]);
}

/// The capture is taken while the server is still there: before the kill, once, and each of its
/// lines is in the log.
#[test]
fn a_wedged_server_is_captured_before_it_is_killed_and_the_capture_is_said() {
    let world = World::new(vec![
        forever(|since| match since < secs(5) {
            true => ready(),
            false => answers(Health::Down, None),
        }),
        serving(secs(1), Exited::Clean),
    ]);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(*world.captured.borrow(), vec![100]);
    assert_eq!(*world.order.borrow(), vec!["capture", "kill"]);
    let said = world.said.borrow();
    assert!(
        said.iter().any(|l| l.contains("thread of 100: parked")),
        "{said:?}"
    );
    assert!(said.iter().any(|l| l.contains("second thread")), "{said:?}");
}

/// A server that is not wedged is never captured.
#[test]
fn a_healthy_server_is_not_captured() {
    let world = World::new(vec![serving(secs(60), Exited::Clean)]);
    assert_eq!(world.run(), Ended::Clean);
    assert!(world.captured.borrow().is_empty());
    assert!(world
        .said
        .borrow()
        .iter()
        .all(|l| !l.contains("looks wedged")));
}

/// A genuinely stuck loop is still killed when each look costs the supervisor's full health bound:
/// the longer bound delays the kill by looks, not for ever.
#[test]
fn a_stuck_server_is_killed_though_every_look_takes_the_whole_health_bound() {
    let world = World::new(vec![
        forever(|since| match since < secs(30) {
            true => ready(),
            false => answers(Health::Down, None),
        }),
        serving(secs(1), Exited::Clean),
    ]);
    world
        .look_cost
        .set(ctxloom_compose::daemon::SUPERVISED_HEALTH_WAIT);
    assert_eq!(world.run(), Ended::Clean);
    assert_eq!(*world.killed.borrow(), vec![100]);
    // Down from 30 s; the kill, then the backoff, then the restart.
    let restarted = world.spawned_at(1);
    let bound = secs(30)
        + GRACE
        + HEALTH_EVERY
        + ctxloom_compose::daemon::SUPERVISED_HEALTH_WAIT * 3
        + backoff(1);
    assert!(restarted <= bound, "{restarted:?} vs {bound:?}");
}
