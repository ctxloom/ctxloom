use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;

use super::*;

const DAY: Duration = Duration::from_secs(24 * 3600);

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The test clock: starts at a fixed moment and moves with tokio's paused time, so nothing waits for real.
struct TestClock {
    start: tokio::time::Instant,
}
impl TestClock {
    fn new() -> Arc<TestClock> {
        Arc::new(TestClock {
            start: tokio::time::Instant::now(),
        })
    }
}
impl Clock for TestClock {
    fn now(&self) -> At {
        At::from_unix(secs(1_000_000) + self.start.elapsed())
    }
    fn sleep_until(&self, at: At) -> BoxFuture<'_, ()> {
        let wait = at.since_epoch().saturating_sub(self.now().since_epoch());
        Box::pin(tokio::time::sleep(wait))
    }
}

type Log = Arc<Mutex<Vec<String>>>;

/// A program a test starts, kills and refuses to start.
struct Fake {
    name: &'static str,
    clock: Arc<TestClock>,
    log: Log,
    can_start: AtomicBool,
    alive: Mutex<Option<oneshot::Sender<()>>>,
    starts: Mutex<Vec<At>>,
    adoptable: Mutex<VecDeque<oneshot::Receiver<()>>>,
}

impl Fake {
    fn new(name: &'static str, clock: &Arc<TestClock>, log: &Log) -> Arc<Fake> {
        Arc::new(Fake {
            name,
            clock: Arc::clone(clock),
            log: Arc::clone(log),
            can_start: AtomicBool::new(true),
            alive: Mutex::new(None),
            starts: Mutex::new(vec![]),
            adoptable: Mutex::new(VecDeque::new()),
        })
    }
    /// The program dies unasked.
    fn kill(&self) {
        let alive = self.alive.lock().unwrap().take();
        alive.expect("it runs").send(()).unwrap();
    }
    fn runs(&self) -> bool {
        self.alive.lock().unwrap().is_some()
    }
    fn starts(&self) -> Vec<At> {
        self.starts.lock().unwrap().clone()
    }
    /// The gaps between the tries, in seconds.
    fn gaps(&self) -> Vec<u64> {
        let starts = self.starts();
        starts
            .windows(2)
            .map(|p| (p[1].since_epoch() - p[0].since_epoch()).as_secs())
            .collect()
    }
}

struct FakeRunning {
    name: &'static str,
    log: Log,
    dead: Option<oneshot::Receiver<()>>,
}
impl Running for FakeRunning {
    fn ended(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Some(dead) = self.dead.as_mut() {
                let _ = dead.await;
            }
            self.dead = None;
        })
    }
    fn end(&mut self, _grace: Duration) -> BoxFuture<'_, ()> {
        self.log.lock().unwrap().push(format!("end {}", self.name));
        Box::pin(async {})
    }
}

impl Program for Arc<Fake> {
    fn name(&self) -> &str {
        self.name
    }
    fn adopt(&self) -> Option<Box<dyn Running>> {
        let dead = self.adoptable.lock().unwrap().pop_front()?;
        Some(Box::new(FakeRunning {
            name: self.name,
            log: Arc::clone(&self.log),
            dead: Some(dead),
        }))
    }
    fn start(&self) -> Result<Box<dyn Running>, String> {
        self.starts.lock().unwrap().push(self.clock.now());
        if !self.can_start.load(Ordering::SeqCst) {
            return Err(format!("{} is not there", self.name));
        }
        let (alive, dead) = oneshot::channel();
        *self.alive.lock().unwrap() = Some(alive);
        Ok(Box::new(FakeRunning {
            name: self.name,
            log: Arc::clone(&self.log),
            dead: Some(dead),
        }))
    }
}

/// The reports of a run, as lines.
#[derive(Default)]
struct Said(Mutex<Vec<Event>>);
impl Report for Said {
    fn said(&self, event: Event) {
        self.0.lock().unwrap().push(event);
    }
}

struct World {
    clock: Arc<TestClock>,
    log: Log,
    bus: Arc<Fake>,
    daemon: Arc<Fake>,
    stop: Stopper,
    said: Said,
}

