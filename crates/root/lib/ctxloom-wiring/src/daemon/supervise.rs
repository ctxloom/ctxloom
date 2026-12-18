//! `daemon supervise`: the thin supervisor of one home's daemon server (owner
//! rulings 2026-12-03/04, container-children units U1 and U2).
//!
//! It runs `daemon serve` as its child and classifies how the child ended:
//! a clean exit ends supervision, the lock held by another ends it too (the
//! spawner reads that as a daemon to wait for), and anything else (exit 32, a
//! panic's 101, a signal) is a crash, restarted under a backoff, and, past
//! [`CRASH_CAP`] crashes with no [`HEALTHY_RESET`] of healthy service
//! between them, given up on with the reason.
//! It reads the child's health and lifecycle phase as it runs, and a server
//! that does not answer, or says NOT_SERVING while it should serve, is killed
//! by its pid after [`GRACE`] and restarted as a crash (stuck-boil: no
//! identity check of the process).
//!
//! The clock, the child, the health reader, the signals and the kill are
//! handed in ([`Means`]), so a test forces each race on a clock of its own
//! and never waits it out.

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

/// How many crashes in a row, with no [`HEALTHY_RESET`] of healthy service
/// between them, the supervisor gives up at.
pub(crate) const CRASH_CAP: usize = 5;

/// How long a server must be seen Ready, unbroken, before its crash starts
/// the count again from one. A count of crashes per span can never trip on a
/// loop whose cycle (start, replay, serve, judged wedged, killed, backoff) is
/// longer than the span, which is the loop that was observed; counting
/// crashes that come without healthy service between them trips on any such
/// loop, and a server that served this long was not the one that was
/// failing.
pub(crate) const HEALTHY_RESET: Duration = Duration::from_secs(600);

/// The wait before the restart after the first crash of a run; each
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
    /// Its advertisement is gone, the discovery file removed: a server
    /// withdraws it only as it exits (its idle exit, its stop), so one seen
    /// serving that has withdrawn is leaving, not wedged.
    Withdrawn,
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
#[derive(Clone, Copy)]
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
    /// The per-thread capture of the process with this id, as log lines,
    /// taken before it is killed so a wedge leaves its own cause. Bounded by
    /// the caller: it runs inside the kill's grace.
    pub capture: &'a dyn Fn(u32) -> Vec<String>,
    /// Whether the executable this supervisor runs was replaced.
    pub replaced: &'a dyn Fn() -> bool,
    /// The server's pid, recorded while it runs and cleared when it is gone.
    pub record: &'a dyn Fn(Option<u32>),
    /// Whether the server with this pid recorded, itself, that it served: a
    /// server killed before any look found it serving still says so.
    pub served: &'a dyn Fn(u32) -> bool,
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
    /// seen serving or recording that it served: a start that does not come
    /// up is not retried. Why.
    NeverServed(String),
}

/// Supervise until supervision ends.
pub(crate) fn run(means: &Means<'_>) -> Ended {
    let mut crashes = 0;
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
        let (why, ready_for) = match (means.spawn)() {
            Err(e) => (
                format!("the server could not be started: {e}"),
                Duration::ZERO,
            ),
            Ok(mut server) => {
                (means.record)(Some(server.id()));
                let watched = watch(means, server.as_mut());
                (means.record)(None);
                let (why, served, ready_for) = match watched {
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
                        ready_for,
                    }
                    | Watched::Wedged {
                        why,
                        served,
                        ready_for,
                    } => (why, served, ready_for),
                };
                if first && !served {
                    (means.say)(&format!(
                        "the first server never served: supervision ends ({why})"
                    ));
                    return Ended::NeverServed(why);
                }
                (why, ready_for)
            }
        };
        crashes = crashes_after(crashes, ready_for);
        first = false;
        (means.say)(&format!("the server crashed: {why}"));
        if crashes >= CRASH_CAP {
            return Ended::CrashLoop(format!(
                "{crashes} crashes with no {} minutes of healthy service between, the last: {why}",
                HEALTHY_RESET.as_secs() / 60
            ));
        }
        if !backed_off(means, crashes) {
            return Ended::Stopped;
        }
    }
}

/// The count of crashes in a row after one more: the next of the run, unless
/// the server that crashed had been seen Ready for [`HEALTHY_RESET`], which
/// makes this the first.
pub(crate) fn crashes_after(crashes: usize, ready_for: Duration) -> usize {
    match ready_for >= HEALTHY_RESET {
        true => 1,
        false => crashes + 1,
    }
}

