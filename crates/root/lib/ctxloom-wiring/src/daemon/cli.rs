//! The `daemon` noun's verbs: `serve`, `start`, `status`, `stop` and `resolve`, the CLI's
//! words for what the rest of this module does (finding, reaching and asking
//! the daemon). The only part of `daemon/` that names a frontend crate.

use std::io::Write;
use std::sync::Arc;

use clap::{Command, FromArgMatches, Subcommand};
use cli_support::{Exit, ExitClass};
use ctxloom_cli::{shaped, Call, CliError, Failure};
use ctxloom_presentation::{schema, Schema, Speaker};
use presentation::{Catalog, Render};
use process_env::EnvSnapshot;
use serde::Serialize;

use std::time::Duration;

use ctxloom_compose::{LibError, Wiring};

use super::broker_status::BrokerStatus;
use super::pid;
use super::stop_error::StopError;
use super::supervise_run;
use super::*;
use ctxloom_compose::daemon::giveup::GiveUp;

schema!(
    /// `daemon status` and `daemon stop`'s value: the daemons, and in
    /// `status` the supervisor's broker beside them (`broker`).
    DaemonListSchema = "ctxloom.cli.v1.DaemonList"
);
schema!(
    /// `daemon ensure`'s value: where to connect.
    EnsuredSchema = "ctxloom.cli.v1.DaemonEnsured"
);
schema!(
    /// `daemon resolve`'s value: the project.
    ResolvedSchema = "ctxloom.cli.v1.DaemonResolved"
);

/// `view`, the daemons, as the answer.
fn said_list<V: Render>(
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    view: &V,
) -> Result<(), Failure> {
    output(say::<DaemonListSchema, _>(speaker, out, view))
}

/// `view` as the answer: its json the document's value, or its text.
fn say<S: Schema, V: Render>(
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    view: &V,
) -> std::io::Result<()> {
    speaker.document::<S, _>(out, &view.json(), |out| view.text(out))
}

#[derive(Subcommand, Debug)]
enum DaemonVerb {
    /// Be the user's daemon
    #[command(hide = true)]
    Serve {
        /// Exit after this many seconds with nothing hosted and nothing to do
        #[arg(long, default_value_t = 600)]
        idle_seconds: u64,
        /// How often to look at the stores, in milliseconds
        #[arg(long, default_value_t = 500)]
        poll_ms: u64,
        /// How long a drain waits for a busy child, in seconds, before it
        /// hands it over anyway, its turn cut
        #[arg(long, default_value_t = daemon_api_contract::HAND_OVER_PERIOD.as_secs())]
        hand_over_seconds: u64,
    },
    /// Run the daemon, and start it again after a crash
    #[command(hide = true)]
    Supervise {
        /// Handed to the server: exit after this many idle seconds
        #[arg(long)]
        idle_seconds: Option<u64>,
    },
    /// Start the daemon, trying again after its supervisor gave up
    ///
    /// A daemon that crashes over and over, or never comes up, is given up
    /// on: its supervisor stops, says why in the daemon log, and leaves a
    /// record, so that no command or hook starts the same build into the
    /// same failure again. This starts the daemon anyway, and clears that
    /// record. With a daemon already serving it only says where.
    Start,
    /// Say whether a daemon serves, and where
    Status,
    /// Stop the daemon, or schedule its drain within DURATION and return
    ///
    /// With a DURATION (15m, 1h30m, `now`) the daemon drains: it tells its
    /// live sessions, hands what it hosts over to the next daemon within the
    /// time, stops what remains and exits. The command asks, says when the
    /// drain ends, and returns; it waits for nothing. Without one, the
    /// daemon stops at once, refused while it hosts live runs.
    Stop {
        /// How long the drain waits (15m, 1h30m, now)
        #[arg(value_name = "DURATION", conflicts_with_all = ["even_if_live", "drain"])]
        duration: Option<String>,
        /// Stop it even while it hosts live runs, ending them first
        #[arg(long, conflicts_with = "drain")]
        even_if_live: bool,
        /// Drain within the configured `daemon.drain_timeout`
        #[arg(long)]
        drain: bool,
    },
    /// Start a daemon if none serves, and say where a client connects
    #[command(hide = true)]
    Ensure,
    /// Register this project with the daemon, or recheck it
    #[command(hide = true)]
    Resolve,
}

