//! The broker watch: the supervisor's second child, a pinned nats-server run
//! as the daemon server's sibling (design `.plan/nats-supervisor.design.md`,
//! owner rulings D2 and D3). It is started first and ready before the server
//! is, watched while the server runs, and stopped last.
//!
//! The watch is a state machine stepped on the supervisor's own clock: every
//! wait the server's watch makes is a step of this one too ([`run_with`]), so
//! a test forces each race on a clock of its own. Its crash policy is the
//! server's ([`backoff`], [`crashes_after`], [`CRASH_CAP`]); a broker that
//! cannot be kept up is given up on and the server keeps serving without it.

use std::cell::RefCell;
use std::time::Duration;

use super::broker_error::BrokerError;
use super::supervise::{
    backoff, crashes_after, CRASH_CAP, GRACE, HEALTHY_RESET, HEALTH_EVERY, LOOK_EVERY,
};

/// How long a broker is given to answer JetStream after it is spawned.
pub(crate) const READY_BOUND: Duration = Duration::from_secs(20);

/// Why a broker was not started: whether another try can help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unstarted {
    /// A failure that may pass: counted as a crash and tried again.
    Retry(String),
    /// A failure no retry mends (no sibling file, the wrong version): the
    /// watch gives up at once.
    Permanent(BrokerError),
}

/// How a client reaches the broker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub url: String,
    pub token: String,
}

/// The running broker.
pub(crate) trait Process {
    /// Where it can be reached and the token it takes, once it is known.
    fn endpoint(&self) -> Option<Endpoint>;
    /// Its process id.
    fn id(&self) -> u32;
    /// Whether it has exited.
    fn exited(&mut self) -> bool;
    /// Whether it answers JetStream.
    fn ready(&mut self) -> bool;
}

/// How the supervisor starts, looks at, waits on and ends its broker.
pub(crate) struct BrokerMeans<'a> {
    /// Start the broker.
    pub spawn: &'a dyn Fn() -> Result<Box<dyn Process + 'a>, Unstarted>,
    /// Let `Duration` pass.
    pub wait: &'a dyn Fn(Duration),
    /// The time, on a clock that only goes forward.
    pub now: &'a dyn Fn() -> Duration,
    /// Whether the supervisor was asked to end supervision.
    pub asked_to_stop: &'a dyn Fn() -> bool,
    /// Ask the process with this id to stop (SIGTERM).
    pub terminate: &'a dyn Fn(u32) -> Result<(), String>,
    /// Kill the process with this id.
    pub kill: &'a dyn Fn(u32) -> Result<(), String>,
    /// The broker is ready: record where it is.
    pub publish: &'a dyn Fn(&dyn Process),
    /// The broker process is gone but will be started again: its pid is
    /// cleared, and its record stands (a restart keeps its address).
    pub down: &'a dyn Fn(),
    /// There is no broker and none will be: its records are removed.
    pub withdraw: &'a dyn Fn(),
    /// The watch gave up, for this reason: recorded.
    pub gave_up: &'a dyn Fn(&BrokerError),
    /// Say a line in the log.
    pub say: &'a dyn Fn(&str),
}

/// The broker watch, between its steps.
pub(crate) struct Broker<'a> {
    /// Crashes in a row, with no [`HEALTHY_RESET`] of ready service between.
    crashes: usize,
    state: State<'a>,
}

enum State<'a> {
    /// Nothing spawned yet.
    Idle,
    /// Spawned, not yet answering JetStream.
    Starting {
        process: Box<dyn Process + 'a>,
        since: Duration,
    },
    /// Answering; `suspect_since` is when it began not to.
    Running {
        process: Box<dyn Process + 'a>,
        ready_since: Duration,
        looked: Duration,
        suspect_since: Option<Duration>,
    },
    /// Crashed: started again at `until`.
    Waiting { until: Duration },
    /// No broker, and none is tried again by this supervisor.
    GaveUp,
}