/// The wait before the restart after the `crashes`th crash of a run.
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
    /// It exited; `served` is whether it was seen serving first, and
    /// `ready_for` how long it had been seen Ready, unbroken, when it did.
    Exited {
        how: Exited,
        served: bool,
        ready_for: Duration,
    },
    /// The supervisor was asked to stop, and the server is ended.
    Stopped,
    /// The server was killed for not serving: why, whether it was seen
    /// serving before, and how long it had been Ready, unbroken, when it
    /// was found wedged.
    Wedged {
        why: String,
        served: bool,
        ready_for: Duration,
    },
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
    /// When the unbroken run of looks that found it Ready began, while the
    /// last look did.
    ready_since: Option<Duration>,
    /// The last look.
    last: Option<Seen>,
}

impl Watch {
    /// How long the server has been Ready, unbroken, as of `now`.
    fn ready_for(&self, now: Duration) -> Duration {
        self.ready_since
            .map_or(Duration::ZERO, |since| now.saturating_sub(since))
    }

    /// Take in a look at `since` the start, and say whether it is wedged.
    fn judged(&mut self, seen: Seen, now: Duration) -> bool {
        if seen.health != Health::Down {
            self.answered = true;
        }
        match seen.phase {
            Some(Phase::Serving) => self.served = true,
            Some(Phase::Leaving) => self.left = true,
            // Withdrawn after serving: it is on its way out.
            Some(Phase::Withdrawn) if self.served => self.left = true,
            _ => {}
        }
        match seen.health {
            Health::Ready => {
                self.served = true;
                self.ready_since.get_or_insert(now);
            }
            _ => self.ready_since = None,
        }
        let phase = match seen.phase {
            Some(Phase::Withdrawn) | None => match self.served {
                true => Phase::Serving,
                false => Phase::Starting,
            },
            Some(phase) => phase,
        };
        self.last = Some(seen);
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
            (_, Phase::Starting | Phase::Withdrawn) => past_start,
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
        ready_since: None,
        last: None,
    };
    let mut looked: Option<Duration> = None;
    loop {
        let stopping = (means.asked_to_stop)();
        if let Some(exited) = server.exited() {
            return match stopping {
                true => Watched::Stopped,
                false => Watched::Exited {
                    how: exited,
                    served: seen.served || (means.served)(server.id()),
                    ready_for: seen.ready_for((means.now)()),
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
            let was_suspect = seen.suspect_since.is_some();
            let was_served = seen.served;
            let wedged = seen.judged((means.look)(server.id()), now);
            // A look that finds it serving says so: this line is what a kill
            // of the server is made to wait for. A server killed before any
            // look still served if it recorded so itself (`Means::served`).
            if seen.served && !was_served {
                (means.say)(&format!("the server (pid {}) is serving", server.id()));
            }
            if !was_suspect && seen.suspect_since.is_some() {
                (means.say)(&format!(
                    "the server (pid {}) looks wedged: {} (killed if it stays so for {}s)",
                    server.id(),
                    describing(seen.last),
                    GRACE.as_secs()
                ));
            }
            if wedged {
                (means.say)(&format!(
                    "the server (pid {}) is wedged: killing it ({}, suspect for {}s)",
                    server.id(),
                    describing(seen.last),
                    seen.suspect_since
                        .map_or(0, |since| now.saturating_sub(since).as_secs())
                ));
                for line in (means.capture)(server.id()) {
                    (means.say)(&line);
                }
                let killed = (means.kill)(server.id());
                if let Err(why) = &killed {
                    (means.say)(&format!("the kill could not be sent: {why}"));
                }
                if killed.is_ok() && gone(means, server) {
                    return Watched::Wedged {
                        why: "the server did not serve and was killed".to_string(),
                        served: seen.served || (means.served)(server.id()),
                        ready_for: seen.ready_for(now),
                    };
                }
                (means.say)("the wedged server is still there: it is looked at again");
                seen.suspect_since = None;
            }
        }
        (means.wait)(LOOK_EVERY);
    }
}

/// The look that is the evidence, for the log.
fn describing(seen: Option<Seen>) -> String {
    match seen {
        Some(seen) => format!("health {:?}, phase {:?}", seen.health, seen.phase),
        None => "no look".to_string(),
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
