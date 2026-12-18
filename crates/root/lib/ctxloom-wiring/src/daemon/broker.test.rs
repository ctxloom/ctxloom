//! The broker watch on a world of the test's own: a virtual clock and a
//! script of broker lives. No test waits; each race is forced by the clock.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;

use ctxloom_compose::daemon::Health;

use super::super::broker_error::BrokerError;
use super::super::supervise::{
    self, backoff, Ended, Exited, Means, Phase, Seen, Server, CRASH_CAP, GRACE, HEALTHY_RESET,
    HEALTH_EVERY, LOOK_EVERY,
};
use super::{Broker, BrokerMeans, Endpoint, Guard, Process, Unstarted, READY_BOUND};

fn missing() -> BrokerError {
    BrokerError::Missing {
        path: "/nowhere/nats-server".to_string(),
    }
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// One broker the supervisor will spawn, as it behaves.
#[derive(Clone)]
struct Life {
    /// It answers JetStream this long after it is spawned; never when none.
    ready_after: Option<Duration>,
    /// It stops answering this long after it is spawned (it is wedged).
    mute_after: Option<Duration>,
    /// It exits on its own this long after it is spawned.
    lasts: Option<Duration>,
}

/// A broker that is ready at once and stays so.
fn steady() -> Life {
    Life {
        ready_after: Some(Duration::ZERO),
        mute_after: None,
        lasts: None,
    }
}

/// A broker that is ready at once and exits `lasts` after it is spawned.
fn short_lived(lasts: Duration) -> Life {
    Life {
        lasts: Some(lasts),
        ..steady()
    }
}

/// A broker that is ready, then answers no more.
fn wedging(after: Duration) -> Life {
    Life {
        mute_after: Some(after),
        ..steady()
    }
}

/// A broker that is up and never answers.
fn mute() -> Life {
    Life {
        ready_after: None,
        ..steady()
    }
}

struct Spawned {
    at: Duration,
    life: Life,
    ended: bool,
}

type Script = Result<Life, Unstarted>;

struct World {
    clock: Cell<Duration>,
    script: RefCell<VecDeque<Script>>,
    spawned: RefCell<Vec<Spawned>>,
    stop_at: Cell<Option<Duration>>,
    deaf: Cell<bool>,
    said: RefCell<Vec<String>>,
    published: RefCell<Vec<u32>>,
    withdrawn: Cell<usize>,
    downed: Cell<usize>,
    gave_up: RefCell<Vec<BrokerError>>,
    terminated: RefCell<Vec<u32>>,
    killed: RefCell<Vec<u32>>,
    /// What was done, in order, to the broker and the server.
    order: RefCell<Vec<String>>,
}

struct Fake<'a> {
    world: &'a World,
    index: usize,
}

impl Process for Fake<'_> {
    fn endpoint(&self) -> Option<Endpoint> {
        Some(Endpoint {
            url: format!("nats://fake:{}", self.id()),
            token: "token".to_string(),
        })
    }

    fn id(&self) -> u32 {
        200 + u32::try_from(self.index).expect("few spawns")
    }

    fn exited(&mut self) -> bool {
        let now = self.world.clock.get();
        let mut spawned = self.world.spawned.borrow_mut();
        let this = &mut spawned[self.index];
        if this.life.lasts.is_some_and(|lasts| now >= this.at + lasts) {
            this.ended = true;
        }
        this.ended
    }

    fn ready(&mut self) -> bool {
        let now = self.world.clock.get();
        if self.exited() {
            return false;
        }
        let spawned = self.world.spawned.borrow();
        let this = &spawned[self.index];
        let up = this
            .life
            .ready_after
            .is_some_and(|after| now >= this.at + after);
        let muted = this
            .life
            .mute_after
            .is_some_and(|after| now >= this.at + after);
        up && !muted
    }
}

impl World {
    fn new(script: Vec<Script>) -> World {
        World {
            clock: Cell::new(Duration::ZERO),
            script: RefCell::new(script.into()),
            spawned: RefCell::new(Vec::new()),
            stop_at: Cell::new(None),
            deaf: Cell::new(false),
            said: RefCell::new(Vec::new()),
            published: RefCell::new(Vec::new()),
            withdrawn: Cell::new(0),
            downed: Cell::new(0),
            gave_up: RefCell::new(Vec::new()),
            terminated: RefCell::new(Vec::new()),
            killed: RefCell::new(Vec::new()),
            order: RefCell::new(Vec::new()),
        }
    }