/// The noun: `status` and `stop` are shown; `serve`, `ensure` and `resolve`
/// are the plumbing the commands themselves call, hidden.
pub(crate) fn noun() -> Command {
    shaped(DaemonVerb::augment_subcommands(
        Command::new(NOUN)
            .about("The user's daemon")
            .subcommand_required(true),
    ))
}

/// The one json schema of `daemon status` and `daemon stop` (owner, dogfood
/// 2026-11-21): `{"daemons": [...]}`, each the `Daemon`'s proto3 JSON
/// (ruling 146), the list empty when none served; the text carries the
/// message. A count is the list's length: there is no second shape.
#[derive(Serialize)]
struct DaemonList<'a> {
    daemons: Vec<&'a daemon_proto::v1::Daemon>,
    /// The supervisor's broker, where it has one (`status` only): its state,
    /// and for a give-up its code. No token is ever here.
    #[serde(skip_serializing_if = "Option::is_none")]
    broker: Option<&'a BrokerStatus>,
}

impl<'a> DaemonList<'a> {
    fn of(daemon: Option<&'a daemon_proto::v1::Daemon>) -> Self {
        Self {
            daemons: daemon.into_iter().collect(),
            broker: None,
        }
    }
}

/// What `status` answers: the daemon as it says itself (`GetDaemon`), or
/// none serving; its warnings and, for each of its readiness probes in order,
/// the words of why it failed (empty for one that did not), all said in the
/// command's catalog. Its json is [`DaemonList`].
struct Status(
    Option<daemon_proto::v1::Daemon>,
    Vec<String>,
    Vec<String>,
    Option<GiveUp>,
    Option<BrokerStatus>,
);

impl Status {
    /// `found`, its warnings and its probes' failures said in `catalog`'s
    /// words, and the give-up record of the daemon's supervisor, if one
    /// stands.
    fn in_words(
        found: Option<daemon_proto::v1::Daemon>,
        catalog: &Catalog,
        gave_up: Option<GiveUp>,
        broker: Option<BrokerStatus>,
    ) -> Self {
        let warnings = found
            .as_ref()
            .map(|daemon| warned(&daemon.warnings, catalog))
            .unwrap_or_default();
        let whys = found
            .as_ref()
            .map(|daemon| probe_whys(daemon, catalog))
            .unwrap_or_default();
        Status(found, warnings, whys, gave_up, broker)
    }
}

impl Render for Status {
    fn json(&self) -> impl Serialize + '_ {
        DaemonList {
            broker: self.4.as_ref(),
            ..DaemonList::of(self.0.as_ref())
        }
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        let broker = |out: &mut dyn Write| match &self.4 {
            Some(broker) => write!(out, "{}", broker.text()),
            None => Ok(()),
        };
        let Some(daemon) = &self.0 else {
            writeln!(out, "no ctxloom daemon is serving")?;
            // The record is the supervisor's, for the build it names; the
            // json is the daemons alone.
            if let Some(gave_up) = &self.3 {
                writeln!(
                    out,
                    "its supervisor gave up on build {} at {}: {}; `ctxloom daemon start` tries again",
                    gave_up.stamp,
                    gave_up.at_text(),
                    gave_up.why
                )?;
            }
            return broker(out);
        };
        // DRAFT text: a daemon that holds the lock and does not answer its
        // health check (hung).
        if daemon.health == daemon_proto::v1::daemon::Health::NotServing as i32 {
            writeln!(
                out,
                "NOT_SERVING: a ctxloom daemon (pid {}), ctxloom {}, holds the lock at {} but does not answer its health check; stop it with `kill -TERM {}`",
                daemon.pid, daemon.version, daemon.endpoint, daemon.pid
            )?;
            return broker(out);
        }
        writeln!(
            out,
            "serving at {} (pid {}), ctxloom {}",
            daemon.endpoint, daemon.pid, daemon.version
        )?;
        writeln!(
            out,
            "idle {} of {}",
            duration_text::format_exact(Duration::from_secs(daemon.idle_seconds)),
            duration_text::format_exact(Duration::from_secs(daemon.idle_limit_seconds))
        )?;
        writeln!(out, "phase: {}", phase_word(daemon.phase))?;
        if daemon.phase == daemon_proto::v1::daemon::Phase::Draining as i32 {
            writeln!(
                out,
                "draining: handing what it hosts over to the next daemon"
            )?;
        }
        for (at, probe) in daemon.readiness.iter().enumerate() {
            let why = self.2.get(at).map_or("", String::as_str);
            writeln!(out, "probe {}: {}", probe.service, probe_word(probe, why))?;
        }
        // What it warns of (OD-52), in this command's catalog's words.
        for warning in &self.1 {
            writeln!(out, "{warning}")?;
        }
        for run in &daemon.runs {
            writeln!(out, "hosting {} ({})", run.harp, run.session)?;
        }
        if let Some(link) = &daemon.broker {
            writeln!(out, "{}", link_words(link))?;
        }
        broker(out)
    }
}

