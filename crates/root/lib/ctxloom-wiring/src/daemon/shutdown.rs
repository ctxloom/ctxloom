//! `ctxloom shutdown [<when>]` (owner, 2026-11-15: one ctxloom version runs
//! at a time): the daemon and the live interactive frontends, which outlive
//! their daemon (U5's adoption), asked to stop. An install does not run it:
//! it asks the daemon a plain `daemon stop`, which ends no frontend
//! (`scripts/install-shutdown.sh`).
//!
//! `<when>` is a span of the one grammar (rust-support's `duration-text`: `15m`,
//! `1h30m`, `now`); none given, the home config's `daemon.drain_timeout`,
//! else [`daemon_application::HAND_OVER_PERIOD`]. A span that is not `now`
//! DRAINS the daemon within it (`daemon stop --drain`'s request, its
//! timeout this one); the draining daemon TELLS each live frontend at once
//! that it will be stopped then (a `NotifyHolder` command, which the
//! frontend shows its human: owner, 2026-11-15, OD-63), and waits for the daemon to exit and the frontends to
//! end, at most that long (the daemon then a grace longer, as its period's
//! end stops what it still hosts, unless a live frontend keeps it: a
//! draining daemon stays while one remains, so its last reports reach it).
//! Then, `now` at once: the daemon is drained within no time, which asks
//! each live frontend to stop (a `RequestStop` command on its run's stream;
//! it stops its engine as a SIGTERM would, ruling 114, and reports its
//! end); they are waited for, and the daemon serving then is asked the plain stop
//! (`--even-if-live`: its engines stopped, ruling 114), waited for. Nothing
//! is killed. What still runs is said, and the command fails (10).
//!
//! The live frontends are the holders of the open leases of terminal runs,
//! which the daemon says (`Daemon.frontends`). The shutdown never starts a
//! daemon: one it started would be the running binary's and receive old
//! holds. With none serving but
//! the advertisement of a dead one left behind, it waits a bounded time
//! ([`FRONTENDS_RECONNECT`]) for the live frontends to reach a daemon of
//! their own, then drains and stops through whatever serves.
//!
//! Flush before install (owner ruling, 2026-11-16): a hold an older binary
//! wrote carries type URLs a newer daemon may not know, so the home's holds
//! are delivered through the daemon serving (none is ever started for it)
//! at the start, once the frontends have ended, and before the plain stop;
//! then the holds are judged. They are EMPTY when no hold has a live record
//! (a fact or a gap a flush would deliver, or a hold in a format this
//! ctxloom cannot read); a hold's set-aside part is never delivered again,
//! so it holds nothing a daemon will decode, and does not count. A hold
//! left undelivered is named, by session and count, and declines the
//! shutdown (20, `shutdown-held`: the state forbids reporting done), which
//! outranks what still runs (10); the installers refuse to replace the
//! binary on a decline.

use std::io::Write;
use std::time::{Duration, Instant};

use clap::{Arg as ClapArg, Command};
use cli_support::Exit;
use cli_support::Failure;
use coded_diagnostic::{code, Arg, Diagnostic};
use presentation::{render, Format, Render};
use serde::Serialize;

use run_ports::{HeldFacts, HoldError};
use runs_application::Undelivered;

use super::drain::{configured_drain_timeout, notice_text};
use super::{
    block_on, called, client_reaching, files_of, flush, own_stamp, serving, serving_here, Reach,
};
use crate::Wiring;

/// The command with the library's global flags.
type Call<'a> = cli_support::Call<'a, library_application::Flags>;

/// The answer written, or why it was not.
fn output(written: std::io::Result<()>) -> Result<(), Failure> {
    written.map_err(|e| {
        Failure::new(
            crate::LibError::Output {
                detail: e.to_string(),
            },
            Exit::FAILED,
        )
    })
}

/// The noun.
pub const NOUN: &str = "shutdown";

/// How much longer than its drain's timeout the daemon is waited for: its
/// period's end stops each one-shot (a five-second grace, then its end
/// recorded) and cuts each busy child before it exits.
const DRAIN_GRACE: Duration = Duration::from_secs(30);