fn world() -> World {
    let clock = TestClock::new();
    let log: Log = Arc::default();
    World {
        bus: Fake::new("bus", &clock, &log),
        daemon: Fake::new("daemon", &clock, &log),
        clock,
        log,
        stop: Stopper::new(),
        said: Said::default(),
    }
}

impl World {
    fn supervisor(&self) -> Supervisor {
        Supervisor::new(self.clock.clone(), Settings::default())
    }
    /// Runs the supervisor while `scenario` goes on; the scenario ends with the stop.
    async fn run<F: std::future::Future<Output = ()>>(&self, scenario: F) {
        let programs: Vec<Box<dyn Program>> =
            vec![Box::new(self.bus.clone()), Box::new(self.daemon.clone())];
        let sup = self.supervisor();
        let run = sup.run(programs, &self.stop, &self.said);
        let scenario = async {
            scenario.await;
            self.stop.ask();
        };
        tokio::join!(run, scenario);
    }
}

/// Lets every task that can run, run, with no time passing.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

/// Both programs are started once, and a stop ends the daemon before the bus.
#[tokio::test(start_paused = true)]
async fn both_programs_run_and_a_stop_ends_the_daemon_first() {
    let w = world();
    w.run(async {
        settle().await;
        assert!(w.bus.runs() && w.daemon.runs());
    })
    .await;
    assert_eq!(w.bus.starts().len(), 1);
    assert_eq!(w.daemon.starts().len(), 1);
    assert_eq!(*w.log.lock().unwrap(), ["end daemon", "end bus"]);
}

/// A daemon that died is started again, after the first wait and not before.
#[tokio::test(start_paused = true)]
async fn a_killed_daemon_is_started_again_after_the_first_wait() {
    let w = world();
    w.run(async {
        settle().await;
        tokio::time::sleep(secs(100)).await;
        w.daemon.kill();
        settle().await;
        tokio::time::sleep(secs(4)).await;
        assert_eq!(w.daemon.starts().len(), 1, "four seconds is not the wait");
        tokio::time::sleep(secs(2)).await;
        settle().await;
        assert!(w.daemon.runs());
    })
    .await;
    assert_eq!(w.daemon.gaps(), [105]);
    assert_eq!(w.bus.starts().len(), 1, "the bus was not touched");
}

/// A daemon killed again at once is waited for longer each time, up to the longest.
#[tokio::test(start_paused = true)]
async fn a_daemon_killed_again_at_once_waits_longer_each_time() {
    let w = world();
    w.run(async {
        for wait in [5, 10, 20, 40, 80, 160, 300, 300] {
            settle().await;
            w.daemon.kill();
            settle().await;
            tokio::time::sleep(secs(wait)).await;
        }
        settle().await;
    })
    .await;
    assert_eq!(&w.daemon.gaps()[..8], &[5, 10, 20, 40, 80, 160, 300, 300]);
}

/// A bus that cannot start for two days is tried again after waits none shorter than the one before, and never given up.
#[tokio::test(start_paused = true)]
async fn a_bus_that_cannot_start_is_tried_for_days_after_growing_waits() {
    let w = world();
    w.bus.can_start.store(false, Ordering::SeqCst);
    w.run(async {
        tokio::time::sleep(2 * DAY).await;
        settle().await;
        assert!(w.daemon.runs(), "the daemon does not wait for the bus");
        w.bus.can_start.store(true, Ordering::SeqCst);
        tokio::time::sleep(secs(300)).await;
        settle().await;
        assert!(w.bus.runs(), "the bus came back by itself");
    })
    .await;
    let gaps = w.bus.gaps();
    assert!(gaps.windows(2).all(|p| p[0] <= p[1]), "{gaps:?}");
    assert_eq!(gaps[..7], [5, 10, 20, 40, 80, 160, 300]);
    assert!(gaps[6..].iter().all(|g| *g == 300));
    assert!(gaps.len() > 2 * 24 * 3600 / 300, "tried for two days");
    let said = w.said.0.lock().unwrap();
    assert!(said.iter().any(|e| matches!(e,
        Event::CannotStart { program, why, .. } if program == "bus" && why == "bus is not there")));
}

