//! The daemon's heartbeat: the proof, behind `grpc.health.v1`, that its loop
//! is really running and not merely that its listener accepts.
//!
//! The loop ([`crate::serve`]'s rounds) beats at the start and the end of
//! each round. A dedicated OS thread (never a task on the runtime, which a
//! busy daemon starves) judges the beat with [`judge`]: a young beat is
//! [`Liveness::Beating`]; an old one is [`Liveness::Busy`] while the loop
//! thread's CPU time still advances (a long round, decoding a huge stream)
//! and [`Liveness::Stuck`] when it does not (a deadlock, a blocked await).
//! A loop busy past [`SPIN_CEILING`] is [`Liveness::Spinning`]: a livelock is
//! still caught. Busy is SERVING; Stuck and Spinning are NOT_SERVING.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hook_listener::ServingStatus;
use thread_cpu::ThreadCpu;

/// How many of the daemon's polls a round may be late before the loop is
/// called stale: a round is woken at least every poll, so this many missed
/// ones is not a busy round but a stopped one.
pub const STALE_POLLS: u32 = 4;

/// What a round may take beyond its polls (a tick that reads a slow store,
/// a drain's hand-over) before the loop is called stale.
pub const ROUND_ALLOWANCE: Duration = Duration::from_secs(30);

/// How often the health thread looks at the beat.
pub const LOOK_EVERY: Duration = Duration::from_millis(500);

/// How long the loop thread may use no CPU, once stale, before it is called
/// stuck: a few looks, so a busy round that blocks for an instant (a read of
/// the store) is not called stuck and flapped back.
pub const IDLE_GRACE: Duration = Duration::from_secs(2);

/// How long a loop may be stale yet busy before it is called spinning. A
/// round that is merely long (the stream that crash-looped the daemon took
/// over 30 s) must not be killed, but a livelock burns CPU too and must
/// still be caught: fifteen minutes is far beyond any real round and short
/// of a day of a hung daemon.
pub const SPIN_CEILING: Duration = Duration::from_secs(15 * 60);

/// How old the beat may grow before the daemon is called stale: `STALE_POLLS`
/// polls plus `ROUND_ALLOWANCE`, so it follows the daemon's round period.
pub fn stale_after(poll: Duration) -> Duration {
    poll.saturating_mul(STALE_POLLS)
        .saturating_add(ROUND_ALLOWANCE)
}

/// When the loop last made progress, on this process's clock.
pub struct Heartbeat {
    origin: Instant,
    /// Milliseconds after `origin` of the last beat.
    last: AtomicU64,
    /// Set until the loop's first beat: its start-up (a catch-up that
    /// replays every read model from the start of the log) is longer than
    /// any round and beats nothing.
    starting: AtomicBool,
}

impl Heartbeat {
    /// A heartbeat that has just beaten.
    pub fn new() -> Heartbeat {
        Heartbeat {
            origin: Instant::now(),
            last: AtomicU64::new(0),
            starting: AtomicBool::new(false),
        }
    }

    /// A heartbeat of a loop that has not yet begun its rounds: judged by
    /// the start-up's allowance until the first [`Heartbeat::beat`].
    pub fn starting() -> Heartbeat {
        Heartbeat {
            starting: AtomicBool::new(true),
            ..Heartbeat::new()
        }
    }

    /// A starting heartbeat whose start-up began `by` ago.
    #[cfg(test)]
    pub fn starting_aged(by: Duration) -> Heartbeat {
        Heartbeat {
            starting: AtomicBool::new(true),
            ..Heartbeat::aged(by)
        }
    }

    /// Whether the loop has yet to make its first round.
    pub fn is_starting(&self) -> bool {
        self.starting.load(Ordering::Acquire)
    }

    /// A heartbeat whose last beat is `by` old: a loop that has been
    /// starting for that long, with no waiting for it.
    #[cfg(test)]
    pub fn aged(by: Duration) -> Heartbeat {
        Heartbeat {
            origin: Instant::now()
                .checked_sub(by)
                .expect("an age the clock can go back"),
            last: AtomicU64::new(0),
            starting: AtomicBool::new(false),
        }
    }

    /// The loop made progress; its start-up, if any, is over.
    pub fn beat(&self) {
        self.starting.store(false, Ordering::Release);
        self.stamp();
    }

    /// The time is now, whatever the loop's state: the health thread's own
    /// first look is of a start-up that begins now.
    fn stamp(&self) {
        let now = u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last.store(now, Ordering::Release);
    }

    /// How long since the last beat.
    pub fn age(&self) -> Duration {
        let last = Duration::from_millis(self.last.load(Ordering::Acquire));
        self.origin.elapsed().saturating_sub(last)
    }
}