impl<'a> Broker<'a> {
    pub(crate) fn new() -> Broker<'a> {
        Broker {
            crashes: 0,
            state: State::Idle,
        }
    }

    /// Whether the watch gave up on the broker.
    #[cfg(test)]
    pub(crate) fn gave_up(&self) -> bool {
        matches!(self.state, State::GaveUp)
    }

    /// Whether the broker has been seen ready and is running.
    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    /// One look at the broker, and what it calls for.
    pub(crate) fn step(&mut self, means: &BrokerMeans<'a>) {
        let now = (means.now)();
        match &mut self.state {
            State::Idle => self.start(means, now),
            State::GaveUp => {}
            State::Waiting { until } => {
                if now >= *until {
                    self.start(means, now);
                }
            }
            State::Starting { process, since } => {
                let since = *since;
                if process.exited() {
                    self.crashed(means, now, "it exited before it answered", Duration::ZERO);
                } else if process.ready() {
                    (means.publish)(process.as_ref());
                    (means.say)(&format!("broker: ready (pid {})", process.id()));
                    self.state = State::Running {
                        process: self.take_process(),
                        ready_since: now,
                        looked: now,
                        suspect_since: None,
                    };
                } else if now.saturating_sub(since) >= READY_BOUND {
                    self.killed(
                        means,
                        now,
                        "it did not answer JetStream in time",
                        Duration::ZERO,
                    );
                }
            }
            State::Running {
                process,
                ready_since,
                looked,
                suspect_since,
            } => {
                let ready_for = now.saturating_sub(*ready_since);
                if process.exited() {
                    self.crashed(means, now, "it exited", ready_for);
                    return;
                }
                if now.saturating_sub(*looked) < HEALTH_EVERY {
                    return;
                }
                *looked = now;
                if process.ready() {
                    *suspect_since = None;
                    return;
                }
                let since = *suspect_since.get_or_insert(now);
                if now.saturating_sub(since) >= GRACE {
                    self.killed(means, now, "it stopped answering JetStream", ready_for);
                }
            }
        }
    }

    /// Step until the first start has come to a result: ready, waiting to
    /// try again, or given up on, or a stop is asked.
    pub(crate) fn settle(&mut self, means: &BrokerMeans<'a>) {
        loop {
            self.step(means);
            if !matches!(self.state, State::Idle | State::Starting { .. })
                || (means.asked_to_stop)()
            {
                return;
            }
            (means.wait)(LOOK_EVERY);
        }
    }

    /// End the broker: asked, then killed when it outlives the grace. Its
    /// records go in every case.
    pub(crate) fn end(&mut self, means: &BrokerMeans<'a>) {
        if let State::Starting { process, .. } | State::Running { process, .. } =
            std::mem::replace(&mut self.state, State::Idle)
        {
            let pid = process.id();
            let mut process = process;
            if (means.terminate)(pid).is_err() || !gone(means, process.as_mut()) {
                (means.say)("broker: it did not stop when asked: killing it");
                let _ = (means.kill)(pid);
                let _ = gone(means, process.as_mut());
            }
        }
        self.state = State::Idle;
        (means.withdraw)();
    }

    fn start(&mut self, means: &BrokerMeans<'a>, now: Duration) {
        match (means.spawn)() {
            Ok(process) => {
                (means.say)(&format!("broker: started (pid {})", process.id()));
                self.state = State::Starting {
                    process,
                    since: now,
                };
            }
            Err(Unstarted::Permanent(why)) => self.give_up(means, &why),
            Err(Unstarted::Retry(why)) => {
                self.crashed(
                    means,
                    now,
                    &format!("it could not be started: {why}"),
                    Duration::ZERO,
                );
            }
        }
    }

    fn take_process(&mut self) -> Box<dyn Process + 'a> {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Starting { process, .. } | State::Running { process, .. } => process,
            _ => unreachable!("a process is taken only from a state that holds one"),
        }
    }

    /// The broker is not answering and is killed, then counted as a crash.
    fn killed(&mut self, means: &BrokerMeans<'a>, now: Duration, why: &str, ready_for: Duration) {
        let mut process = self.take_process();
        (means.say)(&format!("broker: {why}: killing it (pid {})", process.id()));
        let _ = (means.kill)(process.id());
        let _ = gone(means, process.as_mut());
        let now = now.max((means.now)());
        self.crashed(means, now, why, ready_for);
    }

    /// The broker is gone: its records are removed, and it is tried again
    /// after the backoff or, past the cap, given up on.
    fn crashed(&mut self, means: &BrokerMeans<'a>, now: Duration, why: &str, ready_for: Duration) {
        self.state = State::Idle;
        (means.down)();
        self.crashes = crashes_after(self.crashes, ready_for);
        (means.say)(&format!("broker: crashed: {why}"));
        if self.crashes >= CRASH_CAP {
            let why = format!(
                "{} crashes with no {} minutes of healthy service between, the last: {why}",
                self.crashes,
                HEALTHY_RESET.as_secs() / 60
            );
            self.give_up(means, &BrokerError::GaveUp { why });
        } else {
            self.state = State::Waiting {
                until: now + backoff(self.crashes),
            };
        }
    }

    fn give_up(&mut self, means: &BrokerMeans<'a>, why: &BrokerError) {
        self.state = State::GaveUp;
        (means.withdraw)();
        (means.gave_up)(why);
        (means.say)(&format!(
            "broker: given up, the server keeps serving without it: {why}"
        ));
    }
}

/// Wait up to [`GRACE`] for the broker to exit.
fn gone(means: &BrokerMeans<'_>, process: &mut dyn Process) -> bool {
    let mut waited = Duration::ZERO;
    while waited < GRACE {
        if process.exited() {
            return true;
        }
        (means.wait)(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
    process.exited()
}

/// The broker kept up beside a server's supervision: up and ready (or
/// failed: the server starts anyway) before it begins ([`Guard::begin`]),
/// stepped at every wait the server's watch makes ([`Guard::wait`], the wait
/// to hand the server's supervision, so the broker is watched on the clock
/// the server is), and ended once the server is ([`Guard::end`]).
pub(crate) struct Guard<'m, 'a> {
    means: &'m BrokerMeans<'a>,
    watch: RefCell<Broker<'a>>,
}

impl<'m, 'a> Guard<'m, 'a> {
    pub(crate) fn begin(means: &'m BrokerMeans<'a>) -> Guard<'m, 'a> {
        let mut watch = Broker::new();
        watch.settle(means);
        Guard {
            means,
            watch: RefCell::new(watch),
        }
    }

    /// Let `span` pass, then look at the broker.
    pub(crate) fn wait(&self, span: Duration) {
        (self.means.wait)(span);
        self.watch.borrow_mut().step(self.means);
    }

    /// End the broker.
    pub(crate) fn end(&self) {
        self.watch.borrow_mut().end(self.means);
    }
}

#[cfg(test)]
#[path = "broker.test.rs"]
mod tests;
