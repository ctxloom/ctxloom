//! `daemon supervise`: the thin supervisor of one home's daemon server (owner
//! rulings 2026-12-03/04, container-children units U1 and U2).
//!
//! It runs `daemon serve` as its child and classifies how the child ended:
//! a clean exit ends supervision, the lock held by another ends it too (the
//! spawner reads that as a daemon to wait for), and anything else (exit 32, a
//! panic's 101, a signal) is a crash, restarted under a backoff, and, past
//! [`CRASH_CAP`] crashes within [`CRASH_WINDOW`], given up on with the reason.
//! It reads the child's health and lifecycle phase as it runs, and a server
//! that does not answer, or says NOT_SERVING while it should serve, is killed
//! by its pid after [`GRACE`] and restarted as a crash (stuck-boil: no
//! identity check of the process).
//!
//! The clock, the child, the health reader, the signals and the kill are
//! handed in ([`Means`]), so a test forces each race on a clock of its own
//! and never waits it out.

use std::collections::VecDeque;
use std::time::Duration;

use coded_diagnostic::Report;
use ctxloom_compose::daemon::{spawn_waits_on, Health};

use super::stalled;

/// How long a server that does not answer, or answers NOT_SERVING while it
/// should serve, is given before its process is killed, and how long a
/// server asked to stop (or killed) is given to exit: the stop's grace.
pub(crate) const GRACE: Duration = stalled::GRACE;

/// How often the child is looked at for having exited, and a stop asked of.
pub(crate) const LOOK_EVERY: Duration = stalled::LOOK_EVERY;

/// How often the child's health and phase are read.
pub(crate) const HEALTH_EVERY: Duration = Duration::from_secs(2);

/// How long a server may stay STARTING (its store replaying, its probes
/// pending) before it counts as wedged.
pub(crate) const START_BOUND: Duration = Duration::from_secs(120);

/// How many crashes within [`CRASH_WINDOW`] the supervisor gives up at.
pub(crate) const CRASH_CAP: usize = 5;

/// The span [`CRASH_CAP`] crashes are counted in.
pub(crate) const CRASH_WINDOW: Duration = Duration::from_secs(60);

/// The wait before the restart after the first crash of the window; each
/// further crash doubles it, up to [`BACKOFF_MAX`].
pub(crate) const BACKOFF_FIRST: Duration = Duration::from_secs(1);

/// The longest wait before a restart.
pub(crate) const BACKOFF_MAX: Duration = Duration::from_secs(30);

/// How the server ended, as the supervisor tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Exited {
    /// It stopped as asked: supervision ends.
    Clean,
    /// It lost the single-instance lock to another: supervision ends.
    Held,
    /// A failure, a panic or a signal: restarted. Why, for the log.
    Crashed(String),
}

/// What an exit status of the server is to the supervisor: `code` is the
/// exit code, none for a process a signal ended.
pub(crate) fn classify(code: Option<i32>, how: &str) -> Exited {
    match code {
        Some(0) => Exited::Clean,
        held if spawn_waits_on(held) => Exited::Held,
        _ => Exited::Crashed(how.to_string()),
    }
}

/// The lifecycle phase a server says it is in (its status RPC), as the
/// supervisor tells them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Starting,
    Serving,
    /// DRAINING or STOPPING: a stop in progress.
    Leaving,
}

/// What one look at the server found: its health, and its phase when it
/// answered its status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    pub health: Health,
    pub phase: Option<Phase>,
}

/// The running server.
pub(crate) trait Server {
    /// Its process id.
    fn id(&self) -> u32;
    /// How it ended, once it has.
    fn exited(&mut self) -> Option<Exited>;
}

/// Why the home config does not read: its diagnostic, captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Misread(pub Report);