impl Default for Heartbeat {
    fn default() -> Heartbeat {
        Heartbeat::new()
    }
}

/// How the loop is, judged from its beat and its thread's CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    /// The beat is young: the loop is making rounds.
    Beating,
    /// The beat is old but the loop thread is using CPU: a long round.
    Busy,
    /// The beat is old and the loop thread uses none: a deadlock, or an
    /// await that never wakes.
    Stuck,
    /// Busy for longer than the ceiling: a livelock, not a long round.
    Spinning,
}

impl Liveness {
    /// What the health service says: only a loop that makes progress, by
    /// beat or by CPU, is SERVING.
    pub fn status(self) -> ServingStatus {
        match self {
            Liveness::Beating | Liveness::Busy => ServingStatus::Serving,
            Liveness::Stuck | Liveness::Spinning => ServingStatus::NotServing,
        }
    }
}

/// Judge the loop. `beat_age` is the beat's age and `bound` how old it may
/// grow; `cpu_advanced` whether the loop thread's CPU time advanced across
/// the look window; `stale_since` how long the loop has been stale yet busy
/// (`None` when it has not been); `ceiling` how long that may last.
pub fn judge(
    beat_age: Duration,
    cpu_advanced: bool,
    stale_since: Option<Duration>,
    bound: Duration,
    ceiling: Duration,
) -> Liveness {
    if beat_age <= bound {
        return Liveness::Beating;
    }
    if !cpu_advanced {
        return Liveness::Stuck;
    }
    match stale_since {
        Some(since) if since > ceiling => Liveness::Spinning,
        _ => Liveness::Busy,
    }
}

/// How the health thread is timed.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How old the beat may grow ([`stale_after`]).
    pub bound: Duration,
    /// How often to look ([`LOOK_EVERY`]).
    pub every: Duration,
    /// How long no CPU is called stuck ([`IDLE_GRACE`]).
    pub idle_grace: Duration,
    /// How long busy-and-stale is a long round ([`SPIN_CEILING`]).
    pub ceiling: Duration,
}

impl Timing {
    /// The daemon's, over a beat bound.
    pub fn of(bound: Duration) -> Timing {
        Timing {
            bound,
            every: LOOK_EVERY,
            idle_grace: IDLE_GRACE,
            ceiling: SPIN_CEILING,
        }
    }
}

/// One health thread's memory between its looks.
struct Looks {
    cpu: Option<Box<dyn ThreadCpu>>,
    last_cpu: Option<Duration>,
    /// When the loop's CPU time last advanced.
    advanced_at: Instant,
    /// When the loop first looked stale yet busy.
    busy_since: Option<Instant>,
    /// Whether a failed read has been said.
    said_unreadable: bool,
    /// The loop thread's CPU used since the look before the last, when read.
    last_delta: Option<Duration>,
    /// The beat's age at the last look.
    last_beat_age: Duration,
}

impl Looks {
    fn new(cpu: Option<Box<dyn ThreadCpu>>, now: Instant) -> Looks {
        Looks {
            cpu,
            last_cpu: None,
            advanced_at: now,
            busy_since: None,
            said_unreadable: false,
            last_delta: None,
            last_beat_age: Duration::ZERO,
        }
    }

    /// The CPU the loop thread used between the last two looks: what tells a
    /// long round (it advances) from a park (it stands still). `None` when
    /// the clock cannot be read.
    pub(crate) fn cpu_delta(&self) -> Option<Duration> {
        self.last_delta
    }

    /// The beat's age at the last look.
    pub(crate) fn beat_age(&self) -> Duration {
        self.last_beat_age
    }

    /// One look at `now`: the judgement. A CPU time that cannot be read
    /// (said once, through `note`) is no evidence of progress, so that look
    /// is the beat's alone.
    fn look(
        &mut self,
        heartbeat: &Heartbeat,
        timing: Timing,
        now: Instant,
        note: &mut dyn FnMut(&str),
    ) -> Liveness {
        match self.cpu.as_ref().map(|cpu| cpu.cpu_time()) {
            Some(Ok(time)) => {
                self.last_delta = Some(time.saturating_sub(self.last_cpu.unwrap_or(time)));
                if self.last_cpu.is_none_or(|last| time > last) {
                    self.advanced_at = now;
                }
                self.last_cpu = Some(time);
            }
            Some(Err(why)) if !self.said_unreadable => {
                self.said_unreadable = true;
                note(&format!(
                    "the loop thread's CPU time cannot be read ({why}): health is judged by the beat alone"
                ));
            }
            _ => {}
        }
        let beat_age = heartbeat.age();
        self.last_beat_age = beat_age;
        // A start-up is allowed as long as the ceiling, not the round's
        // bound: past it, a start-up that never ends is still caught.
        let bound = if heartbeat.is_starting() {
            timing.bound.max(timing.ceiling)
        } else {
            timing.bound
        };
        let readable = self.last_cpu.is_some() && self.cpu.is_some();
        let advanced = readable && now.duration_since(self.advanced_at) <= timing.idle_grace;
        let stale_busy = beat_age > bound && advanced;
        let since = match (stale_busy, self.busy_since) {
            (false, _) => None,
            (true, None) => Some(now),
            (true, Some(at)) => Some(at),
        };
        self.busy_since = since;
        let stale_for = since.map(|at| now.duration_since(at));
        judge(beat_age, advanced, stale_for, bound, timing.ceiling)
    }
}