/// A run that lasted well starts the waits anew; one that did not goes on from where it was.
#[tokio::test(start_paused = true)]
async fn a_daemon_that_ran_well_is_waited_for_from_the_first_wait_again() {
    let w = world();
    w.run(async {
        for wait in [5, 10, 20] {
            settle().await;
            w.daemon.kill();
            settle().await;
            tokio::time::sleep(secs(wait)).await;
        }
        settle().await;
        assert!(w.daemon.runs());
        // Ran 599 seconds: not well. The next wait is 40.
        tokio::time::sleep(secs(599)).await;
        w.daemon.kill();
        settle().await;
        tokio::time::sleep(secs(39)).await;
        settle().await;
        assert!(!w.daemon.runs());
        tokio::time::sleep(secs(2)).await;
        settle().await;
        assert!(w.daemon.runs());
        // Ran 600 seconds: well. The next wait is the first.
        tokio::time::sleep(secs(600)).await;
        w.daemon.kill();
        settle().await;
        tokio::time::sleep(secs(4)).await;
        settle().await;
        assert!(!w.daemon.runs());
        tokio::time::sleep(secs(2)).await;
        settle().await;
        assert!(w.daemon.runs());
    })
    .await;
}

/// A stop while the daemon waits to be started again starts nothing.
#[tokio::test(start_paused = true)]
async fn a_stop_during_a_wait_brings_nothing_back() {
    let w = world();
    w.run(async {
        settle().await;
        w.daemon.kill();
        settle().await;
        w.stop.ask();
        tokio::time::sleep(secs(1000)).await;
    })
    .await;
    assert_eq!(w.daemon.starts().len(), 1);
}

/// A stop that comes with a crash is not a crash: the stop is asked, the program dies, and nothing comes back, though
/// the stop's own signal has not arrived.
#[tokio::test(start_paused = true)]
async fn a_stop_that_crosses_a_crash_brings_nothing_back() {
    struct Late {
        asked: AtomicBool,
    }
    impl StopAsked for Late {
        fn asked(&self) -> bool {
            self.asked.load(Ordering::SeqCst)
        }
        fn arrives(&self) -> BoxFuture<'_, ()> {
            Box::pin(std::future::pending())
        }
    }
    let w = world();
    let late = Late {
        asked: AtomicBool::new(false),
    };
    let programs: Vec<Box<dyn Program>> = vec![Box::new(w.daemon.clone())];
    let sup = w.supervisor();
    let scenario = async {
        settle().await;
        late.asked.store(true, Ordering::SeqCst);
        w.daemon.kill();
        tokio::time::sleep(secs(1000)).await;
    };
    // The supervisor ends of itself once it has seen the stop; the scenario only waits.
    let ((), ()) = tokio::join!(sup.run(programs, &late, &w.said), scenario);
    assert_eq!(w.daemon.starts().len(), 1);
}

/// A stop asked before anything started starts nothing.
#[tokio::test(start_paused = true)]
async fn a_stop_asked_first_starts_nothing() {
    let w = world();
    w.stop.ask();
    w.run(async {}).await;
    assert!(w.bus.starts().is_empty() && w.daemon.starts().is_empty());
}

/// A program a dead supervisor left is taken over, not started a second time; when it ends it is started again.
#[tokio::test(start_paused = true)]
async fn a_program_left_by_a_dead_supervisor_is_taken_over_and_kept() {
    let w = world();
    let (die, dead) = oneshot::channel();
    w.bus.adoptable.lock().unwrap().push_back(dead);
    w.run(async {
        settle().await;
        assert!(
            w.bus.starts().is_empty(),
            "not started over the one that lives"
        );
        die.send(()).unwrap();
        settle().await;
        tokio::time::sleep(secs(6)).await;
        settle().await;
        assert!(w.bus.runs());
    })
    .await;
    assert_eq!(w.bus.starts().len(), 1);
    let said = w.said.0.lock().unwrap();
    assert!(said
        .iter()
        .any(|e| matches!(e, Event::Adopted { program } if program == "bus")));
}