/// What `status` says of the daemon's own connection to its broker: where,
/// whether connected (and since when), and the names ctxloom gave its stream
/// and subjects. Never the token.
fn link_words(link: &daemon_proto::v1::BrokerLink) -> String {
    use time::format_description::well_known::Rfc3339;
    let since = link
        .since
        .as_ref()
        .and_then(|at| time::OffsetDateTime::from_unix_timestamp(at.seconds).ok())
        .and_then(|at| at.format(&Rfc3339).ok());
    let state = match (link.connected, since) {
        (true, Some(since)) => format!("connected to {} since {since}", link.url),
        (true, None) => format!("connected to {}", link.url),
        (false, _) => format!("not connected to {}", link.url),
    };
    format!(
        "broker connection: {state} (stream {}, subjects {}.>)",
        link.stream, link.prefix
    )
}

/// What `status` says of one readiness probe: its outcome, and why when it
/// failed (`why`, said in the catalog's words).
fn probe_word(probe: &daemon_proto::v1::ReadinessProbe, why: &str) -> String {
    use daemon_proto::v1::readiness_probe::Outcome;
    match Outcome::try_from(probe.outcome) {
        Ok(Outcome::Pending) => "pending".to_string(),
        Ok(Outcome::Passed) => "passed".to_string(),
        Ok(Outcome::Failed) => format!("failed: {why}"),
        Ok(Outcome::Unspecified) | Err(_) => "unknown".to_string(),
    }
}

/// The word `status` says for a daemon's phase.
fn phase_word(phase: i32) -> &'static str {
    use daemon_proto::v1::daemon::Phase;
    match Phase::try_from(phase) {
        Ok(Phase::Starting) => "starting",
        Ok(Phase::Serving) => "serving",
        Ok(Phase::Draining) => "draining",
        Ok(Phase::Stopping) => "stopping",
        Ok(Phase::Unspecified) | Err(_) => "unknown",
    }
}

/// The daemon that holds the lock and advertises itself but does not answer
/// its health check, as `daemon status` tells it: its pid, endpoint and stamp
/// from the discovery file, its health NOT_SERVING.
fn not_serving(
    files: &ctxloom_compose::daemon::files::DaemonFiles,
) -> Option<daemon_proto::v1::Daemon> {
    let silent = files.silent_holder(|found| live(found) || !listens(found))?;
    Some(daemon_proto::v1::Daemon {
        name: "daemon".to_string(),
        pid: silent.pid,
        endpoint: silent.endpoint,
        version: silent.stamp,
        health: daemon_proto::v1::daemon::Health::NotServing as i32,
        ..daemon_proto::v1::Daemon::default()
    })
}

/// `daemon status`: the daemon as it says itself, or none serving, with what
/// the supervisor gave up on and its broker.
fn status(
    wiring: &Wiring,
    stamp: &str,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    // It shows the daemon's warnings itself (OD-52): it hears none.
    let reach = Reach::new(wiring, stamp).observing().showing_warnings();
    let found = block_on(client_reaching(wiring, reach).status())?.map_err(called)?;
    let files = files_of(wiring);
    let found = found.or_else(|| not_serving(&files));
    let gave_up = files.give_up();
    let broker = BrokerStatus::of(&files, files.supervisor().is_some(), &|pid| {
        !pid::exited(pid)
    });
    said_list(
        speaker,
        out,
        &Status::in_words(found, speaker, gave_up, broker),
    )?;
    Ok(Exit::OK)
}