/// How the supervisor starts, looks at, waits on and ends its server.
pub(crate) struct Means<'a> {
    /// Whether the home config reads: asked before every spawn.
    pub configured: &'a dyn Fn() -> Result<(), Misread>,
    /// Start the server.
    pub spawn: &'a dyn Fn() -> Result<Box<dyn Server + 'a>, String>,
    /// Read the health and phase of the server with this pid.
    pub look: &'a dyn Fn(u32) -> Seen,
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
    /// Whether the executable this supervisor runs was replaced.
    pub replaced: &'a dyn Fn() -> bool,
    /// The server's pid, recorded while it runs and cleared when it is gone.
    pub record: &'a dyn Fn(Option<u32>),
    /// Say a line in the log.
    pub say: &'a dyn Fn(&str),
}

/// How supervision ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The server stopped as asked.
    Clean,
    /// Another daemon holds the lock.
    Held,
    /// The supervisor was asked to stop.
    Stopped,
    /// The executable was replaced: a new one is started by the next client.
    Replaced,
    /// Too many crashes too fast: why.
    CrashLoop(String),
    /// The home config does not read: no server was started.
    Misconfigured(Misread),
    /// The first server ended (or was killed as wedged) before it was ever
    /// seen serving: a start that does not come up is not retried. Why.
    NeverServed(String),
}

/// Supervise until supervision ends.
pub(crate) fn run(means: &Means<'_>) -> Ended {
    let mut crashes: VecDeque<Duration> = VecDeque::new();
    let mut first = true;
    loop {
        if (means.asked_to_stop)() {
            return Ended::Stopped;
        }
        if (means.replaced)() {
            (means.say)("the ctxloom executable was replaced: supervision ends, the next client starts the new one");
            return Ended::Replaced;
        }
        if let Err(misread) = (means.configured)() {
            (means.say)("the home config does not read: no server is started");
            return Ended::Misconfigured(misread);
        }
        let why = match (means.spawn)() {
            Err(e) => format!("the server could not be started: {e}"),
            Ok(mut server) => {
                (means.record)(Some(server.id()));
                let watched = watch(means, server.as_mut());
                (means.record)(None);
                let (why, served) = match watched {
                    Watched::Exited {
                        how: Exited::Clean, ..
                    } => return Ended::Clean,
                    Watched::Exited {
                        how: Exited::Held, ..
                    } => return Ended::Held,
                    Watched::Stopped => return Ended::Stopped,
                    Watched::Exited {
                        how: Exited::Crashed(why),
                        served,
                    }
                    | Watched::Wedged { why, served } => (why, served),
                };
                if first && !served {
                    (means.say)(&format!(
                        "the first server never served: supervision ends ({why})"
                    ));
                    return Ended::NeverServed(why);
                }
                why
            }
        };
        first = false;
        (means.say)(&format!("the server crashed: {why}"));
        let now = (means.now)();
        crashes.push_back(now);
        while crashes
            .front()
            .is_some_and(|at| now.saturating_sub(*at) > CRASH_WINDOW)
        {
            crashes.pop_front();
        }
        if crashes.len() >= CRASH_CAP {
            return Ended::CrashLoop(format!(
                "{} crashes within {}s, the last: {why}",
                crashes.len(),
                CRASH_WINDOW.as_secs()
            ));
        }
        if !backed_off(means, crashes.len()) {
            return Ended::Stopped;
        }
    }
}

/// The wait before the restart after the `crashes`th crash of the window.
pub(crate) fn backoff(crashes: usize) -> Duration {
    let doublings = u32::try_from(crashes.saturating_sub(1)).unwrap_or(u32::MAX);
    BACKOFF_FIRST
        .saturating_mul(2u32.saturating_pow(doublings))
        .min(BACKOFF_MAX)
}

/// Wait out the backoff, looking for a stop; false when one was asked.
fn backed_off(means: &Means<'_>, crashes: usize) -> bool {
    let mut waited = Duration::ZERO;
    let span = backoff(crashes);
    while waited < span {
        if (means.asked_to_stop)() {
            return false;
        }
        let step = LOOK_EVERY.min(span - waited);
        (means.wait)(step);
        waited += step;
    }
    true
}

/// How a watch of one server ended.
enum Watched {
    /// It exited; `served` is whether it was seen serving first.
    Exited { how: Exited, served: bool },
    /// The supervisor was asked to stop, and the server is ended.
    Stopped,
    /// The server was killed for not serving: why, and whether it was seen
    /// serving before.
    Wedged { why: String, served: bool },
}