/// The log line for a change of liveness from `from` (`None` at the first
/// look) to `to`, with the beat's age and the loop thread's CPU delta over
/// the last look.
fn change_line(
    from: Option<Liveness>,
    to: Liveness,
    beat_age: Duration,
    cpu_delta: Option<Duration>,
) -> String {
    let change = match from {
        Some(from) => format!("{from:?} -> {to:?}"),
        None => format!("{to:?}"),
    };
    let cpu = match cpu_delta {
        Some(delta) => format!("cpu +{}ms", delta.as_millis()),
        None => "cpu unreadable".to_string(),
    };
    format!(
        "loop health: {change} (beat age {:.1}s, loop thread {cpu} over the last look)",
        beat_age.as_secs_f64()
    )
}

/// The health thread, running until [`HealthThread::stop`].
pub struct HealthThread {
    /// Dropped to stop it: its sleep is a receive with a timeout.
    stop: Option<mpsc::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

/// Start the thread named `ctxloom-health`: every `timing.every` it judges
/// `heartbeat` against `cpu` (the loop thread's, made on the loop thread) and
/// hands `publish` the status when it changes. `note` says a line of the
/// daemon's log. The first status is published from a beat made now, so a
/// start-up that outlasted the bound is not called stale.
// SYNC-REQUIRED: the beat precedes the thread's first look; the other way
// round the first report can be NOT_SERVING for a loop that has only been
// starting.
#[cfg(test)]
pub fn spawn(
    heartbeat: std::sync::Arc<Heartbeat>,
    cpu: Option<Box<dyn ThreadCpu>>,
    timing: Timing,
    publish: impl FnMut(ServingStatus) + Send + 'static,
    note: impl FnMut(&str) + Send + 'static,
) -> std::io::Result<HealthThread> {
    spawn_with(
        heartbeat,
        cpu,
        timing,
        publish,
        note,
        |_: &mut dyn FnMut(&str)| {},
    )
}

/// [`spawn`], and at every look also `each_look`, which may say a line of
/// the log (through the callback it is handed): what the daemon watches
/// besides the beat, on the one thread a busy runtime cannot starve.
pub fn spawn_with(
    heartbeat: std::sync::Arc<Heartbeat>,
    cpu: Option<Box<dyn ThreadCpu>>,
    timing: Timing,
    mut publish: impl FnMut(ServingStatus) + Send + 'static,
    mut note: impl FnMut(&str) + Send + 'static,
    mut each_look: impl FnMut(&mut dyn FnMut(&str)) + Send + 'static,
) -> std::io::Result<HealthThread> {
    heartbeat.stamp();
    let (stop, stopped) = mpsc::channel::<()>();
    let join = std::thread::Builder::new()
        .name("ctxloom-health".to_string())
        .spawn(move || {
            let mut looks = Looks::new(cpu, Instant::now());
            let mut said = None;
            let mut said_liveness = None;
            loop {
                let liveness = looks.look(&heartbeat, timing, Instant::now(), &mut note);
                // Every change of liveness is a line, so a wedge names its
                // own onset: Busy and Beating share a status but not a cause.
                if said_liveness != Some(liveness) {
                    note(&change_line(
                        said_liveness,
                        liveness,
                        looks.beat_age(),
                        looks.cpu_delta(),
                    ));
                    said_liveness = Some(liveness);
                }
                each_look(&mut note);
                let now = liveness.status();
                if said != Some(now) {
                    publish(now);
                    said = Some(now);
                }
                match stopped.recv_timeout(timing.every) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        })?;
    Ok(HealthThread {
        stop: Some(stop),
        join: Some(join),
    })
}

impl HealthThread {
    /// Stop the thread and wait until it has gone and dropped everything it
    /// held: the daemon does this before it lets its listener and store go,
    /// so the store's close finds no holder of the thread's, and a late look
    /// cannot set the status back after the listener's shutdown.
    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        drop(self.stop.take());
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for HealthThread {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
#[path = "heartbeat.test.rs"]
mod tests;