/// How a stop was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stopping {
    /// The plain stop: the daemon exits now.
    Plain,
    /// A drain within the span, or (none) within the daemon's own configured
    /// time: the daemon hands what it hosts over and exits by then; the
    /// command returned when it was asked.
    Drain(Option<Duration>),
}

/// What `stop` answers (smoke 2026-11-19): the daemon it asked to stop, as
/// the answer says it, or none serving; how it was asked. Its json is
/// [`DaemonList`].
struct Stopped(Option<daemon_proto::v1::Daemon>, Stopping);

impl Render for Stopped {
    fn json(&self) -> impl Serialize + '_ {
        DaemonList::of(self.0.as_ref())
    }

    // DRAFT text (smoke 2026-11-19): `daemon stop` said nothing.
    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        let Some(daemon) = &self.0 else {
            return writeln!(out, "no ctxloom daemon was serving: nothing to stop");
        };
        match self.1 {
            Stopping::Plain => writeln!(
                out,
                "stopped the ctxloom daemon (pid {}), ctxloom {}",
                daemon.pid, daemon.version
            ),
            Stopping::Drain(within) => writeln!(
                out,
                "asked the ctxloom daemon (pid {}), ctxloom {}, to drain: it hands what it hosts over and exits within {}",
                daemon.pid,
                daemon.version,
                within.map_or("its configured drain time".to_string(), duration_text::format_exact)
            ),
        }
    }
}

/// A daemon that holds the store and does not answer, given the grace to
/// answer and then killed ([`stalled::end`]), the process killed with
/// `kill -KILL` and looked at with `ps` (unix; elsewhere the kill fails and
/// the daemon is named as stalled). A zombie, which has exited and waits only
/// for its parent to collect it, is gone.
fn ended_stalled(files: &ctxloom_compose::daemon::files::DaemonFiles, pid: u32) -> stalled::Ended {
    // The supervisor, if one runs, is told to end supervision BEFORE its
    // server is killed, so it reads the kill as the stop it is, never a
    // crash to restart.
    let supervisor = files.supervisor();
    stalled::end(
        pid,
        stall_grace(files),
        &stalled::Means {
            stalled: &|| not_serving(files).is_some_and(|daemon| daemon.pid == pid),
            wait: &std::thread::sleep,
            kill: &|pid| {
                if let Some(supervisor) = supervisor {
                    pid::signal("-TERM", supervisor)?;
                }
                pid::signal("-KILL", pid)
            },
            gone: &pid::exited,
        },
    )
}

/// A supervisor with no server asked to end supervision (SIGTERM): given
/// time to end its server and itself, then killed. A supervisor ends its
/// server within two graces at most, so it is waited for three.
fn ended_supervisor(pid: u32) -> stalled::Ended {
    let asked = pid::signal("-TERM", pid);
    stalled::end(
        pid,
        stalled::GRACE * 3,
        &stalled::Means {
            stalled: &|| asked.is_ok() && !pid::exited(pid),
            wait: &std::thread::sleep,
            kill: &|pid| pid::signal("-KILL", pid),
            gone: &pid::exited,
        },
    )
}

/// No server answers and none is stalled, but a supervisor runs (its server
/// is in backoff, or has not advertised yet): a plain stop ends supervision,
/// so the server is not started again. None when no supervisor runs.
fn end_supervision(
    files: &ctxloom_compose::daemon::files::DaemonFiles,
    out: &mut dyn Write,
    speaker: &Speaker<'_>,
) -> Result<Option<Exit>, Failure> {
    let Some(supervisor) = files.supervisor() else {
        return Ok(None);
    };
    if ended_supervisor(supervisor) == stalled::Ended::Survived {
        return Err(failed(StopError::Stalled {
            pid: supervisor,
            endpoint: String::new(),
        }));
    }
    said_list(speaker, out, &Unsupervised(supervisor))?;
    Ok(Some(Exit::OK))
}

/// What `stop` answers for a supervisor that had no server running: it was
/// told to end supervision. Its json is [`DaemonList`], empty.
struct Unsupervised(u32);

impl Render for Unsupervised {
    fn json(&self) -> impl Serialize + '_ {
        DaemonList::of(None)
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        writeln!(
            out,
            "stopped the ctxloom supervisor (pid {}): no daemon was serving",
            self.0
        )
    }
}