/// What the supervisor has seen of one server.
struct Watch {
    started: Duration,
    /// It answered a look at least once.
    answered: bool,
    /// It was seen serving.
    served: bool,
    /// It was seen draining or stopping.
    left: bool,
    /// When it began to look wedged, while it does.
    suspect_since: Option<Duration>,
}

impl Watch {
    /// Take in a look at `since` the start, and say whether it is wedged.
    fn judged(&mut self, seen: Seen, now: Duration) -> bool {
        if seen.health != Health::Down {
            self.answered = true;
        }
        match seen.phase {
            Some(Phase::Serving) => self.served = true,
            Some(Phase::Leaving) => self.left = true,
            _ => {}
        }
        if seen.health == Health::Ready {
            self.served = true;
        }
        let phase = seen.phase.unwrap_or(match self.served {
            true => Phase::Serving,
            false => Phase::Starting,
        });
        let past_start = now.saturating_sub(self.started) >= START_BOUND;
        let suspect = match (seen.health, phase) {
            // A stop in progress is never a wedge, nor is the silence of a
            // server last seen leaving: its listener goes before it does.
            (_, Phase::Leaving) => false,
            (Health::Ready, _) => false,
            (Health::Down, _) if self.left => false,
            (Health::Down, _) if self.answered => true,
            (Health::Down, _) => past_start,
            (_, Phase::Serving) => true,
            (_, Phase::Starting) => past_start,
        };
        match (suspect, self.suspect_since) {
            (false, _) => {
                self.suspect_since = None;
                false
            }
            (true, None) => {
                self.suspect_since = Some(now);
                false
            }
            (true, Some(since)) => now.saturating_sub(since) >= GRACE,
        }
    }
}

/// Watch the server until it exits, is found wedged and killed, or the
/// supervisor is asked to stop.
fn watch(means: &Means<'_>, server: &mut dyn Server) -> Watched {
    let started = (means.now)();
    let mut seen = Watch {
        started,
        answered: false,
        served: false,
        left: false,
        suspect_since: None,
    };
    let mut looked: Option<Duration> = None;
    loop {
        let stopping = (means.asked_to_stop)();
        if let Some(exited) = server.exited() {
            return match stopping {
                true => Watched::Stopped,
                false => Watched::Exited {
                    how: exited,
                    served: seen.served,
                },
            };
        }
        if stopping {
            end(means, server);
            return Watched::Stopped;
        }
        let now = (means.now)();
        if looked.is_none_or(|at| now.saturating_sub(at) >= HEALTH_EVERY) {
            looked = Some(now);
            if seen.judged((means.look)(server.id()), now) {
                (means.say)(&format!(
                    "the server (pid {}) is wedged: killing it",
                    server.id()
                ));
                if (means.kill)(server.id()).is_ok() && gone(means, server) {
                    return Watched::Wedged {
                        why: "the server did not serve and was killed".to_string(),
                        served: seen.served,
                    };
                }
                (means.say)("the wedged server is still there: it is looked at again");
                seen.suspect_since = None;
            }
        }
        (means.wait)(LOOK_EVERY);
    }
}

/// Wait up to [`GRACE`] for the server to exit.
fn gone(means: &Means<'_>, server: &mut dyn Server) -> bool {
    let mut waited = Duration::ZERO;
    while waited < GRACE {
        if server.exited().is_some() {
            return true;
        }
        (means.wait)(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
    server.exited().is_some()
}

/// End the server of a supervisor asked to stop: asked, then killed when it
/// outlives the grace.
fn end(means: &Means<'_>, server: &mut dyn Server) {
    let pid = server.id();
    if (means.terminate)(pid).is_ok() && gone(means, server) {
        return;
    }
    (means.say)("the server did not stop when asked: killing it");
    let _ = (means.kill)(pid);
    let _ = gone(means, server);
}

#[cfg(test)]
#[path = "supervise.test.rs"]
mod tests;