/// How long the frontends asked to stop are waited for: the TUI's stop
/// grace (`Terminal::STOP_GRACE`), then its exit reported.
const FRONTENDS_WAIT: Duration = Duration::from_secs(20);

/// How long a shutdown that finds no daemon, but one's advertisement left
/// behind, waits for the live frontends to reach a daemon of their own.
const FRONTENDS_RECONNECT: Duration = Duration::from_secs(5);

/// How long the daemon asked the plain stop is waited for.
const STOP_WAIT: Duration = Duration::from_secs(30);

/// How long one flush of the home's holds may take, in all: longer than a
/// command's on its way in ([`flush::FLUSH_BOUND`]), as a shutdown is no
/// command anyone waits on to type the next.
const FLUSH_WAIT: Duration = Duration::from_secs(30);

/// How often what still runs is looked at.
const LOOK: Duration = Duration::from_millis(100);

/// The noun as the command line has it.
pub fn noun() -> Command {
    Command::new(NOUN)
        .about("Stop every running ctxloom of this user, gracefully within a time, then what remains")
        .arg(
            ClapArg::new("when")
                .value_name("DURATION")
                .help("How long from now the drain waits (15m, 1h30m, now); default the config's daemon.drain_timeout, else 5m. Asked of a drain already running, it ends at the sooner deadline, never later"),
        )
}

/// Why the shutdown is refused, or did not stop everything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShutdownError {
    /// `<when>` is no span.
    BadWhen { value: String, cause: String },
    /// What still runs once everything was asked to stop and waited for.
    Incomplete { daemon: String, frontends: String },
    /// What the home's holds still hold that no daemon took (owner,
    /// 2026-11-16, "flush before install"): `holds`, each session's said
    /// with its count.
    Held { holds: String },
}

impl std::fmt::Display for ShutdownError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ShutdownError {}

impl Diagnostic for ShutdownError {
    fn code(&self) -> &str {
        match self {
            ShutdownError::BadWhen { .. } => code!("shutdown-bad-time"),
            ShutdownError::Incomplete { .. } => code!("shutdown-incomplete"),
            ShutdownError::Held { .. } => code!("shutdown-held"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ShutdownError::BadWhen { value, cause } => vec![
                ("value", value.as_str().into()),
                ("ext_err_txt", cause.as_str().into()),
            ],
            ShutdownError::Incomplete { daemon, frontends } => vec![
                ("daemon", daemon.as_str().into()),
                ("frontends", frontends.as_str().into()),
            ],
            ShutdownError::Held { holds } => vec![("holds", holds.as_str().into())],
        }
    }
}

/// One value of each, for the catalog's test.
#[cfg(any(test, feature = "test-support"))]
pub fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(ShutdownError::BadWhen {
            value: "soon".to_string(),
            cause: "not a span".to_string(),
        }),
        Box::new(ShutdownError::Incomplete {
            daemon: "pid 4242".to_string(),
            frontends: "pid 77".to_string(),
        }),
        Box::new(ShutdownError::Held {
            holds: "amber-swift-owl (3 facts)".to_string(),
        }),
    ]
}

/// The holds of `held` that still hold a live record (owner, 2026-11-16:
/// shutdown flushes the holds, or confirms they are empty): a fact or a
/// gap no daemon took, or a hold this ctxloom cannot read. A set-aside part
/// is never delivered again, so it is no record a daemon will decode: it
/// is not counted ([`runs_application::undelivered`]).
pub fn undelivered_in<H: HeldFacts + ?Sized>(held: &H) -> Result<Vec<Undelivered>, HoldError> {
    Ok(runs_application::undelivered(&held.survey()?))
}