/// How long a daemon that does not answer is given before it is killed: the
/// default's, or under test-support the switch's.
#[cfg(feature = "test-support")]
fn stall_grace(files: &ctxloom_compose::daemon::files::DaemonFiles) -> Duration {
    files.stall_grace_override().unwrap_or(stalled::GRACE)
}

#[cfg(not(feature = "test-support"))]
fn stall_grace(_: &ctxloom_compose::daemon::files::DaemonFiles) -> Duration {
    stalled::GRACE
}

/// What `stop` answers for a daemon that did not answer and was killed after
/// the grace ([`stalled`]). Its json is [`DaemonList`].
struct Killed(daemon_proto::v1::Daemon);

impl Render for Killed {
    fn json(&self) -> impl Serialize + '_ {
        DaemonList::of(Some(&self.0))
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        writeln!(
            out,
            "killed the ctxloom daemon (pid {}), ctxloom {}: it did not answer its health check",
            self.0.pid, self.0.version
        )
    }
}

/// `warnings`, as `daemon status` says them in text: each its message in
/// `catalog`'s words, then its fix where the catalog has one.
fn warned(warnings: &[daemon_proto::v1::Notice], catalog: &Catalog) -> Vec<String> {
    warnings
        .iter()
        .map(|notice| {
            let warning = run_control::client::report_of(&notice.code, &notice.args);
            let fix = run_control::client::report_of(&format!("{}-fix", notice.code), &notice.args);
            match catalog.render(&fix) {
                Ok(fix) => format!("warning: {}\n  fix: {fix}", catalog.message(&warning)),
                Err(_) => format!("warning: {}", catalog.message(&warning)),
            }
        })
        .collect()
}

/// Why each of `daemon`'s readiness probes failed, in `catalog`'s words, in
/// the probes' order; empty for a probe that did not fail.
fn probe_whys(daemon: &daemon_proto::v1::Daemon, catalog: &Catalog) -> Vec<String> {
    daemon
        .readiness
        .iter()
        .map(|probe| {
            probe.why.as_ref().map_or_else(String::new, |notice| {
                catalog.message(&run_control::client::report_of(&notice.code, &notice.args))
            })
        })
        .collect()
}

/// How `daemon stop` is asked: the duration given (a span of the one
/// grammar, or `now`) is a drain within it; `--drain` alone, a drain within
/// the daemon's own configured time (`daemon.drain_timeout`, else its
/// hand-over period); otherwise the plain stop.
fn stopping_of(duration: Option<&str>, drain: bool) -> Result<Stopping, Failure> {
    match duration {
        Some(text) => duration_text::parse(text)
            .map(|within| Stopping::Drain(Some(within)))
            .map_err(|cause| {
                Failure::new(
                    StopError::BadDuration {
                        value: text.to_string(),
                        cause: cause.to_string(),
                    },
                    Exit::REFUSED,
                )
            }),
        None if drain => Ok(Stopping::Drain(None)),
        None => Ok(Stopping::Plain),
    }
}

fn output(written: std::io::Result<()>) -> Result<(), Failure> {
    written.map_err(|e| {
        failed(CliError::Output {
            detail: e.to_string(),
        })
    })
}