    fn lives(lives: Vec<Life>) -> World {
        World::new(lives.into_iter().map(Ok).collect())
    }

    fn spawns(&self) -> usize {
        self.spawned.borrow().len()
    }

    fn spawned_at(&self, index: usize) -> Duration {
        self.spawned.borrow()[index].at
    }

    fn advance(&self, span: Duration) {
        self.clock.set(self.clock.get() + span);
    }

    fn end_process(&self, pid: u32) {
        self.spawned.borrow_mut()[usize::try_from(pid - 200).expect("ours")].ended = true;
    }

    /// Step the watch until the clock reaches `until`.
    fn drive<'a>(&self, broker: &mut Broker<'a>, means: &BrokerMeans<'a>, until: Duration) {
        while self.clock.get() < until {
            broker.step(means);
            self.advance(LOOK_EVERY);
        }
    }
}

/// Bind `$means` to the broker's means over `$world`: locals, because each
/// closure borrows the world.
macro_rules! means {
    ($world:expr => $means:ident) => {
        let world: &World = &$world;
        let spawn = || {
            let life = world
                .script
                .borrow_mut()
                .pop_front()
                .ok_or_else(|| Unstarted::Permanent(missing()))??;
            let mut spawned = world.spawned.borrow_mut();
            spawned.push(Spawned {
                at: world.clock.get(),
                life,
                ended: false,
            });
            world.order.borrow_mut().push("broker spawn".to_string());
            Ok(Box::new(Fake {
                world,
                index: spawned.len() - 1,
            }) as Box<dyn Process + '_>)
        };
        let wait = |span| world.advance(span);
        let now = || world.clock.get();
        let asked = || {
            world
                .stop_at
                .get()
                .is_some_and(|at| world.clock.get() >= at)
        };
        let terminate = |pid| {
            world.terminated.borrow_mut().push(pid);
            world
                .order
                .borrow_mut()
                .push("broker terminate".to_string());
            if !world.deaf.get() {
                world.end_process(pid);
            }
            Ok(())
        };
        let kill = |pid| {
            world.killed.borrow_mut().push(pid);
            world.order.borrow_mut().push("broker kill".to_string());
            world.end_process(pid);
            Ok(())
        };
        let publish = |process: &dyn Process| world.published.borrow_mut().push(process.id());
        let down = || world.downed.set(world.downed.get() + 1);
        let withdraw = || world.withdrawn.set(world.withdrawn.get() + 1);
        let gave_up = |why: &BrokerError| world.gave_up.borrow_mut().push(why.clone());
        let say = |line: &str| world.said.borrow_mut().push(line.to_string());
        let $means = BrokerMeans {
            spawn: &spawn,
            wait: &wait,
            now: &now,
            asked_to_stop: &asked,
            terminate: &terminate,
            kill: &kill,
            publish: &publish,
            down: &down,
            withdraw: &withdraw,
            gave_up: &gave_up,
            say: &say,
        };
    };
}

/// A broker that answers JetStream as soon as it is up is published once when the first start
/// returns, with nothing else spawned.
#[test]
fn a_broker_that_is_ready_is_published_once_the_first_start_returns() {
    let world = World::lives(vec![steady()]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    assert!(broker.running());
    assert_eq!(*world.published.borrow(), [200]);
    assert_eq!(world.spawns(), 1);
}

/// Readiness is JetStream answering, not the process existing: a slow broker is waited for, and not
/// published before it answers.
#[test]
fn a_slow_broker_is_waited_for_and_not_published_before_it_answers() {
    let world = World::lives(vec![Life {
        ready_after: Some(secs(3)),
        ..steady()
    }]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    assert!(broker.running());
    assert!(world.clock.get() >= secs(3), "waited for the answer");
    assert!(world.clock.get() < secs(4), "not past it");
    assert_eq!(*world.published.borrow(), [200]);
}

/// A broker never ready within the bound is killed, is no running broker, and is a crash: the first
/// start returns (the server starts anyway) with the next try waiting out its backoff.
#[test]
fn a_broker_never_ready_within_the_bound_is_killed_and_the_first_start_returns() {
    let world = World::lives(vec![mute(), steady()]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    assert!(!broker.running());
    assert!(!broker.gave_up());
    assert_eq!(*world.killed.borrow(), [200]);
    assert!(world.published.borrow().is_empty());
    assert!(world.clock.get() >= READY_BOUND);
    assert!(world.downed.get() >= 1, "its pid is cleared");
    // The retry comes after the backoff, and then it is ready.
    let crashed_at = world.clock.get();
    world.drive(&mut broker, &means, crashed_at + backoff(1) + secs(2));
    assert!(broker.running());
    assert_eq!(*world.published.borrow(), [201]);
}

/// A failure no retry mends (the sibling missing, the wrong version) is a give-up at once: no
/// second try, the reason recorded.
#[test]
fn a_permanent_failure_to_start_gives_up_at_once() {
    let world = World::new(vec![Err(Unstarted::Permanent(missing())), Ok(steady())]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    assert!(broker.gave_up());
    assert_eq!(*world.gave_up.borrow(), [missing()]);
    world.drive(&mut broker, &means, secs(120));
    assert_eq!(world.spawns(), 0, "nothing is tried again");
}

/// A failure that may pass is a crash: retried after the backoff, not before, then running.
#[test]
fn a_retryable_failure_to_start_is_a_crash_retried_after_the_backoff() {
    let world = World::new(vec![
        Err(Unstarted::Retry("port busy".to_string())),
        Ok(steady()),
    ]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    assert!(!broker.running() && !broker.gave_up());
    world.drive(&mut broker, &means, backoff(1) - LOOK_EVERY);
    assert_eq!(world.spawns(), 0, "not before the backoff");
    world.drive(&mut broker, &means, backoff(1) + secs(1));
    assert!(broker.running());
}

/// A crashed broker is restarted after the backoff, not before, and the new one is published under
/// its own pid; a crash keeps the record so the restart keeps its address, and the crash is said.
#[test]
fn a_crashed_broker_is_restarted_after_the_backoff_and_published_again() {
    let world = World::lives(vec![short_lived(secs(30)), steady()]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    world.drive(&mut broker, &means, secs(30) + backoff(1) - LOOK_EVERY);
    assert_eq!(world.spawns(), 1, "not before the backoff");
    assert!(!broker.running());
    world.drive(&mut broker, &means, secs(30) + backoff(1) + secs(2));
    assert_eq!(world.spawns(), 2);
    assert!(world.spawned_at(1) >= secs(30) + backoff(1));
    assert_eq!(*world.published.borrow(), [200, 201]);
    assert!(broker.running());
    assert!(world.downed.get() >= 1, "the dead one's pid went");
    assert_eq!(
        world.withdrawn.get(),
        0,
        "a crash keeps the record: the restart keeps its address"
    );
    assert!(
        world.said.borrow().iter().any(|l| l.contains("crash")),
        "the crash is said: {:?}",
        world.said.borrow()
    );
}

/// A broker that answers, then stops: not killed at the first miss, killed once it has been suspect
/// for the grace, then restarted as a crash.
#[test]
fn a_wedged_broker_is_killed_after_the_grace_and_restarted() {
    let world = World::lives(vec![wedging(secs(20)), steady()]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    world.drive(&mut broker, &means, secs(20) + GRACE - HEALTH_EVERY * 2);
    assert!(world.killed.borrow().is_empty(), "not before the grace");
    world.drive(&mut broker, &means, secs(20) + GRACE + HEALTH_EVERY * 2);
    assert_eq!(*world.killed.borrow(), [200]);
    world.drive(
        &mut broker,
        &means,
        secs(20) + GRACE + backoff(1) + secs(10),
    );
    assert_eq!(world.spawns(), 2);
    assert!(broker.running());
}

/// The crash count runs to the cap, then the watch gives up: it says so, records why once, and
/// spawns no more.
#[test]
fn a_crash_loop_is_given_up_at_the_cap_and_nothing_is_spawned_after() {
    let world = World::lives((0..CRASH_CAP + 3).map(|_| short_lived(secs(5))).collect());
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    world.drive(&mut broker, &means, secs(600));
    assert!(broker.gave_up());
    assert_eq!(world.spawns(), CRASH_CAP);
    let gave_up = world.gave_up.borrow();
    assert_eq!(gave_up.len(), 1, "recorded once");
    let BrokerError::GaveUp { why } = &gave_up[0] else {
        panic!("a crash loop is a give-up: {:?}", gave_up[0]);
    };
    assert!(why.contains(&format!("{CRASH_CAP} crashes")), "{why}");
    world.drive(&mut broker, &means, secs(1200));
    assert_eq!(world.spawns(), CRASH_CAP, "no broker after the give-up");
}

/// A broker that served healthily for the reset span clears the crash count, as the server's does:
/// crashes with such service between are no loop.
#[test]
fn crashes_after_healthy_service_are_no_loop() {
    let healthy = HEALTHY_RESET + secs(5);
    let world = World::lives(
        (0..CRASH_CAP * 2)
            .map(|_| short_lived(healthy))
            .chain([steady()])
            .collect(),
    );
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    let horizon = (healthy + backoff(1) + secs(2)) * u32::try_from(CRASH_CAP * 2 + 1).expect("few");
    while !broker.gave_up() && world.spawns() < CRASH_CAP * 2 + 1 && world.clock.get() < horizon {
        broker.step(&means);
        world.advance(secs(1));
    }
    assert!(!broker.gave_up());
    assert_eq!(world.spawns(), CRASH_CAP * 2 + 1);
}

/// A stop asks the broker to end; one that exits is not killed, and its records are removed.
#[test]
fn a_stop_asks_the_broker_to_end_and_removes_its_records() {
    let world = World::lives(vec![steady()]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    let withdrawn = world.withdrawn.get();
    broker.end(&means);
    assert_eq!(*world.terminated.borrow(), [200]);
    assert!(world.killed.borrow().is_empty());
    assert_eq!(world.withdrawn.get(), withdrawn + 1);
    assert!(!broker.running());
}

/// A broker that does not stop when asked is killed once the grace is out.
#[test]
fn a_broker_that_ignores_the_stop_is_killed_after_the_grace() {
    let world = World::lives(vec![steady()]);
    world.deaf.set(true);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    let at = world.clock.get();
    broker.end(&means);
    assert_eq!(*world.killed.borrow(), [200]);
    assert!(world.clock.get() - at >= GRACE);
}

/// A stop while the broker waits out its backoff has nothing to end, and still leaves no record.
#[test]
fn a_stop_while_the_broker_waits_to_restart_ends_nothing_and_leaves_no_record() {
    let world = World::lives(vec![short_lived(secs(1)), steady()]);
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    world.drive(&mut broker, &means, secs(2));
    let withdrawn = world.withdrawn.get();
    broker.end(&means);
    assert!(world.terminated.borrow().is_empty());
    assert!(world.withdrawn.get() > withdrawn);
    assert_eq!(world.spawns(), 1);
}

/// A stop during the first start's wait for readiness is heard: the start returns without waiting
/// out the bound, and the broker is ended.
#[test]
fn a_stop_during_the_first_start_is_heard() {
    let world = World::lives(vec![mute()]);
    world.stop_at.set(Some(secs(2)));
    means!(world => means);
    let mut broker = Broker::new();
    broker.settle(&means);
    assert!(world.clock.get() < READY_BOUND);
    broker.end(&means);
    assert_eq!(*world.terminated.borrow(), [200]);
}

// ---- the broker with the server ----

/// A server that serves until it is asked to stop (or crashes at a time),
/// and a clock it shares with the broker's world.
struct ServerWorld<'a> {
    world: &'a World,
    crash_at: Cell<Option<Duration>>,
    stopped_at: Cell<Option<Duration>>,
    spawns: Cell<usize>,
}

struct ServerFake<'a> {
    owner: &'a ServerWorld<'a>,
    born: Duration,
    ended: bool,
}

impl Server for ServerFake<'_> {
    fn id(&self) -> u32 {
        100 + u32::try_from(self.owner.spawns.get()).expect("few")
    }

    fn exited(&mut self) -> Option<Exited> {
        let world = self.owner.world;
        if self.ended || self.owner.stopped_at.get().is_some() {
            return Some(Exited::Clean);
        }
        match self.owner.crash_at.get() {
            Some(at) if world.clock.get() >= at && at >= self.born => {
                self.owner.crash_at.set(None);
                self.ended = true;
                Some(Exited::Crashed("exit 32".into()))
            }
            _ => None,
        }
    }
}

impl ServerWorld<'_> {
    fn run(&self, broker: &BrokerMeans<'_>) -> Ended {
        let world = self.world;
        let spawn = || -> Result<Box<dyn Server + '_>, String> {
            self.spawns.set(self.spawns.get() + 1);
            world.order.borrow_mut().push("server spawn".to_string());
            Ok(Box::new(ServerFake {
                owner: self,
                born: world.clock.get(),
                ended: false,
            }))
        };
        let look = |_| Seen {
            health: Health::Ready,
            phase: Some(Phase::Serving),
        };
        let now = || world.clock.get();
        let asked = || {
            world
                .stop_at
                .get()
                .is_some_and(|at| world.clock.get() >= at)
        };
        let terminate = |_| {
            world
                .order
                .borrow_mut()
                .push("server terminate".to_string());
            self.stopped_at.set(Some(world.clock.get()));
            Ok(())
        };
        let kill = |_| Ok(());
        let capture = |_| Vec::new();
        let replaced = || false;
        let record = |_: Option<u32>| {};
        let say = |line: &str| world.said.borrow_mut().push(format!("supervisor: {line}"));
        let configured = || Ok(());
        let guard = Guard::begin(broker);
        let wait = |span| guard.wait(span);
        let ended = supervise::run(&Means {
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
            served: &|_| false,
            say: &say,
        });
        guard.end();
        ended
    }
}

fn with_server(world: &World, crash_at: Option<Duration>) -> ServerWorld<'_> {
    ServerWorld {
        world,
        crash_at: Cell::new(crash_at),
        stopped_at: Cell::new(None),
        spawns: Cell::new(0),
    }
}

/// The broker is ready before the server is spawned: the order is the broker's spawn, its
/// publication, then the server's spawn.
#[test]
fn the_broker_is_up_and_published_before_the_server_is_spawned() {
    let world = World::lives(vec![steady()]);
    world.stop_at.set(Some(secs(5)));
    let server = with_server(&world, None);
    means!(world => means);
    server.run(&means);
    let order = world.order.borrow();
    let broker_at = order
        .iter()
        .position(|s| s == "broker spawn")
        .expect("spawned");
    let server_at = order
        .iter()
        .position(|s| s == "server spawn")
        .expect("spawned");
    assert!(broker_at < server_at, "{order:?}");
    assert_eq!(*world.published.borrow(), [200]);
}

/// A broker that never comes up does not keep the server down: the server is started anyway.
#[test]
fn a_broker_that_never_comes_up_does_not_keep_the_server_down() {
    let world = World::new(vec![Err(Unstarted::Permanent(missing()))]);
    world.stop_at.set(Some(secs(5)));
    let server = with_server(&world, None);
    means!(world => means);
    assert_eq!(server.run(&means), Ended::Stopped);
    assert_eq!(server.spawns.get(), 1);
    assert!(world.gave_up.borrow().len() == 1);
}

/// A server crash and restart never touches the broker: one spawn, no kill, no new publication.
#[test]
fn a_server_crash_leaves_the_broker_alone() {
    let world = World::lives(vec![steady(), steady()]);
    world.stop_at.set(Some(secs(30)));
    let server = with_server(&world, Some(secs(10)));
    means!(world => means);
    assert_eq!(server.run(&means), Ended::Stopped);
    assert_eq!(server.spawns.get(), 2, "the server was restarted");
    assert_eq!(world.spawns(), 1, "the broker was not");
    assert!(world.killed.borrow().is_empty());
    assert_eq!(*world.published.borrow(), [200]);
}

/// A broker crash never restarts the server.
#[test]
fn a_broker_crash_leaves_the_server_alone() {
    let world = World::lives(vec![short_lived(secs(10)), steady()]);
    world.stop_at.set(Some(secs(40)));
    let server = with_server(&world, None);
    means!(world => means);
    assert_eq!(server.run(&means), Ended::Stopped);
    assert_eq!(server.spawns.get(), 1, "the server was not restarted");
    assert_eq!(world.spawns(), 2, "the broker was");
}

/// A broker give-up leaves the server supervised: it serves on, and ends only as it is asked.
#[test]
fn a_broker_give_up_leaves_the_server_supervised() {
    let world = World::lives((0..CRASH_CAP + 1).map(|_| short_lived(secs(2))).collect());
    world.stop_at.set(Some(secs(900)));
    let server = with_server(&world, None);
    means!(world => means);
    assert_eq!(server.run(&means), Ended::Stopped);
    assert_eq!(world.gave_up.borrow().len(), 1);
    assert_eq!(server.spawns.get(), 1);
    assert!(
        world.clock.get() >= secs(900),
        "supervision ran until the stop was asked"
    );
}

/// The stop order: the server is asked to end first, the broker after, and the broker's records go
/// last.
#[test]
fn a_stop_ends_the_server_before_the_broker() {
    let world = World::lives(vec![steady()]);
    world.stop_at.set(Some(secs(5)));
    let server = with_server(&world, None);
    means!(world => means);
    assert_eq!(server.run(&means), Ended::Stopped);
    let order = world.order.borrow();
    let server_at = order
        .iter()
        .position(|s| s == "server terminate")
        .expect("ended");
    let broker_at = order
        .iter()
        .position(|s| s == "broker terminate")
        .expect("ended");
    assert!(server_at < broker_at, "{order:?}");
    assert!(world.withdrawn.get() >= 1);
}