/// The holds `left` names, as shutdown says them: each session's harp
/// (else its session root) and what it holds, in the survey's order.
pub fn holds_said(left: &[Undelivered]) -> String {
    left.iter()
        .map(|hold| {
            let who = flush::harp_or_root(hold.session.as_deref(), &hold.root);
            if hold.unreadable {
                return format!("{who} (in a format this ctxloom cannot read)");
            }
            let mut what = Vec::new();
            if hold.facts > 0 {
                what.push(counted(hold.facts, "fact"));
            }
            if hold.gaps > 0 {
                what.push(counted(hold.gaps, "gap"));
            }
            format!("{who} ({})", what.join(", "))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `count` of `what`, plural when it is not one.
fn counted(count: u64, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// A hold left undelivered, in the json report's `held`.
#[derive(Debug, Serialize)]
struct HeldSaid {
    session: String,
    facts: u64,
    gaps: u64,
    unreadable: bool,
}

impl HeldSaid {
    fn of(hold: &Undelivered) -> HeldSaid {
        HeldSaid {
            session: flush::harp_or_root(hold.session.as_deref(), &hold.root),
            facts: hold.facts,
            gaps: hold.gaps,
            unreadable: hold.unreadable,
        }
    }
}

/// The command's verdict on what it `left` running and what the home's
/// holds still hold (`held`): done (0) when nothing runs and nothing is
/// held; a hold left undelivered is a DECLINE (20, the state forbids
/// reporting done, so an installer does not replace the binary: owner,
/// 2026-11-16), and it outranks what still runs (10), as the more severe
/// of two outcomes wins.
fn verdict(left: &Running, held: &[Undelivered]) -> Result<Exit, Failure> {
    if !held.is_empty() {
        return Err(Failure::new(
            ShutdownError::Held {
                holds: holds_said(held),
            },
            Exit::REFUSED,
        ));
    }
    if left.nothing() {
        return Ok(Exit::OK);
    }
    Err(Failure::new(
        ShutdownError::Incomplete {
            daemon: left
                .daemon
                .map_or("none".to_string(), |pid| format!("pid {pid}")),
            frontends: match left.frontends.as_slice() {
                [] => "none".to_string(),
                pids => pids_of(pids),
            },
        },
        Exit::FAILED,
    ))
}

/// What the shutdown did, step by step, and what it left running.
#[derive(Debug, Default, Serialize)]
struct Report {
    /// The drain's timeout in seconds; 0 for `now`.
    drain_seconds: u64,
    /// Each step, as it was said.
    steps: Vec<String>,
    /// The holds still holding a live record once everything stopped.
    held: Vec<HeldSaid>,
}

impl Render for Report {
    fn json(&self) -> impl Serialize + '_ {
        self
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        self.steps
            .iter()
            .try_for_each(|step| writeln!(out, "{step}"))
    }
}

/// What runs now: the daemon serving (its pid, what it hosts) and the
/// live frontends' process ids.
struct Running {
    daemon: Option<u32>,
    frontends: Vec<u32>,
}

impl Running {
    fn nothing(&self) -> bool {
        self.daemon.is_none() && self.frontends.is_empty()
    }

    fn said(&self) -> String {
        let daemon = self.daemon.map_or("no daemon".to_string(), |pid| {
            format!("the daemon (pid {pid})")
        });
        match self.frontends.as_slice() {
            [] => format!("{daemon}, no frontend"),
            pids => format!("{daemon}, frontends {}", pids_of(pids)),
        }
    }
}

/// What watching the frontends until a drain's time is up found.
struct Watched {
    /// What ran at the last look.
    last: Running,
    /// The frontends were gone before the drain's time: they ended on their
    /// own.
    ended_on_their_own: bool,
    /// Frontends seen running were gone only at or after the drain's time:
    /// the daemon's stop at its end ended them.
    stopped_by_the_period: bool,
}

/// Look at what runs, each [`LOOK`], until no frontend does or `deadline`
/// has passed; `last_live` keeps the last frontends seen running. A look
/// that finds none is judged by when it began: the daemon asks the
/// frontends to stop at its drain's end, which is never before `deadline`
/// (timed before the daemon was asked), so frontends gone only by then were
/// stopped by it, whatever the poll's lateness let one TUI do in the gap.
fn watch_frontends(
    deadline: Instant,
    last_live: &mut Vec<u32>,
    mut running: impl FnMut() -> Result<Running, Failure>,
    mut pause: impl FnMut(Duration),
    now: impl Fn() -> Instant,
) -> Result<Watched, Failure> {
    loop {
        let began = now();
        let last = running()?;
        if !last.frontends.is_empty() {
            last_live.clone_from(&last.frontends);
        }
        if last.frontends.is_empty() {
            let early = began < deadline;
            return Ok(Watched {
                last,
                ended_on_their_own: early,
                stopped_by_the_period: !early && !last_live.is_empty(),
            });
        }
        if now() >= deadline {
            return Ok(Watched {
                last,
                ended_on_their_own: false,
                stopped_by_the_period: false,
            });
        }
        pause(LOOK);
    }
}

/// The frontends said asked to stop: those `seen` running and those live
/// now, each once, in order.
fn asked_to_stop(seen: &[u32], live: &[u32]) -> Vec<u32> {
    let mut asked: Vec<u32> = seen.iter().chain(live).copied().collect();
    asked.sort_unstable();
    asked.dedup();
    asked
}

fn pids_of(pids: &[u32]) -> String {
    pids.iter()
        .map(|pid| format!("pid {pid}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Run `ctxloom shutdown`.
pub fn run(
    wiring: &Wiring,
    stamp: &str,
    call: &Call<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let when = call
        .matches
        .subcommand_matches(NOUN)
        .and_then(|matches| matches.get_one::<String>("when").cloned());
    let period = match &when {
        Some(text) => duration_text::parse(text).map_err(|cause| {
            Failure::new(
                ShutdownError::BadWhen {
                    value: text.clone(),
                    cause: cause.to_string(),
                },
                Exit::REFUSED,
            )
        })?,
        None => configured_drain_timeout(&wiring.fs(), wiring.home())
            .unwrap_or(daemon_application::HAND_OVER_PERIOD),
    };
    let format = call.format();
    let mut report = Report {
        drain_seconds: period.as_secs(),
        steps: Vec::new(),
        held: Vec::new(),
    };
    let mut say = |line: String| {
        if format == Format::Text {
            let _ = writeln!(out, "{line}");
        }
        report.steps.push(line);
    };
    let shut = Shutdown { wiring, stamp };
    let left = shut.down(period, &mut say)?;
    // Owner, 2026-11-16 ("flush before install"): done only once the
    // holds are empty, what a flush delivered gone and nothing live left.
    let spool = fact_spool::Spool::at_home(wiring.fs(), wiring.home());
    let held = undelivered_in(&spool).map_err(|e| Failure::new(e, Exit::FAILED))?;
    if held.is_empty() {
        say("held: nothing undelivered".to_string());
    } else {
        say(format!("held, undelivered: {}", holds_said(&held)));
    }
    report.held = held.iter().map(HeldSaid::of).collect();
    if format == Format::Json {
        output(render(out, format, &report))?;
    }
    verdict(&left, &held)
}

/// The shutdown of `wiring`'s home, as the client of stamp `stamp`.
struct Shutdown<'a> {
    wiring: &'a Wiring,
    stamp: &'a str,
}

impl Shutdown<'_> {
    /// What runs now: the daemon serving and the frontends it names.
    fn running(&self) -> Result<Running, Failure> {
        let status = block_on(self.client().status())?.map_err(called)?;
        Ok(match status {
            Some(daemon) => Running {
                daemon: Some(daemon.pid),
                frontends: daemon.frontends,
            },
            None => Running {
                daemon: None,
                frontends: Vec::new(),
            },
        })
    }

    /// Give the live frontends of a daemon that died the chance to reach
    /// their own: with none serving but its advertisement left behind, wait
    /// at most [`FRONTENDS_RECONNECT`] for one to serve (a frontend's watch
    /// only looks for a daemon; the one that starts it, as the frontend's own
    /// version, is its next lease renewal). The shutdown never starts a daemon itself: the
    /// installer runs the NEW binary's shutdown, and a daemon of the new
    /// version would receive old holds. With no advertisement nothing ran
    /// and nothing is waited for.
    fn await_frontends(&self, say: &mut dyn FnMut(String)) -> Result<(), Failure> {
        let files = files_of(self.wiring);
        if serving(self.wiring, &files)?.is_some() || files.discovery().is_none() {
            return Ok(());
        }
        let deadline = Instant::now() + FRONTENDS_RECONNECT;
        while Instant::now() < deadline {
            if serving(self.wiring, &files)?.is_some() {
                say("a frontend's daemon is serving again".to_string());
                return Ok(());
            }
            std::thread::sleep(LOOK);
        }
        Ok(())
    }

    /// Look at what runs until `done` says it is enough, or `within` has
    /// passed: what runs then.
    fn wait(&self, within: Duration, done: impl Fn(&Running) -> bool) -> Result<Running, Failure> {
        let deadline = Instant::now() + within;
        loop {
            let running = self.running()?;
            if done(&running) || Instant::now() >= deadline {
                return Ok(running);
            }
            std::thread::sleep(LOOK);
        }
    }

    /// How long the daemon asked the plain stop is waited for:
    /// [`STOP_WAIT`], or, under test-support, the daemon directory's
    /// `test-shutdown-stop-wait` (seconds), so a test of a daemon that will
    /// not stop waits less.
    fn stop_wait(&self) -> Duration {
        #[cfg(feature = "test-support")]
        if let Some(wait) = files_of(self.wiring).shutdown_stop_wait() {
            return wait;
        }
        STOP_WAIT
    }

    /// Deliver the home's holds to the daemon serving now, if one does
    /// (none is started: owner, 2026-11-16), within [`FLUSH_WAIT`]; what
    /// it delivered is said, and what it set aside is said as the command
    /// ends (H3's notice).
    fn flush(&self, say: &mut dyn FnMut(String)) {
        let Ok(Some(found)) = serving_here(self.wiring, &files_of(self.wiring)) else {
            return;
        };
        let own = own_stamp(self.wiring.env(), self.stamp);
        let flushed = flush::flush_within(self.wiring, own, &found, FLUSH_WAIT);
        match &flushed {
            flush::Flushed::Done(done) => {
                let (mut delivered, mut sessions) = (0, 0);
                for session in done {
                    let went = session.flushed.len() - session.set_aside().len();
                    if went > 0 {
                        delivered += went;
                        sessions += 1;
                    }
                }
                if delivered > 0 {
                    say(format!(
                        "delivered {} of {} to the daemon (pid {})",
                        counted(delivered as u64, "held fact"),
                        counted(sessions, "session"),
                        found.pid
                    ));
                }
            }
            flush::Flushed::Older { daemon } => say(format!(
                "the daemon is ctxloom {daemon}, newer than this one: what is held is left for it"
            )),
            flush::Flushed::Failed(e) => say(format!("the holds could not be read: {e}")),
            flush::Flushed::NotServing => {}
        }
        flush::to_say(flush::notices(&flushed));
    }

    /// A client of the daemon serving, starting none.
    fn client(&self) -> daemon_api_client::Client<Reach<'_>> {
        client_reaching(self.wiring, Reach::new(self.wiring, self.stamp).observing())
    }

    /// Drain within `period` (unless it is none), then stop what remains;
    /// what still runs after.
    fn down(&self, period: Duration, say: &mut dyn FnMut(String)) -> Result<Running, Failure> {
        self.await_frontends(say)?;
        let at_first = self.running()?;
        if at_first.nothing() {
            say("nothing of ctxloom is running".to_string());
            return Ok(at_first);
        }
        say(format!("running: {}", at_first.said()));
        let mut seen = at_first.frontends.clone();
        self.flush(say);
        if !period.is_zero() {
            // Timed before the daemon is asked: its drain, and so its stop of
            // the frontends, begin after this instant.
            let deadline = Instant::now() + period;
            if at_first.daemon.is_some() {
                let drained = block_on(self.client().drain(Some(period)))?.map_err(called)?;
                let hosts: Vec<String> = drained
                    .iter()
                    .flat_map(|daemon| daemon.runs.iter().map(|run| run.harp.clone()))
                    .collect();
                say(format!(
                    "asked the daemon to drain within {}; it hosts: {}",
                    duration_text::format_exact(period),
                    if hosts.is_empty() {
                        "nothing".to_string()
                    } else {
                        hosts.join(", ")
                    }
                ));
            }
            // The draining daemon tells each live frontend, at once, as a
            // command on its run's stream.
            for pid in &at_first.frontends {
                say(format!(
                    "told the frontend pid {pid}: {}",
                    notice_text(period)
                ));
            }
            // The frontends' last reports reach the daemon, or its holds,
            // as they end; those are delivered while it still serves.
            let mut last_live = at_first.frontends.clone();
            let watched = watch_frontends(
                deadline,
                &mut last_live,
                || self.running(),
                std::thread::sleep,
                Instant::now,
            )?;
            if watched.ended_on_their_own && !at_first.frontends.is_empty() {
                self.flush(say);
            }
            // Frontends that vanish only once the drain's time is up were
            // stopped by it: they were still running at its end.
            let up = watched.stopped_by_the_period || !watched.last.frontends.is_empty();
            let after = match up {
                true => Running {
                    daemon: watched.last.daemon,
                    frontends: last_live,
                },
                false => self.wait(
                    deadline.saturating_duration_since(Instant::now()),
                    Running::nothing,
                )?,
            };
            if after.nothing() {
                say("drained: everything ended".to_string());
                return Ok(after);
            }
            // The daemon's own period ends with it: it stops what it still
            // hosts, then exits, a grace later. A live frontend keeps it
            // (owner ruling, 2026-11-16: its last reports are the daemon's),
            // so the frontends are asked to stop now, while it serves.
            let after = match (after.daemon, after.frontends.is_empty()) {
                (Some(_), true) => self.wait(DRAIN_GRACE, |running| running.daemon.is_none())?,
                _ => after,
            };
            seen.clone_from(&after.frontends);
            say(format!(
                "after the drain's {}, still running: {}",
                duration_text::format_exact(period),
                after.said()
            ));
        }
        self.stop_what_remains(&seen, say)
    }

    /// Ask each live frontend to stop, then the daemon serving the plain
    /// stop, waiting for each; what still runs after.
    fn stop_what_remains(
        &self,
        seen: &[u32],
        say: &mut dyn FnMut(String),
    ) -> Result<Running, Failure> {
        // A drain's period that has passed has the daemon ask each frontend
        // to stop; `now` is a drain of no time. Those `seen` running count
        // as asked even if one has ended since.
        let live = asked_to_stop(seen, &self.running()?.frontends);
        if !live.is_empty() {
            block_on(self.client().drain(Some(Duration::ZERO)))?.map_err(called)?;
        }
        for pid in &live {
            say(format!("asked the frontend pid {pid} to stop"));
        }
        if !live.is_empty() {
            let after = self.wait(FRONTENDS_WAIT, |running| running.frontends.is_empty())?;
            if !after.frontends.is_empty() {
                say(format!(
                    "after {}, frontends still running: {}",
                    duration_text::format_exact(FRONTENDS_WAIT),
                    pids_of(&after.frontends)
                ));
            }
        }
        // What the frontends held as they ended, delivered before the stop.
        self.flush(say);
        if let Some(stopped) = block_on(self.client().stop(true))?.map_err(called)? {
            say(format!(
                "asked the daemon (pid {}) to stop even if live",
                stopped.pid
            ));
            let within = self.stop_wait();
            let after = self.wait(within, |running| running.daemon.is_none())?;
            if after.daemon.is_some() {
                say(format!(
                    "after {}, the daemon still serves",
                    duration_text::format_exact(within)
                ));
            }
        }
        let left = self.running()?;
        if left.nothing() {
            say("stopped: nothing of ctxloom is running".to_string());
        } else {
            say(format!("still running: {}", left.said()));
        }
        Ok(left)
    }
}

#[cfg(test)]
#[path = "shutdown.test.rs"]
mod tests;