/// Run the `daemon` noun's verb.
pub(crate) fn run(
    serve: Serve,
    env: &Arc<EnvSnapshot>,
    stamp: &str,
    call: &Call<'_>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let matches = call
        .matches
        .subcommand_matches(NOUN)
        .unwrap_or_else(|| unreachable!("the line named {NOUN}"));
    let verb = DaemonVerb::from_arg_matches(matches)
        .unwrap_or_else(|_| unreachable!("the command line parsed {NOUN}"));
    // `daemon serve` is the daemon composition's, handed in by the binary
    // (`Commands::with_serve`); every other verb is a client.
    if let DaemonVerb::Serve {
        idle_seconds,
        poll_ms,
        hand_over_seconds,
    } = verb
    {
        let pace = Pace {
            idle: Duration::from_secs(idle_seconds),
            poll: Duration::from_millis(poll_ms.max(1)),
            hand_over: Duration::from_secs(hand_over_seconds),
        };
        return serve(env, stamp, pace);
    }
    if let DaemonVerb::Supervise { idle_seconds } = verb {
        return supervise_run::command(env, stamp, idle_seconds);
    }
    let wiring = Wiring::new(Arc::clone(env)).map_err(failed)?;
    match verb {
        DaemonVerb::Serve { .. } | DaemonVerb::Supervise { .. } => {
            unreachable!("run above")
        }
        // Clients of the daemon (slice 2 step 6), answered here when none
        // serves (S14): neither starts one.
        // They look at the daemon and change nothing: no hold is delivered
        // on their way in (H3).
        DaemonVerb::Status => status(&wiring, stamp, speaker, out),
        DaemonVerb::Stop {
            duration,
            even_if_live,
            drain,
        } => {
            let how = stopping_of(duration.as_deref(), drain)?;
            let reach = Reach::new(&wiring, stamp).observing();
            let client = client_reaching(&wiring, reach);
            // Its warnings (a drain's hand-over among them) are heard from
            // the stop's answer, as every call's (OD-55), and said at once.
            let stopped = match how {
                // OD-54 (3): handed over within the time asked, else within
                // the daemon's own.
                Stopping::Drain(within) => block_on(client.drain(within))?,
                Stopping::Plain => block_on(client.stop(even_if_live))?,
            }
            .map_err(called)?;
            // A daemon that holds the store and does not answer is running,
            // never absent: it cannot be asked. A plain stop gives it the
            // grace to answer and then kills its process (owner ruling D14c);
            // a drain, which only asks, names it.
            if stopped.is_none() {
                let files = files_of(&wiring);
                if let Some(silent) = not_serving(&files) {
                    let stalled = StopError::Stalled {
                        pid: silent.pid,
                        endpoint: silent.endpoint.clone(),
                    };
                    if how != Stopping::Plain {
                        return Err(failed(stalled));
                    }
                    match ended_stalled(&files, silent.pid) {
                        stalled::Ended::Killed => {
                            said_list(speaker, out, &Killed(silent))?;
                            return Ok(Exit::OK);
                        }
                        stalled::Ended::Survived => return Err(failed(stalled)),
                        // It answers again: asked to stop as any daemon.
                        stalled::Ended::Recovered => {
                            let stopped = block_on(client.stop(even_if_live))?.map_err(called)?;
                            said_list(speaker, out, &Stopped(stopped, how))?;
                            return Ok(Exit::OK);
                        }
                    }
                }
            }
            if stopped.is_none() && how == Stopping::Plain {
                if let Some(exit) = end_supervision(&files_of(&wiring), out, speaker)? {
                    return Ok(exit);
                }
            }
            said_list(speaker, out, &Stopped(stopped, how))?;
            Ok(Exit::OK)
        }
        DaemonVerb::Ensure => {
            let ensured = ensured(&wiring, env, stamp)?;
            output(say::<EnsuredSchema, _>(speaker, out, &ensured))?;
            Ok(Exit::OK)
        }
        DaemonVerb::Start => {
            let ensured = started_over(&wiring, env, stamp)?;
            output(say::<EnsuredSchema, _>(speaker, out, &ensured))?;
            Ok(Exit::OK)
        }
        DaemonVerb::Resolve => {
            let project = resolve(&wiring, env, stamp)?;
            output(say::<ResolvedSchema, _>(speaker, out, &Resolved(project)))?;
            Ok(Exit::OK)
        }
    }
}

/// What `ensure` answers: where a client connects to the serving daemon.
/// The bearer is never here: the discovery file holds it, and this names
/// the file.
#[derive(Serialize)]
struct Ensured {
    endpoint: String,
    pid: u32,
    version: String,
    home: String,
    /// The `ctxloom.v1.Discovery` file: field 4 is the certificate (DER),
    /// the client's sole trust root; field 5 is the user bearer.
    discovery_file: String,
}

impl Render for Ensured {
    fn json(&self) -> impl Serialize + '_ {
        self
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        writeln!(
            out,
            "serving at {} (pid {}), ctxloom {}",
            self.endpoint, self.pid, self.version
        )?;
        writeln!(
            out,
            "discovery file: {} (certificate: field 4, user bearer: field 5)",
            self.discovery_file
        )
    }
}

/// The daemon made to serve as any client's reach does (the stamp
/// reconciled, one spawned detached when none is live), with the files it
/// advertises in and what they say; the failure is why none serves.
fn started(
    wiring: &Wiring,
    env: &Arc<EnvSnapshot>,
    stamp: &str,
) -> Result<
    (
        ctxloom_compose::daemon::files::DaemonFiles,
        run_ports::Discovery,
    ),
    Failure,
> {
    // The one gate of every verb that starts a daemon (`ensure`, `start`,
    // `resolve`): a client run in a session never starts one.
    if ctxloom_compose::daemon::in_session(env) {
        return Err(Failure::of(LibError::ChildDaemonStartRefused {
            variable: run_ports::SESSION_VARIABLE.to_string(),
        }));
    }
    let files = files_of(wiring);
    reconciled(
        &files,
        serving(wiring, &files)?.as_ref(),
        own_stamp(env, stamp),
        env,
    )?;
    let died = ensure(wiring, env);
    let Some(found) = serving(wiring, &files)? else {
        if let Some(NotServing::GaveUp(gave_up)) = died {
            return Err(failed(gave_up));
        }
        if let Some(NotServing::TimedOut { phase, waited }) = died {
            return Err(failed(LibError::DaemonWaitExpired {
                phase: phase.key().to_string(),
                seconds: waited.as_secs(),
            }));
        }
        let detail = match died {
            Some(NotServing::Died(Died { status, tail })) => format!(
                "no ctxloom daemon could be started: the one started exited ({status}); the end of its log:\n{tail}"
            ),
            _ => "no ctxloom daemon could be started".to_string(),
        };
        return Err(failed(LibError::NoRuntime { detail }));
    };
    Ok((files, found))
}

/// `ensure`: the daemon made to serve as any client's reach does (the stamp
/// reconciled, one spawned detached when none is live), then what the
/// discovery file says.
fn ensured(wiring: &Wiring, env: &Arc<EnvSnapshot>, stamp: &str) -> Result<Ensured, Failure> {
    let (files, found) = started(wiring, env, stamp)?;
    Ok(Ensured {
        endpoint: found.endpoint,
        pid: found.pid,
        version: found.stamp,
        home: found.home,
        discovery_file: files.discovery_path().display().to_string(),
    })
}

/// `start`: [`ensured`], after the give-up record of the daemon's supervisor
/// is cleared (the human's override of it). A record that cannot be removed
/// is why the start does not go on.
fn started_over(wiring: &Wiring, env: &Arc<EnvSnapshot>, stamp: &str) -> Result<Ensured, Failure> {
    files_of(wiring).clear_give_up().map_err(|e| {
        failed(LibError::NoRuntime {
            detail: format!("the give-up record cannot be removed: {e}"),
        })
    })?;
    ensured(wiring, env, stamp)
}

/// `resolve`: this project registered with the daemon, or rechecked
/// (owner, 2026-11-12), the daemon made sure of first (M3 included).
fn resolve(
    wiring: &Wiring,
    env: &Arc<EnvSnapshot>,
    stamp: &str,
) -> Result<daemon_proto::v1::Project, Failure> {
    let (_, found) = started(wiring, env, stamp)?;
    // It answers the project's name, so it names it (owner ruling
    // 2026-11-14): one nothing has named gets its id at its root.
    let request = wiring
        .naming_registration()
        .map_err(|e| {
            let exit = e.exit();
            Failure::new(e, exit)
        })?
        .unwrap_or_default();
    let caller = caller_of(env, daemon_proto::v1::client::Kind::Cli, stamp);
    block_on(daemon_api_client::resolve(
        &hearing_client_of(&found, caller, own_offer(env)),
        request,
    ))?
    .map_err(called)
}

/// What `resolve` answers: the project the daemon named.
struct Resolved(daemon_proto::v1::Project);

#[derive(Serialize)]
struct ResolvedJson<'a> {
    name: &'a str,
    root: &'a str,
    uid: &'a str,
    git_common_dir: &'a str,
    root_commit: &'a str,
}

impl Render for Resolved {
    fn json(&self) -> impl Serialize + '_ {
        let p = &self.0;
        ResolvedJson {
            name: &p.name,
            root: &p.root,
            uid: &p.uid,
            git_common_dir: &p.git_common_dir,
            root_commit: &p.root_commit,
        }
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        writeln!(out, "{} ({})", self.0.name, self.0.root)
    }
}

#[cfg(test)]
#[path = "cli.test.rs"]
mod tests;
