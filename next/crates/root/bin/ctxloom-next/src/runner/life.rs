//! The life of the runner process: `ctxloom-next runner WORKER RUN`, and the same in the person's own process for a terminal.
//!
//! In order: take the worker's lock; connect; end the agent of a run before this one and record that run's end, and tell its
//! worker what was not told; report itself; ask the daemon what to start; begin the run and serve the agent's door; end when the
//! agent has ended and all is reported. NATS or the daemon away: the agent goes on, what is to be reported is kept in the run's
//! store, held and sent again by angzarr by itself, in order and once.
//! Never given up.
//!
//! What the runner never does: open the daemon's store, read a role or a setting, write a login or a key into an event, a log,
//! NATS or an argument list.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_embedded::angzarr_bus::stop;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::catch_up_request::Scope;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::{
    CatchUpBehind, ListDeadLettersRequest,
};
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Cover;
use angzarr_embedded::Payload as _;
use bearer_token::Token;
use file_system::Fs;
use futures::future::BoxFuture;
use host_launcher::HostLauncher;
use process_env::EnvSnapshot;
use run::domain::{RunClient, RunEvent, RunOver, RunRoot};
use runner_app::{ids, say, Desk, Handling, HookSink, Names, RunFacts, RunnerDoor, Wiring};
use runner_wire::wire::{Order, WhatToStart};
use runner_wire::{spoken, AskError, RunnerAsks, ToStart};
use runner_wire_grpc::GrpcAsks;
use worker::domain::WorkerClient;
use worker_bus::{client_options, endpoint_in, os_entropy, KeyFile, Keys as _};
use worker_host::{FileLocks, HostEnding, Places, WorkerHomes};
use worker_ports::{
    AgentBody as _, ConversationAt, DoorAddress, MessageId, Moment, RunId, RunRecords as _,
    RunnerLock as _, WorkerAt, WorkerName,
};
use worker_runner::{settle, ChildEnv, Equipment, Leftovers, RunnerBody, Trouble, TurnAfter};

use super::brought::Brought;
use super::notices::{Listener, Notices};
use super::store::{self, Parts, Shop};
use super::surroundings::HostSurroundings;
use super::upgrade;
use crate::error::{boxed, Failure, NextError};
use crate::program::{self, program_folder};
use crate::seams::Seams;

/// The code of the error that says a run's record cannot be opened.
const RECORD_DAMAGED: &str = coded_diagnostic::code!("run-record-damaged");

/// The code of the error that says an agent of an earlier run runs where ctxloom cannot end it.
/// The number of the ending that a start that did not happen for a change under the judgement is told as (`words.proto`: `ENDING_START_REFUSED`).
const CHANGED_UNDER_JUDGEMENT: i32 = 64;
/// The number of the ending of a start that did not go on for a guard that the program cannot carry (`ENDING_GUARD_LOST`).
const GUARD_LOST_ENDING: i32 = 63;
const OLD_AGENT_RUNS: &str = coded_diagnostic::code!("old-agent-runs");

/// What the process is asked to be.
#[derive(Clone, Debug)]
pub struct Args {
    pub worker: WorkerName,
    pub run: RunId,
    /// A terminal: the person's own process, whose end code is the agent's.
    pub at: WorkerAt,
    /// A one-off request: this process is the runner, on pipes; the run ends at its first turn's end, at an ask that nobody
    /// answered, or at a signal that ends this process, and nothing waits for a usage limit.
    pub one_off: bool,
}

impl Ended {
    /// The run that had nothing to start: it ended at once, with nothing to say.
    fn nothing() -> Ended {
        Ended {
            code: 0,
            over: RunOver {
                ending: words::domain::Ending::Exited,
                code: 0,
                signal: 0,
                detail: String::new(),
            },
            events: Vec::new(),
            unanswered: None,
            signalled: None,
        }
    }

    fn of(
        args: &Args,
        over: RunOver,
        events: Vec<RunEvent>,
        unanswered: Option<String>,
        signalled: Option<i32>,
    ) -> Ended {
        let code = match args.at {
            WorkerAt::Terminal => code_of(&over),
            WorkerAt::Pipes => 0,
        };
        Ended {
            code,
            over,
            events,
            unanswered,
            signalled,
        }
    }
}

/// How a run came to its end, as the process that ran it knows it.
pub struct Ended {
    /// The agent's own code as a shell tells it, for a terminal.
    pub code: u8,
    pub over: RunOver,
    /// Every event of the run.
    pub events: Vec<RunEvent>,
    /// The call of the ask that nobody answered in time, which ended a one-off request.
    pub unanswered: Option<String>,
    /// The signal that ended this process, which ended a one-off request.
    pub signalled: Option<i32>,
}

/// What the process is given by its program.
pub struct Host<'a> {
    pub env: &'a EnvSnapshot,
    pub fs: Arc<dyn Fs>,
    pub places: &'a Places,
    pub seams: &'a Seams,
    /// More for the agent's environment: a test names its stand-in here. Empty in the real program.
    pub agent_env: std::collections::BTreeMap<String, String>,
}

/// How long a call to the run's own App is given.
/// How long a terminal waits, at its end, for the daemon to take the last reports.
const TELL_WITHIN: Duration = Duration::from_secs(10);

/// How long a terminal waits for the lock of the worker's run before it.
const LOCK_WAIT: Duration = Duration::from_secs(15);

const WITHIN: Duration = Duration::from_secs(10);
/// How many times a runner that found its record damaged tries to tell its daemon.
const TELL_TRIES: u32 = 5;
/// How often a runner that waits for its daemon asks again, if it heard no notice meanwhile. [inferred]
const ASK_AGAIN: Duration = Duration::from_secs(2);
/// What a stop gives the agent to go before it is ended by force. [inferred] The setting of the stop (10 seconds), as the
/// design has it; the body gives half of it to the program's own end.
const GRACE: Duration = Duration::from_secs(10);
/// What an agent of a run before this one is given to go.
const LEFTOVER_GRACE: Duration = Duration::from_secs(10);

fn failed(what: &str, e: impl std::fmt::Display) -> Failure {
    boxed(NextError::RunnerFailed {
        why: format!("{what}: {e}"),
    })
}

fn cover(root: &angzarr_embedded::v1::Uuid) -> Cover {
    Cover {
        aggregate: "run".to_owned(),
        root: Some(root.clone()),
        edition: None,
    }
}

/// Every event of the run's stream, in order. A record that cannot be read counts as one with no events: for a loop that only looks
/// at the record of the run it writes (the check at the start has seen the file whole), not for settling an earlier run
/// ([`try_events`]).
pub(super) async fn events(app: &Shop, run: &RunId) -> Vec<RunEvent> {
    try_events(app, run).await.unwrap_or_default()
}

/// Every event of the run's stream, in order, or why it could not be read: a record that cannot be read is not a record with no
/// events, whose agent would be ended and whose end would be recorded as lost.
pub(super) async fn try_events(app: &Shop, run: &RunId) -> Result<Vec<RunEvent>, Failure> {
    let pages = app
        .events(&cover(&ids::run_uuid(run)))
        .await
        .map_err(|e| failed("the record of the run", e))?;
    Ok(pages
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| RunEvent::from_any(any).ok())
        .collect())
}

fn ended(events: &[RunEvent]) -> Option<RunOver> {
    events.iter().find_map(|e| match e {
        RunEvent::RunOver(over) => Some(over.clone()),
        _ => None,
    })
}

/// The end code of the program: the agent's own, as a shell tells it.
fn code_of(over: &RunOver) -> u8 {
    // An end for an upgrade is ctxloom's own, told to the person: the agent's code (it was ended) says nothing of failure.
    if over.ending == words::domain::Ending::Upgrade {
        return 0;
    }
    let code = match over.signal {
        0 => over.code,
        signal => 128 + signal,
    };
    u8::try_from(code).unwrap_or(1)
}

async fn connect(host: &Host<'_>) -> Result<async_nats::Client, Failure> {
    let dir = host.places.bus_dir();
    let url = endpoint_in(&*host.fs, &dir).ok_or_else(|| {
        failed(
            "the bus",
            "no address is recorded: the bus has not been started",
        )
    })?;
    let key: Token = KeyFile::new(Arc::clone(&host.fs), &host.places.bus_key())
        .shared()
        .map_err(boxed)?;
    // Connects in the background and goes on trying: a bus that is away is not the end of the runner.
    client_options(&key)
        .connect(&url)
        .await
        .map_err(|e| failed("the bus", e))
}

/// Waits for the daemon's notice, or [`ASK_AGAIN`], whichever comes first: the next try is made then.
async fn until_daemon(hearing: &mut Listener) {
    let _ = tokio::time::timeout(ASK_AGAIN, hearing.next()).await;
}

/// What the worker wants started, asked until it is answered: a daemon that is away is waited for, and nothing is given up.
async fn ask_what_to_start(
    asks: &dyn RunnerAsks,
    hearing: &mut Listener,
    run: &RunId,
) -> Result<ToStart, Failure> {
    loop {
        match asks
            .what_to_start(WhatToStart {
                run: run.to_string(),
            })
            .await
        {
            Ok(answer) => return Ok(answer),
            Err(AskError::Refused(refusal)) if !refusal.may_pass() => {
                return Err(failed("what to start", say(&refusal)))
            }
            Err(_) => until_daemon(hearing).await,
        }
    }
}

/// How many times the daemon is asked again when the files changed after its judgement: a file that an editor is writing is whole a moment
/// later, and then the judgement is made again on what stands.
const JUDGED_AGAIN: usize = 3;

/// What the daemon says to start, and the files say the same of what can run or forbid.
pub(super) enum Asked {
    Nothing,
    Order(Box<runner_wire::wire::Order>),
    /// The files differed from the judgement every time it was asked: each difference of the last.
    Changed(Vec<String>),
}

/// What to start, as the daemon judged it, and as the files still are. `differences` says what in the files is other than the order says
/// (none: nothing). On a difference nothing is launched and the daemon is asked anew, up to [`JUDGED_AGAIN`] times; then it is said.
async fn ask_judged(
    asks: &dyn RunnerAsks,
    hearing: &mut Listener,
    run: &RunId,
    differences: &dyn Fn(&runner_wire::wire::Order) -> Option<Vec<String>>,
) -> Result<Asked, Failure> {
    let mut last = Vec::new();
    for _ in 0..=JUDGED_AGAIN {
        let ToStart::Order(order) = ask_what_to_start(asks, hearing, run).await? else {
            return Ok(Asked::Nothing);
        };
        match differences(&order) {
            None => return Ok(Asked::Order(Box::new(order))),
            Some(changes) => last = changes,
        }
    }
    Ok(Asked::Changed(last))
}

/// The components of this process that look behind at a start: every one of the runner's, read from its generated descriptors. The
/// asker is left out on purpose: its waiting call is dead with its process, and what it had not asked is asked by nobody again.
fn components() -> impl Iterator<Item = &'static str> {
    runner_app::descriptors::DESCRIPTORS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| *name != "reactor-asker")
}

/// What was recorded and not yet handled when the process before this one died is this process's: at a start every component of
/// its own looks behind.
async fn catch_up(app: &Shop) {
    for component in components() {
        let behind = Scope::Behind(CatchUpBehind { aggregate: None });
        if let Ok(mut done) = app.catch_up(&(), component, behind).await {
            while done.next().await.is_some() {}
        }
    }
}

/// Reports are through when what was recorded is handled and no dead letter is left. A report that waits for a daemon that is away is
/// held by angzarr and sent by itself when the daemon is back; a dead letter (a report that the daemon was given and failed on) is
/// final until angzarr is asked again, so it is no wait: the report is not through, and the store keeps it. Past `bound` (none: for
/// ever) it gives up and says so: false.
async fn reported(app: &Shop, bound: Option<Duration>) -> bool {
    // Nothing is quiet while a report waits for a daemon that is away: a bound that is set ends the wait for it (a person's terminal
    // and a one-off request do not wait for ever for a daemon that is away).
    match bound {
        Some(bound) => {
            if tokio::time::timeout(bound, app.quiet()).await.is_err() {
                return false;
            }
        }
        None => app.quiet().await,
    }
    app.dead_letters(&(), &ListDeadLettersRequest::default())
        .await
        .map_or(0, |l| l.dead_letters.len())
        == 0
}

/// The stores of runs before this one that still have reports to send, by run id.
fn earlier_runs(host: &Host<'_>, args: &Args) -> Result<Vec<RunId>, Failure> {
    let dir = host.places.runs_dir(&args.worker).map_err(boxed)?;
    let entries = host.fs.read_dir(&dir).unwrap_or_default();
    let mut runs = BTreeSet::new();
    for entry in entries {
        let name = entry.name.to_string_lossy().into_owned();
        let Some(run) = name.strip_suffix(".db") else {
            continue;
        };
        if run == args.run.as_str() {
            continue;
        }
        let marked = host.places.run_reported(&args.worker, run).map_err(boxed)?;
        if !host.fs.exists(&marked).unwrap_or(false) {
            runs.insert(RunId::from(run));
        }
    }
    Ok(runs.into_iter().collect())
}

/// The number a run's id ends with, which says which came after which.
fn number_of(run: &str) -> u64 {
    run.rsplit_once('.')
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(0)
}

/// The record of the run just before this one is read before anything else is done: a record that cannot be opened keeps the worker
/// from starting (the person has it set aside), also when its run was long over and reported, since it may be all that says what
/// an agent was given. Only the latest is looked at; a run that was not reported is opened whole by [`settle_earlier`].
/// [inferred] A record of an older run that is damaged does not stop the worker.
async fn check_latest(host: &Host<'_>, args: &Args) -> Result<(), Failure> {
    let dir = host.places.runs_dir(&args.worker).map_err(boxed)?;
    let latest = host
        .fs
        .read_dir(&dir)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| {
            e.name
                .to_string_lossy()
                .strip_suffix(".db")
                .map(str::to_owned)
        })
        .filter(|run| run != args.run.as_str())
        .max_by_key(|run| number_of(run));
    let Some(latest) = latest else { return Ok(()) };
    let file = host
        .places
        .run_store(&args.worker, &latest)
        .map_err(boxed)?;
    store::check(&*host.fs, &args.worker, &file).await
}

/// What the person is to read of a record that cannot be opened is told to the worker, which records the run's end, so that the
/// inbox has it also when the runner is nobody's terminal. A few tries: a daemon that is away is not waited for for ever, since the
/// runner ends with the failure on its own standard error either way.
async fn tell_damaged(
    asks: &dyn RunnerAsks,
    hearing: &mut Listener,
    args: &Args,
    failure: &Failure,
) {
    use std::collections::BTreeMap;
    let said: BTreeMap<String, String> = failure
        .args()
        .into_iter()
        .filter_map(|(name, value)| match value {
            coded_diagnostic::Arg::Str(text) => Some((name.to_owned(), text)),
            _ => None,
        })
        .collect();
    let (ending, place, problem) = match failure.code() {
        OLD_AGENT_RUNS => (
            62,
            said.get("place").cloned().unwrap_or_default(),
            said.get("why").cloned().unwrap_or_default(),
        ),
        _ => (
            60,
            said.get("file").cloned().unwrap_or_default(),
            said.get("problem").cloned().unwrap_or_default(),
        ),
    };
    let ask = runner_wire::wire::RecordDamaged {
        run: args.run.to_string(),
        file: place,
        problem,
        ending,
    };
    for _ in 0..TELL_TRIES {
        match asks
            .record_damaged(format!("record-damaged-{}", args.run), ask.clone())
            .await
        {
            Ok(_) | Err(AskError::Refused(_)) => return,
            Err(_) => until_daemon(hearing).await,
        }
    }
}

/// The order for this run, as the daemon judged it and the files still are: none where the daemon says that there is nothing to start. A
/// start whose files changed under the judgement every time is told to the person and fails.
async fn ordered(
    host: &Host<'_>,
    args: &Args,
    asks: &dyn RunnerAsks,
    hearing: &mut Listener,
) -> Result<Option<Order>, Failure> {
    match ask_judged(asks, hearing, &args.run, &|order| differences(host, order)).await? {
        Asked::Order(order) => Ok(Some(*order)),
        Asked::Nothing => Ok(None),
        Asked::Changed(changes) => {
            tell_changed(asks, hearing, args, &changes).await;
            Err(failed(
                "what the role brings",
                format!(
                    "the files changed after the daemon judged them, each time it was asked again: {}",
                    changes.join("; ")
                ),
            ))
        }
    }
}

/// Asks the companions of the run, and amends the order with what they brought. A guard of a companion that the program cannot carry ends
/// the start as any lost guard does: the inbox says it.
async fn asked_companions(
    host: &Host<'_>,
    args: &Args,
    asks: &dyn RunnerAsks,
    hearing: &mut Listener,
    order: &mut Order,
) -> Result<super::asked::Held, Failure> {
    match super::asked::start(host, order).await {
        Ok(held) => Ok(held),
        Err(failure) => {
            if let Some(problem) = super::asked::guard_lost(&failure) {
                tell_ending(asks, hearing, args, GUARD_LOST_ENDING, &problem).await;
            }
            Err(failure)
        }
    }
}

/// What in the files is other than the order says, for what can run or forbid; none where it is the same, or where the library cannot be
/// read now (the launch says that, and is tried again).
fn differences(host: &Host<'_>, order: &runner_wire::wire::Order) -> Option<Vec<String>> {
    // Before the companions are asked: the order is compared with the library as the daemon read it, and what the companions bring is the
    // runner's own addition, which the daemon never judged.
    let held = super::asked::Held {
        leave_out: super::asked::leave_out_of(host, order),
        ..super::asked::Held::default()
    };
    match brought_of(host, order, &held)?.check()? {
        super::brought::Check::Same => None,
        super::brought::Check::Changed(changes) => Some(changes),
    }
}

/// What the person is to read of a start that did not happen because the files changed under the judgement.
async fn tell_changed(
    asks: &dyn RunnerAsks,
    hearing: &mut Listener,
    args: &Args,
    changes: &[String],
) {
    tell_ending(
        asks,
        hearing,
        args,
        CHANGED_UNDER_JUDGEMENT,
        &changes.join("; "),
    )
    .await;
}

/// Tells the worker that the run never began, as the ending number says (`words.proto`), with what the person is to read of why.
async fn tell_ending(
    asks: &dyn RunnerAsks,
    hearing: &mut Listener,
    args: &Args,
    ending: i32,
    problem: &str,
) {
    let ask = runner_wire::wire::RecordDamaged {
        run: args.run.to_string(),
        file: String::new(),
        problem: problem.to_owned(),
        ending,
    };
    for _ in 0..TELL_TRIES {
        match asks
            .record_damaged(format!("changed-{}", args.run), ask.clone())
            .await
        {
            Ok(_) | Err(AskError::Refused(_)) => return,
            Err(_) => until_daemon(hearing).await,
        }
    }
}

pub(super) fn leftovers(host: &Host<'_>) -> Leftovers {
    Leftovers::new(
        program::chosen().running(Arc::clone(&host.fs)),
        host.seams.ending(Arc::new(HostEnding::with_moments(
            Arc::clone(&host.fs),
            Arc::clone(&host.seams.moments),
        ))),
    )
}

/// Writes the mark that a run's store has nothing left to tell, when `told` says that all of it was told; not otherwise. Whether it was
/// marked.
fn mark_when(told: bool, write: impl FnOnce() -> Result<(), Failure>) -> Result<bool, Failure> {
    match told {
        true => write().map(|()| true),
        false => Ok(false),
    }
}

/// The run before this one: its agent is ended, its end is recorded if it has none, and its worker is told what was not told.
async fn settle_earlier(
    host: &Host<'_>,
    args: &Args,
    nats: &async_nats::Client,
    names: &Arc<Names>,
) -> Result<(), Failure> {
    for earlier in earlier_runs(host, args)? {
        let file = host
            .places
            .run_store(&args.worker, earlier.as_str())
            .map_err(boxed)?;
        names.add(args.worker.clone(), earlier.clone());
        let parts = Parts {
            held_retry: store::held_retry(),
            reports: reports_of(host, args),
            names: Arc::clone(names),
            handling: None,
            alert: store::stderr_alert(),
        };
        let app = store::open(&args.worker, &file, &parts).await?;
        let (fire, stopped) = stop();
        let receiving = store::receive(
            nats,
            &app,
            &cover(&ids::run_uuid(&earlier)),
            stopped,
            Arc::new(|| {}),
        )
        .await?;
        if ended(&try_events(&app, &earlier).await?).is_none() {
            // Its agent may still run: it is ended, with all it started, before anything else is done for this worker.
            let home = host.places.worker_home(&args.worker).map_err(boxed)?;
            let done = leftovers(host).end_all(&home, LEFTOVER_GRACE);
            done.map_err(|e| match e {
                // Where it runs is told as the host knows it: its number, here. It is waited for, and no other agent is started.
                worker_runner::Leftover::CannotEnd(cannot) => boxed(NextError::OldAgentRuns {
                    worker: args.worker.to_string(),
                    place: format!("process {} on this machine", cannot.pid),
                    why: cannot.ext_err_txt,
                }),
                other => failed("the agent of the run before", other),
            })?;
            let facts = RunFacts::new(RunClient::new(Arc::clone(&app)), ids::run_uuid(&earlier));
            facts
                .lost(String::new())
                .await
                .map_err(|e| failed("the end of the run before", e))?;
        }
        catch_up(&app).await;
        // Marked only when all of it was told: a dead letter that is left is for the next run to open this store for again.
        let told = reported(&app, None).await;
        mark_when(told, || {
            let marked = host
                .places
                .run_reported(&args.worker, earlier.as_str())
                .map_err(boxed)?;
            host.places
                .write_private(&*host.fs, &marked, b"")
                .map_err(boxed)
        })?;
        fire.fire();
        let _ = receiving.await;
        app.shutdown(WITHIN).await;
    }
    Ok(())
}

/// What stands before this run: its record, and the runs before it. A record that cannot be opened is told to the worker, which
/// records the run's end for its person to read; the failure then ends this process, which says it on its own output.
async fn settle_first(
    host: &Host<'_>,
    args: &Args,
    nats: &async_nats::Client,
    names: &Arc<Names>,
    hearing: &mut Listener,
    asks: &dyn RunnerAsks,
) -> Result<(), Failure> {
    let settled = match check_latest(host, args).await {
        Ok(()) => settle_earlier(host, args, nats, names).await,
        Err(failure) => Err(failure),
    };
    if let Err(failure) = &settled {
        if matches!(failure.code(), RECORD_DAMAGED | OLD_AGENT_RUNS) {
            tell_damaged(asks, hearing, args, failure).await;
        }
    }
    settled
}

/// The agent's own and the body's troubles that the record refused, told again: a run's end that was refused is sent again, so
/// that it is recorded once it can be. A thread of its own, since the body's wait is a condition variable's. An end that the record
/// cannot take (a disk with no room) is told to the worker another way, once, so that nothing waits for a record that cannot be
/// made: the record follows when it can.
fn mend(
    body: Arc<RunnerBody>,
    facts: Arc<RunFacts>,
    done: Arc<AtomicBool>,
    asks: Arc<dyn RunnerAsks>,
    run: RunId,
) -> std::thread::JoinHandle<()> {
    let runtime = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut told_worker = false;
        while !done.load(Ordering::SeqCst) {
            for trouble in body.await_trouble_until(Duration::from_secs(1), &done) {
                match trouble {
                    // A piece that the record refused is not told again: it would come after the pieces that followed it, out of order,
                    // and the turn's end holds the whole text.
                    Trouble::Record {
                        seen: worker_ports::Seen::Wrote { .. },
                        ..
                    } => {}
                    Trouble::Record { seen, .. } => {
                        let _ =
                            runtime.block_on(worker_ports::RunRecord::tell(facts.as_ref(), seen));
                        if let (false, Some((ending, code, signal))) =
                            (told_worker, facts.unrecorded_end())
                        {
                            let ask = runner_wire::wire::RunEndedUnrecorded {
                                run: run.to_string(),
                                ending,
                                code,
                                signal,
                            };
                            let call = format!("unrecorded-{run}");
                            told_worker = runtime
                                .block_on(asks.run_ended_unrecorded(call, ask))
                                .is_ok();
                        }
                    }
                    Trouble::CannotEnd(e) => eprintln!("runner: {e}"),
                }
            }
        }
    })
}

fn order_parts(
    order: Order,
) -> Result<
    (
        words::domain::Loadout,
        String,
        Vec<words::domain::Text>,
        Vec<String>,
    ),
    Failure,
> {
    let loadout = order
        .loadout
        .ok_or_else(|| failed("the order", "it holds no loadout"))?;
    let loadout = words::domain::Loadout::try_from(loadout)
        .map_err(|e| failed("the order's loadout", format!("{e:?}")))?;
    let texts = order
        .texts
        .into_iter()
        .map(|t| {
            words::domain::Text::try_from(t)
                .map_err(|e| failed("the order's text", format!("{e:?}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((loadout, order.resume, texts, order.cut))
}

/// Says to the worker that this runner lives, until the worker has it. Nothing is given up.
async fn report_itself(app: &Arc<Shop>, args: &Args, host: &Host<'_>, hearing: &mut Listener) {
    loop {
        let sent = WorkerClient::new(Arc::clone(app))
            .record_runner_connected(worker::domain::WorkerRoot::of(ids::worker_root(
                &args.worker,
            )))
            .run(args.run.to_string())
            .protocol(spoken())
            .pid(std::process::id())
            // The moment that the run has lived since, which people see: by ctxloom's clock, the one a scenario moves.
            .at(angzarr_embedded::Timestamp::UNIX_EPOCH
                .checked_add(host.seams.clock.now().since_epoch())
                .unwrap_or(angzarr_embedded::Timestamp::UNIX_EPOCH))
            .send(&format!("runner-connected-{}", args.run), WITHIN)
            .await;
        match sent {
            Ok(_) => return,
            Err(_) => until_daemon(hearing).await,
        }
    }
}

/// The first of `kinds` that this process is sent, as its number: waited for by the returned future, which is asked for before the signals
/// can come. The one place that listens, for a person's own worker, for the old one-off request and for the new.
pub(super) fn signal_heard(
    kinds: &[tokio::signal::unix::SignalKind],
) -> Result<futures::future::BoxFuture<'static, Option<i32>>, Failure> {
    let mut streams = Vec::new();
    for kind in kinds {
        streams.push((
            kind.as_raw_value(),
            tokio::signal::unix::signal(*kind).map_err(|e| failed("the signals", e))?,
        ));
    }
    Ok(Box::pin(async move {
        futures::future::select_all(streams.iter_mut().map(|(number, stream)| {
            let number = *number;
            Box::pin(async move { stream.recv().await.map(|()| number) })
        }))
        .await
        .0
    }))
}

/// The terminal of a worker that a person types into is gone: nobody could see its agent or write to it any more, so it is stopped.
/// The worker stays, and can be resumed.
///
/// A one-off request is ended by Ctrl-C and a terminate as well, and says which signal it was (`signalled`): its program ends
/// with the run, and its code is the signal's.
fn stop_on_hangup(
    body: &Arc<RunnerBody>,
    app: &Arc<Shop>,
    facts: &Arc<RunFacts>,
    run: &RunId,
    one_off: bool,
    signalled: &Arc<std::sync::Mutex<Option<i32>>>,
) -> Result<(), Failure> {
    let kinds: &[tokio::signal::unix::SignalKind] = if one_off {
        &[
            tokio::signal::unix::SignalKind::hangup(),
            tokio::signal::unix::SignalKind::interrupt(),
            tokio::signal::unix::SignalKind::terminate(),
        ]
    } else {
        &[tokio::signal::unix::SignalKind::hangup()]
    };
    let heard = signal_heard(kinds)?;
    let (body, app, facts, run) = (
        Arc::clone(body),
        Arc::clone(app),
        Arc::clone(facts),
        run.clone(),
    );
    let signalled = Arc::clone(signalled);
    drop(tokio::spawn(async move {
        let Some(number) = heard.await else {
            return;
        };
        if one_off {
            *signalled
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(number);
        }
        // At once, before anything is awaited: the agent hangs on the same terminal and its exit may be told before the stop is
        // recorded; from here on an exit that comes is the stop's.
        facts.hung_up();
        // The run has the stop first (review 6): the closed terminal is a cut on purpose, and the run's end says "stopped", not a
        // crash of the agent that the hang-up killed. The run's own stopper then ends the agent; if the stop cannot be recorded, the
        // agent is ended all the same.
        let recorded = RunClient::new(Arc::clone(&app))
            .stop_run(RunRoot::of(ids::run_uuid(&run)))
            .send(ids::command_id(&run, "hangup"), WITHIN)
            .await;
        if recorded.is_err() {
            let _ = tokio::task::spawn_blocking(move || body.stop(GRACE)).await;
        }
    }));
    Ok(())
}

/// The hooks of the agent, as the body hears them: read by Claude's adapter into what the agent's stream would say.
struct BodyHooks(Arc<RunnerBody>, Arc<Guidance>, Arc<GuidanceRecord>);

/// Where what hooks give of the guidance is recorded, before it is given: the run's own stream (rule 6 of the architecture: what
/// reaches a model is a recorded fact, and a run that follows reads it, never gives it again).
struct GuidanceRecord {
    app: Arc<Shop>,
    run: RunId,
    runtime: tokio::runtime::Handle,
    count: std::sync::atomic::AtomicU64,
}

impl GuidanceRecord {
    fn of(app: &Arc<Shop>, run: &RunId) -> GuidanceRecord {
        GuidanceRecord {
            app: Arc::clone(app),
            run: run.clone(),
            runtime: tokio::runtime::Handle::current(),
            count: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// Records what the conversation holds from hooks now. A record that is refused does not keep the text from the agent: it is given
    /// all the same (and given again by a later run of the conversation, which is the harm that the record is there to prevent).
    fn held(&self, held: Vec<String>) {
        let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        let app = Arc::clone(&self.app);
        let run = self.run.clone();
        let _ = self.runtime.block_on(async move {
            RunClient::new(app)
                .record_guidance_given(RunRoot::of(ids::run_uuid(&run)))
                .held(held)
                .send(&format!("guidance-{n}"), WITHIN)
                .await
        });
    }
}

/// What the role loads, as the agent has it: the text it was launched with, and what the library says now.
/// [inferred] The runner reads the role's files itself (the daemon's own reader, in the same data folder), so that it needs no call of
/// the daemon to know what changed.
struct Guidance {
    config: crate::real::FileConfig,
    role: String,
    /// The folder whose library the role is read from.
    folder: std::path::PathBuf,
    /// The name each fragment (by its reference) has in the block the agent was given: kept, so that a block given again after a
    /// correction has the name it had, also where its short name has stopped being unique since.
    names: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    state: std::sync::Mutex<super::guidance::Had>,
    /// A compaction began and what hooks gave is not in the conversation any more: a child's home registers no `SessionStart` (it fires
    /// at every process of `claude -p`), so its next prompt's hook gives it again.
    compacted: std::sync::atomic::AtomicBool,
}

impl Guidance {
    fn new(
        config: crate::real::FileConfig,
        role: &str,
        folder: &str,
        names: std::collections::BTreeMap<String, String>,
        launched: Vec<String>,
    ) -> Guidance {
        Guidance {
            config,
            role: role.to_owned(),
            folder: folder.into(),
            names: std::sync::Mutex::new(names),
            state: std::sync::Mutex::new(super::guidance::Had::launched_with(launched)),
            compacted: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// What one hook gives now: see [`super::guidance::Had::give`]. Claude Code takes at most [`HOOK_LIMIT`] characters from one hook.
    /// With it, what the conversation holds from hooks afterwards, when that is not what it held before: to be recorded first.
    fn due(&self, lost: bool) -> (Option<String>, Option<Vec<String>>) {
        let kept = self
            .names
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(items) = self.config.guidance_items(&self.role, &self.folder, &kept) else {
            return (None, None);
        };
        // What is given now has its names, and a fragment that is new takes the name it was given by the items above.
        self.names
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(
                items
                    .iter()
                    .filter(|i| !i.reference.is_empty())
                    .map(|i| (i.reference.clone(), i.name.clone())),
            );
        let now: Vec<String> = items.into_iter().map(|i| i.block).collect();
        let mut had = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = had.held_digests();
        let text = had.give(&now, lost, super::guidance::HOOK_LIMIT);
        let after = had.held_digests();
        (text, (after != before).then_some(after))
    }

    /// What an earlier run of the conversation recorded as given by hooks (by digest) is held, for the items that the library still has.
    fn after_earlier_runs(&self, now: &[String], recorded: &[String]) {
        let mut had = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let current = std::mem::take(&mut *had);
        *had = current.after_earlier_runs(now, recorded);
    }
}

/// The name each fragment of the library has in the block the agent was given at its start: `given` are those names, as the opening
/// recorded them, and a fragment's is the one that is its short name or its full reference.
fn names_given(
    fresh: &[loadout::Block],
    given: &[String],
) -> std::collections::BTreeMap<String, String> {
    fresh
        .iter()
        .filter(|i| !i.reference.is_empty())
        .filter_map(|i| {
            let short = loadout::short_name(&i.reference);
            given
                .iter()
                .find(|name| **name == short || **name == i.reference)
                .map(|name| (i.reference.clone(), name.clone()))
        })
        .collect()
}

/// What the agent of this order was given, to compare with what the library says later.
async fn guidance_of(
    host: &Host<'_>,
    args: &Args,
    order: &Order,
    held: &super::asked::Held,
) -> Arc<Guidance> {
    let config = crate::real::FileConfig::new(Arc::clone(&host.fs), host.places.root().to_owned())
        .with_companions(Arc::clone(&held.asked))
        .with_libraries(crate::real::libraries_of(
            &host.fs,
            &process_env::EnvSnapshot::from_process(),
            // The place the daemon read the home layer from, as the opening recorded it.
            order
                .loadout
                .as_ref()
                .map_or("", |l| l.library_home.as_str()),
        ));
    let role = order.loadout.as_ref().map_or("", |l| l.role.as_str());
    // The library of the folder it was read from at the opening; a worker opened before that was recorded reads that of its own.
    let library_folder = order.loadout.as_ref().map_or("", |l| {
        if l.library_folder.is_empty() {
            l.folder.as_str()
        } else {
            l.library_folder.as_str()
        }
    });
    // The names the agent was given at its start, by fragment: a fragment keeps its name.
    let given: Vec<String> = order
        .loadout
        .as_ref()
        .map_or_else(Vec::new, |l| l.fragments.clone());
    let fresh = config
        .guidance_items(
            role,
            std::path::Path::new(library_folder),
            &Default::default(),
        )
        .unwrap_or_default();
    let names = names_given(&fresh, &given);
    let items: Vec<String> = config
        .guidance_items(role, std::path::Path::new(library_folder), &names)
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.block)
        .collect();
    // The conversation that is resumed is the one that `begin` resumes: when its file is not there (nothing was ever written to it) the
    // run begins a new one, and is given the guidance whole.
    let folder = order.loadout.as_ref().map_or("", |l| l.folder.as_str());
    let resume =
        match order.resume.is_empty() || !conversation_there(host, args, folder, &order.resume) {
            true => String::new(),
            false => order.resume.clone(),
        };
    // A conversation that is resumed has the text it began with, whatever the library says now: what is in its own file is what it holds.
    let launched = match (resume.is_empty(), host.places.worker_home(&args.worker)) {
        (true, _) => items.clone(),
        (false, Ok(home)) => program::chosen()
            .system_prompt_of(
                &*host.fs,
                &home,
                &program_folder(folder).display().to_string(),
                &resume,
            )
            .map(|prompt| super::guidance::held_in(&prompt, &items))
            .unwrap_or_default(),
        (false, Err(_)) => Vec::new(),
    };
    // What hooks gave in the runs before of this conversation, as they recorded it: it is not given again, once for each change.
    let recorded = match resume.is_empty() {
        true => Vec::new(),
        false => earlier_guidance(host, args, &resume).await,
    };
    let guidance = Guidance::new(config, role, library_folder, names, launched);
    guidance.after_earlier_runs(&items, &recorded);
    Arc::new(guidance)
}

/// What one earlier run's record says of the guidance of the conversation `target`.
#[derive(Debug, PartialEq)]
enum GuidanceStep {
    /// The run did not hold that conversation.
    NotOfIt,
    /// What hooks gave, by digest, as the run left it.
    Held(Vec<String>),
    /// The run recorded nothing: it held what the conversation it began from held.
    From(String),
    /// The run recorded nothing and began a conversation of its own: nothing was given by hooks.
    Nothing,
}

fn guidance_step(events: &[RunEvent], target: &str) -> GuidanceStep {
    let holds = events
        .iter()
        .any(|e| matches!(e, RunEvent::AgentStarted(started) if started.conversation == target));
    if !holds {
        return GuidanceStep::NotOfIt;
    }
    let held = events.iter().rev().find_map(|e| match e {
        RunEvent::GuidanceGiven(given) => Some(given.held.clone()),
        _ => None,
    });
    if let Some(held) = held {
        return GuidanceStep::Held(held);
    }
    events
        .iter()
        .find_map(|e| match e {
            RunEvent::RunBegun(begun) if !begun.resume.is_empty() => Some(begun.resume.clone()),
            _ => None,
        })
        .map_or(GuidanceStep::Nothing, GuidanceStep::From)
}

/// What hooks gave of the guidance in the conversation `conversation` and its runs, by digest, as the last run that recorded it left it:
/// the runs of the worker from the newest, the one whose agent held that conversation first; one that recorded nothing is as the run
/// before it in the conversation was (the conversation it began from).
async fn earlier_guidance(host: &Host<'_>, args: &Args, conversation: &str) -> Vec<String> {
    let Ok(dir) = host.places.runs_dir(&args.worker) else {
        return Vec::new();
    };
    let mut runs: Vec<String> = host
        .fs
        .read_dir(&dir)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| {
            e.name
                .to_string_lossy()
                .strip_suffix(".db")
                .map(str::to_owned)
        })
        .filter(|run| number_of(run) < number_of(args.run.as_str()))
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(number_of(run)));
    let places = host.places.clone();
    let records = run_records::FileRunRecords::new(Box::new(move |worker, run| {
        places.run_store(worker, run).ok()
    }));
    let mut target = conversation.to_owned();
    for run in runs {
        // The runners of the runs before this one are gone: this process is the one that lives.
        let Ok(worker_ports::Record::Pages(pages)) = records
            .pages(&args.worker, &run, worker_ports::Runner::Gone)
            .await
        else {
            continue;
        };
        match guidance_step(&daemon_app::recorded::events_of(&pages), &target) {
            GuidanceStep::NotOfIt => {}
            GuidanceStep::Held(held) => return held,
            GuidanceStep::From(from) => target = from,
            GuidanceStep::Nothing => return Vec::new(),
        }
    }
    Vec::new()
}

impl HookSink for BodyHooks {
    fn heard(&self, event: String, payload: Vec<u8>) -> BoxFuture<'static, Vec<u8>> {
        let (body, guidance, record) = (
            Arc::clone(&self.0),
            Arc::clone(&self.1),
            Arc::clone(&self.2),
        );
        Box::pin(async move {
            // The body tells the record from the thread it is on, which waits: not a thread of the runtime's.
            tokio::task::spawn_blocking(move || {
                let payload = String::from_utf8_lossy(&payload);
                let heard = program::chosen().hear(&event, &payload, &runner_app::ids_in);
                // A new conversation begins empty: what the library says now is given into it, if it differs from what the agent has.
                if event == "PreCompact" || event == "PostCompact" {
                    guidance.compacted.store(true, Ordering::SeqCst);
                }
                let cleared = heard.context_lost;
                if let Some(seen) = heard.seen {
                    body.observe(seen);
                }
                // The mark of a compaction is taken by the first hook that can give something, whichever it is.
                let gives = cleared || event == "UserPromptSubmit" || event == "PostToolUse";
                let lost = gives && (guidance.compacted.swap(false, Ordering::SeqCst) || cleared);
                match gives {
                    true => {
                        let (text, held) = guidance.due(lost);
                        // Recorded before it is given, and when a clear or a compaction took what hooks had given.
                        if let Some(held) = held {
                            record.held(held);
                        }
                        text.map(|text| program::chosen().hook_answer(&event, &text))
                            .unwrap_or_default()
                    }
                    false => Vec::new(),
                }
            })
            .await
            .unwrap_or_default()
        })
    }
}

/// The hooks of this run: what they report to the body, and the guidance that they give, as the conversation has it.
async fn body_hooks(
    host: &Host<'_>,
    args: &Args,
    order: &Order,
    body: &Arc<RunnerBody>,
    app: &Arc<Shop>,
    held: &super::asked::Held,
) -> Arc<BodyHooks> {
    let guidance = guidance_of(host, args, order, held).await;
    let record = Arc::new(GuidanceRecord::of(app, &args.run));
    Arc::new(BodyHooks(Arc::clone(body), guidance, record))
}

/// The program's adapter, its hooks and its tools calling this very program by its path: the name `ctxloom` is the installed one's, or
/// none, and the agent finds the program that runs it wherever its PATH goes.
fn adapter_here(host: &Host<'_>) -> program::Adapter {
    program::chosen().adapter(
        std::env::current_exe().ok().as_deref(),
        host.env,
        host.fs.as_ref(),
    )
}

/// What the role brings besides its guidance, made from the library's files by this process at the launch: nothing of it, and no secret
/// that a server's entry holds, travels with the order or stands in an event.
fn brought_of(host: &Host<'_>, order: &Order, held: &super::asked::Held) -> Option<Brought> {
    order.loadout.as_ref().map(|loadout| {
        Brought::of(
            crate::real::libraries_of(&host.fs, host.env, &loadout.library_home),
            loadout,
        )
        .with(held.clone())
    })
}

/// What is brought, in the cell that the surroundings read it from at the launch: this one is filled already.
fn brought_cell(brought: Brought) -> Arc<std::sync::OnceLock<Brought>> {
    Arc::new(std::sync::OnceLock::from(brought))
}

/// The body of this run's agent, on what the host has: Claude's adapter, the real launcher and ending, the door's record.
pub(super) fn make_body(
    host: &Host<'_>,
    at: WorkerAt,
    one_off: bool,
    record: Arc<dyn worker_ports::RunRecord>,
    door: &Arc<door_grpc::RunningDoor>,
    brought: Option<Arc<std::sync::OnceLock<Brought>>>,
) -> Arc<RunnerBody> {
    let user_home = host.env.home().map_or_else(PathBuf::new, PathBuf::from);
    let adapter = adapter_here(host);
    let equipment = Equipment {
        program: adapter.program,
        wake: program::chosen().wake(),
        launcher: Arc::new(HostLauncher::default()),
        ending: Arc::new(HostEnding::with_moments(
            Arc::clone(&host.fs),
            Arc::clone(&host.seams.moments),
        )),
        surroundings: Arc::new(HostSurroundings {
            places: host.places.clone(),
            fs: Arc::clone(&host.fs),
            homes: WorkerHomes::new(host.places.clone(), Arc::clone(&host.fs)),
            engine: adapter.engine,
            door: Arc::clone(door),
            user_home,
            more: host.agent_env.clone(),
            brought,
        }),
        record,
        moments: Arc::clone(&host.seams.moments),
        runtime: tokio::runtime::Handle::current(),
        env: ChildEnv::new(host.env.vars_utf8().into_iter().collect()),
        prompts_off: |settings| program::chosen().prompts_off(settings),
        conversations: program::chosen().conversations(Arc::clone(&host.fs)),
    };
    Arc::new(if one_off {
        RunnerBody::one_off(equipment)
    } else {
        RunnerBody::new(equipment, at)
    })
}

/// What the reactors of this run share: its body, its facts, its desk and where it runs.
fn wire_handling(
    handling: &Handling,
    body: &Arc<RunnerBody>,
    facts: &Arc<RunFacts>,
    desk: Arc<Desk>,
    args: &Args,
    (door, ask_wait): (DoorAddress, Duration),
) {
    handling.wire(Wiring {
        body: body.clone(),
        facts: Arc::clone(facts),
        desk,
        worker: args.worker.clone(),
        run: args.run.clone(),
        at: args.at,
        door,
        grace: GRACE,
        ask_wait,
        runtime: tokio::runtime::Handle::current(),
    });
}

/// What the body tells goes through the gatherer, which records the agent's text in groups; the daemon is told each piece at once, and
/// an ask is put to the run after everything gathered is on record.
fn gathered(
    host: &Host<'_>,
    facts: &Arc<RunFacts>,
    tail: &Arc<runner_app::Tail>,
    desk: &Arc<Desk>,
    run: &RunId,
) -> Arc<dyn worker_ports::RunRecord> {
    let gathering = runner_app::Gathering::new(
        Arc::clone(facts),
        Arc::clone(&host.seams.clock),
        tokio::runtime::Handle::current(),
        Arc::clone(tail),
        run.as_str(),
    );
    desk.flush_before_asking(gathering.clone());
    Arc::new(runner_app::Recording(gathering))
}

/// The agent's door with its desk: the asks of the agent are put to the run through the desk, which keeps their time on this
/// process's own clock (`ask_wait` seconds, as the daemon's order said).
fn asking_door(
    asks: &Arc<dyn RunnerAsks>,
    app: &Arc<Shop>,
    run: &RunId,
    host: &Host<'_>,
    ask_wait: u64,
) -> (Arc<Desk>, Arc<RunnerDoor>) {
    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(app)),
        ids::run_uuid(run),
        Arc::clone(&host.seams.clock),
        Duration::from_secs(ask_wait),
        tokio::runtime::Handle::current(),
    ));
    let door = RunnerDoor::new(Arc::clone(asks)).asking(Arc::clone(&desk));
    (desk, Arc::new(door))
}

/// The runner of the run before may still hold the lock for a moment after its end was recorded: a terminal's is waited for, within
/// a bound (another living runner of the worker is not waited for for ever, and is told as "in use").
async fn wait_for_the_run_before(args: &Args, host: &Host<'_>) {
    if args.at != WorkerAt::Terminal {
        return;
    }
    let waiting = FileLocks::new(host.places.clone(), Arc::clone(&host.fs));
    let worker = args.worker.clone();
    let _ = tokio::time::timeout(
        LOCK_WAIT,
        tokio::task::spawn_blocking(move || waiting.wait_until_free(&worker)),
    )
    .await;
}

/// The worker's lock, taken once the runner before has let go of it (see [`wait_for_the_run_before`]).
async fn take_the_lock(args: &Args, host: &Host<'_>) -> Result<worker_ports::Held, Failure> {
    wait_for_the_run_before(args, host).await;
    FileLocks::new(host.places.clone(), Arc::clone(&host.fs))
        .with_moments(Arc::clone(&host.seams.moments))
        .take(&args.worker)
        .map_err(boxed)
}

/// The names of the runs of this process, and the tail that keeps the text of its turn for the daemon.
fn names_and_tail(host: &Host<'_>) -> (Arc<Names>, Arc<runner_app::Tail>) {
    let tail = Arc::new(runner_app::Tail::default());
    let names = Names::default()
        .with_moments(Arc::clone(&host.seams.moments))
        .with_clock(Arc::clone(&host.seams.clock))
        .with_tail(Arc::clone(&tail));
    (Arc::new(names), tail)
}

/// The program's whole life, to its end code.
pub async fn run(args: Args, host: Host<'_>) -> Result<u8, Failure> {
    go(args, host).await.map(|ended| ended.code)
}

/// The run of a one-off request: how it ended, with what its agent answered.
pub async fn one_off(args: Args, host: Host<'_>) -> Result<Ended, Failure> {
    go(
        Args {
            one_off: true,
            at: WorkerAt::Pipes,
            ..args
        },
        host,
    )
    .await
}

/// Ends the run by a stop that this process asks of it, under `why`. A stop that cannot be recorded now is not given up: the run
/// goes on, and the next change tries again.
async fn stop_it(app: &Arc<Shop>, run: &RunId, why: &str) {
    let _ = RunClient::new(Arc::clone(app))
        .stop_run(RunRoot::of(ids::run_uuid(run)))
        .send(ids::command_id(run, why), WITHIN)
        .await;
}

/// What ends a one-off request before its agent does: the first turn's end, or the ask that nobody answered. The ask first: the
/// agent is told that nobody answered, and its turn may end after that.
fn reason_to_stop(
    events: &[RunEvent],
    declined: &tokio::sync::watch::Receiver<Option<String>>,
) -> Option<Option<String>> {
    if let Some(call) = declined.borrow().clone() {
        return Some(Some(call));
    }
    // A turn that ended at the provider's usage limit is not the end of the request's answer: the run ends by the limit, with its time.
    events
        .iter()
        .any(|e| matches!(e, RunEvent::TurnEnded(t) if t.how != words::domain::TurnEnd::Limit))
        .then_some(None)
}

/// Waits until the run says that it is over; a one-off request is stopped when its first turn has ended, or its ask was declined.
/// What it returns: the end, every event, and the call of the ask that nobody answered.
async fn until_over(
    app: &Arc<Shop>,
    args: &Args,
    facts: &Arc<RunFacts>,
    desk: &Arc<Desk>,
) -> Result<(RunOver, Vec<RunEvent>, Option<String>), Failure> {
    let mut told = facts.told();
    let mut declined = desk.declined();
    let mut unanswered = None;
    let mut stopped = false;
    loop {
        let all = events(app, &args.run).await;
        if let Some(over) = ended(&all) {
            return Ok((over, all, unanswered));
        }
        if args.one_off && !stopped {
            if let Some(why) = reason_to_stop(&all, &declined) {
                stopped = true;
                unanswered.clone_from(&why);
                stop_it(
                    app,
                    &args.run,
                    if why.is_some() {
                        "unanswered"
                    } else {
                        "turn-over"
                    },
                )
                .await;
                continue;
            }
        }
        tokio::select! {
            changed = told.changed() => {
                if changed.is_err() {
                    return Err(failed("the run", "nothing more can be told"));
                }
            }
            _ = declined.changed(), if args.one_off => {}
        }
    }
}

/// A test makes a disk with no room by a limit on the size of a file for this process alone, whose default answer is a signal that
/// ends it; a full disk has none, and says no to the write. The real program is not told to ignore it.
#[cfg(feature = "test-support")]
fn ignore_the_file_size_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    if let Ok(mut caught) = signal(SignalKind::from_raw(libc::SIGXFSZ)) {
        drop(tokio::spawn(async move {
            while caught.recv().await.is_some() {}
        }));
    }
}

/// What a run holds of its own: its store, the facts it tells, the end of its receiver and the receiver.
struct Own {
    app: Arc<Shop>,
    facts: Arc<RunFacts>,
    fire: angzarr_embedded::angzarr_bus::StopHandle,
    receiving: tokio::task::JoinHandle<()>,
}

/// The run's own store, with the reactors that act in it, and the commands of the daemon for it received.
async fn open_own(
    host: &Host<'_>,
    args: &Args,
    nats: &async_nats::Client,
    names: &Arc<Names>,
    handling: &Arc<Handling>,
) -> Result<Own, Failure> {
    names.add(args.worker.clone(), args.run.clone());
    let file = host
        .places
        .run_store(&args.worker, args.run.as_str())
        .map_err(boxed)?;
    if let Some(dir) = file.parent() {
        host.places.make_dir(&*host.fs, dir).map_err(boxed)?;
    }
    let parts = Parts {
        held_retry: store::held_retry(),
        reports: reports_of(host, args),
        names: Arc::clone(names),
        handling: Some(Arc::clone(handling)),
        alert: store::stderr_alert(),
    };
    let app = store::open(&args.worker, &file, &parts).await?;
    let run_cover = cover(&ids::run_uuid(&args.run));
    let (fire, stopped) = stop();
    let facts = Arc::new(RunFacts::new(
        RunClient::new(Arc::clone(&app)),
        ids::run_uuid(&args.run),
    ));
    // A stop is acted on the moment it comes, before it is recorded: a disk with no room never keeps an agent running.
    let on_stop: Arc<dyn Fn() + Send + Sync> = {
        let handling = Arc::clone(handling);
        Arc::new(move || handling.act_on_stop())
    };
    let receiving = store::receive(nats, &app, &run_cover, stopped, on_stop).await?;
    Ok(Own {
        app,
        facts,
        fire,
        receiving,
    })
}

/// The runner's way to its worker: the coordinator over the runners' door, found by the record of this run.
fn reports_of(host: &Host<'_>, args: &Args) -> runner_wire_grpc::GrpcReports {
    runner_wire_grpc::GrpcReports::new(
        Arc::clone(&host.fs),
        host.places.run_door(args.run.as_str()),
        args.worker.to_string(),
    )
}

async fn go(args: Args, host: Host<'_>) -> Result<Ended, Failure> {
    #[cfg(feature = "test-support")]
    ignore_the_file_size_signal();
    // Held until this function ends; the agent does not inherit it.
    let _lock = take_the_lock(&args, &host).await?;
    let nats = connect(&host).await?;
    // The runners' door: asked by the record of this run, which the daemon writes when the run is wished and again at each start.
    let record = host.places.run_door(args.run.as_str());
    let asks: Arc<dyn RunnerAsks> = Arc::new(GrpcAsks::new(
        Arc::clone(&host.fs),
        record.clone(),
        args.worker.to_string(),
    ));
    // The one listener of the daemon's notices: every part of this run has a listener of its own from it.
    let notices = Notices::start(Arc::clone(&asks), Arc::clone(&host.fs), record);
    let mut hearing = notices.listener();
    let (names, tail) = names_and_tail(&host);

    settle_first(&host, &args, &nats, &names, &mut hearing, asks.as_ref()).await?;

    let Some(mut order) = ordered(&host, &args, asks.as_ref(), &mut hearing).await? else {
        return Ok(Ended::nothing());
    };
    let held = asked_companions(&host, &args, asks.as_ref(), &mut hearing, &mut order).await?;

    // This run's own store, with the reactors that act in it.
    let handling = Arc::new(Handling::default());
    let own = open_own(&host, &args, &nats, &names, &handling).await?;
    let (app, facts, fire, receiving) = (own.app, own.facts, own.fire, own.receiving);
    let telling =
        super::text::Telling::start(Arc::clone(&asks), Arc::clone(&tail), hearing.clone()).await;

    // The agent's door: its key is made here and given to the agent by the file the variable names.
    let entropy = os_entropy(Arc::clone(&host.fs))().map_err(|e| failed("the door's key", e))?;
    let (desk, keeper) = asking_door(&asks, &app, &args.run, &host, order.ask_wait_seconds);
    let hooks = keeper.hooks();
    let door = Arc::new(
        door_grpc::open(
            keeper,
            door_grpc::DoorSetup::new(entropy, SystemTime::now()),
        )
        .await
        .map_err(boxed)?,
    );
    let address: DoorAddress = door.address();

    let record = gathered(&host, &facts, &tail, &desk, &args.run);
    let brought = brought_of(&host, &order, &held).map(brought_cell);
    let body = make_body(&host, args.at, args.one_off, record, &door, brought);
    // What the agent's hooks report is read by the program's adapter, and told to the body: a terminal's turns are known by it alone.
    let _ = hooks.set(body_hooks(&host, &args, &order, &body, &app, &held).await);
    let signalled = Arc::new(std::sync::Mutex::new(None));
    if args.at == WorkerAt::Terminal || args.one_off {
        stop_on_hangup(&body, &app, &facts, &args.run, args.one_off, &signalled)?;
    }
    let mending_done = Arc::new(AtomicBool::new(false));
    let mending = mend(
        Arc::clone(&body),
        Arc::clone(&facts),
        Arc::clone(&mending_done),
        Arc::clone(&asks),
        args.run.clone(),
    );
    let (wait, desk_now) = (
        Duration::from_secs(order.ask_wait_seconds),
        Arc::clone(&desk),
    );
    wire_handling(&handling, &body, &facts, desk_now, &args, (address, wait));
    catch_up(&app).await;
    report_itself(&app, &args, &host, &mut hearing).await;

    let turn_wait = Duration::from_secs(order.turn_wait_seconds);
    begin(&app, &handling, &args, &host, order, body.ways()).await?;
    let upgrading = watch_upgrade(
        &host,
        &args,
        &asks,
        hearing.clone(),
        &app,
        &facts,
        &body,
        turn_wait,
    )
    .await?;

    // Until the agent has ended and the run says so.
    let (over, all, unanswered) = until_over(&app, &args, &facts, &desk).await?;
    upgrading.abort();
    tell_upgrade(&args, &over);

    finish(
        &host,
        &args,
        Ending {
            body: Arc::clone(&body),
            app,
            mending,
            mending_done,
            fire,
            receiving,
            door,
            telling,
        },
    )
    .await?;
    let signalled = *signalled
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(Ended::of(&args, over, all, unanswered, signalled))
}

/// The two tasks of a run that may meet a daemon of another version: one learns which protocol the daemon speaks, the other ends the
/// run when it is time (see `upgrade`). Ended with the run.
struct Upgrading(Vec<tokio::task::JoinHandle<()>>);

impl Upgrading {
    fn abort(&self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "what the two tasks hold, each from where it lives"
)]
async fn watch_upgrade(
    host: &Host<'_>,
    args: &Args,
    asks: &Arc<dyn RunnerAsks>,
    hearing: Listener,
    app: &Arc<Shop>,
    facts: &Arc<RunFacts>,
    body: &Arc<RunnerBody>,
    turn_wait: Duration,
) -> Result<Upgrading, Failure> {
    let upgrade = upgrade::Upgrade::new(turn_wait);
    let looking = tokio::spawn(upgrade::look(
        Arc::clone(&upgrade),
        Arc::clone(&host.seams.clock),
        Arc::clone(asks),
        hearing,
        {
            let (moments, worker) = (Arc::clone(&host.seams.moments), args.worker.clone());
            move || moments.reached(Moment::of_worker(worker.as_str(), "upgrade-learned"))
        },
    ));
    let (facts, body, runtime) = (
        Arc::clone(facts),
        Arc::clone(body),
        tokio::runtime::Handle::current(),
    );
    let keeping = tokio::spawn(upgrade::keep(
        upgrade,
        Arc::clone(&host.seams.clock),
        Arc::clone(app),
        args.run.clone(),
        facts.told(),
        move |cut| {
            let (facts, body, runtime) = (Arc::clone(&facts), Arc::clone(&body), runtime.clone());
            Box::pin(async move {
                // The exit that follows is the upgrade's; a stop that came in the meantime makes it a stop (the run decides that).
                facts.upgrading();
                // An agent in the middle of a turn is cut as a crash cuts it, so that the next goes on with the turn; an idle one is
                // asked to end.
                let _ = runtime
                    .spawn_blocking(move || match cut {
                        true => body.cut(),
                        false => body.stop(GRACE),
                    })
                    .await;
            })
        },
    ));
    Ok(Upgrading(vec![looking, keeping]))
}

/// A person's worker that was ended for an upgrade: nothing can start an agent on her terminal for her, so she is told how, in words
/// that say it was no failure.
fn tell_upgrade(args: &Args, over: &RunOver) {
    if over.ending == words::domain::Ending::Upgrade && args.at == WorkerAt::Terminal {
        eprintln!(
            "{}",
            crate::messages::say(&NextError::RunEndedForUpgrade {
                worker: args.worker.to_string()
            })
        );
    }
}

/// What is held until the end.
struct Ending {
    body: Arc<RunnerBody>,
    app: Arc<Shop>,
    mending: std::thread::JoinHandle<()>,
    mending_done: Arc<AtomicBool>,
    fire: angzarr_embedded::angzarr_bus::StopHandle,
    receiving: tokio::task::JoinHandle<()>,
    door: Arc<door_grpc::RunningDoor>,
    telling: Option<super::text::Telling>,
}

/// All reported, then the order of the ending: the thread that mends, the receiver, the door, the application.
async fn finish(host: &Host<'_>, args: &Args, mut end: Ending) -> Result<(), Failure> {
    // The run is over: the files of its home that can hold a secret go (the next start makes its own).
    if let Ok(home) = host.places.worker_home(&args.worker) {
        super::surroundings::clear_secret_files(&*host.fs, &home);
    }
    // A person's terminal does not wait for ever for a daemon that is away: what is left to tell stays in the run's store, and the
    // next run of the worker tells it (`settle_earlier`).
    // A one-off request is a person's command as well: it does not wait for ever for a daemon that is away either.
    let bound = (args.at == WorkerAt::Terminal || args.one_off).then_some(TELL_WITHIN);
    let told = reported(&end.app, bound).await;
    if !mark_when(told, || {
        let marked = host
            .places
            .run_reported(&args.worker, args.run.as_str())
            .map_err(boxed)?;
        host.places
            .write_private(&*host.fs, &marked, b"")
            .map_err(boxed)
    })? {
        if args.one_off {
            // A one-off request has no next run: what is left is in its run's store, and is not told to the daemon.
            eprintln!(
                "the daemon is away: the record of this run is kept in its own store, and is not told to the daemon"
            );
        } else {
            eprintln!(
                "the daemon is away: what this run has still to tell {} is told by the next run of the worker",
                args.worker
            );
        }
    }
    if let Some(telling) = end.telling.take() {
        telling.finish().await;
    }
    end.mending_done.store(true, Ordering::SeqCst);
    end.body.wake_trouble();
    let mending = end.mending;
    let _ = tokio::task::spawn_blocking(move || mending.join()).await;
    end.fire.fire();
    let _ = end.receiving.await;
    if let Ok(door) = Arc::try_unwrap(end.door) {
        let _ = door.stop_within(Duration::from_secs(1)).await;
    }
    end.app.shutdown(WITHIN).await;
    Ok(())
}

/// What the order says, and what the agent's conversation says of the messages that the run before gave and did not see
/// answered: the ones it holds are taken (the agent knows them, and they are not given again), all the others, those it cannot say
/// anything of too, are given, by the same id and with no mark. Decided here, before the run gives anything, and recorded in the
/// run's first event: a runner that is killed in between asks the same conversation again and comes to the same answer.
struct Taking {
    texts: Vec<words::domain::Text>,
    taken: Vec<String>,
    answered: Vec<run::domain::Answered>,
}

/// What the worker is told of a turn that a stop, or a person's program that ended, cut: the turn has no answer, and it is no failure to read one.
const CUT_BY_STOP: &str = "[this turn was cut, and has no answer]";

impl Taking {
    /// What the conversation said of the messages given before, put into the order of the run: the lacking are given (again, by the same id), the held are taken
    /// (and gone on with, unless their turn is over, or the run before ended on purpose with them: `cut`).
    fn settle_with(&mut self, settled: worker_runner::Settled, cut: &[String]) {
        let taking = self; // the order's own parts
        taking.taken = settled.held.iter().map(ToString::to_string).collect();
        if settled.turn == TurnAfter::Over && !taking.taken.is_empty() {
            taking.answered = vec![run::domain::Answered {
                messages: std::mem::take(&mut taking.taken),
                text: settled.answer.unwrap_or_default(),
            }];
        } else {
            // What the run before ended on purpose with (a stop) and the conversation holds was in a turn that was cut: it is done, and the
            // agent does not go on with that turn (RUN-FEED-002, and "a message whose turn was cut on purpose is not given again").
            let (cut_held, rest): (Vec<String>, Vec<String>) = std::mem::take(&mut taking.taken)
                .into_iter()
                .partition(|id| cut.contains(id));
            taking.taken = rest;
            if !cut_held.is_empty() {
                taking.answered.push(run::domain::Answered {
                    messages: cut_held,
                    text: CUT_BY_STOP.to_owned(),
                });
            }
        }
    }
}

fn taking(
    host: &Host<'_>,
    args: &Args,
    loadout: &words::domain::Loadout,
    resume: &str,
    texts: Vec<words::domain::Text>,
    cut: &[String],
) -> Result<Taking, Failure> {
    // Every text is asked of the conversation, not only those that the worker gives again: the worker may never have heard that the run before
    // handed one over (the daemon was away), and the agent has it all the same.
    let given_before: Vec<MessageId> = texts
        .iter()
        .map(|t| MessageId::from(t.id.as_str()))
        .collect();
    let mut taking = Taking {
        texts,
        taken: Vec::new(),
        answered: Vec::new(),
    };
    if resume.is_empty() || given_before.is_empty() {
        return Ok(taking);
    }
    let at = ConversationAt {
        worker: args.worker.clone(),
        home: host.places.worker_home(&args.worker).map_err(boxed)?,
        directory: program_folder(&loadout.folder),
        conversation: resume.into(),
    };
    let conversations = program::chosen().conversations(Arc::clone(&host.fs));
    let settled = settle(&*conversations, &at, &given_before);
    // A person's worker's program does not go on with a cut turn by itself: she is there, and what its conversation holds is done.
    let cut: Vec<String> = match args.at {
        worker_ports::WorkerAt::Terminal => settled.held.iter().map(ToString::to_string).collect(),
        _ => cut.to_vec(),
    };
    taking.settle_with(settled, &cut);
    Ok(taking)
}

/// The conversation to resume, or none when its file is not there: nothing was ever written to it.
fn resumable(
    host: &Host<'_>,
    args: &Args,
    loadout: &words::domain::Loadout,
    resume: String,
) -> Result<String, Failure> {
    if resume.is_empty() {
        return Ok(resume);
    }
    host.places.worker_home(&args.worker).map_err(boxed)?;
    Ok(
        if conversation_there(host, args, &loadout.folder, &resume) {
            resume
        } else {
            String::new()
        },
    )
}

/// Whether the file of the conversation is there: nothing was ever written to one whose file is not.
fn conversation_there(host: &Host<'_>, args: &Args, folder: &str, conversation: &str) -> bool {
    let Ok(home) = host.places.worker_home(&args.worker) else {
        return false;
    };
    let at = ConversationAt {
        worker: args.worker.clone(),
        home,
        directory: program_folder(folder),
        conversation: conversation.into(),
    };
    program::chosen().conversation_is_there(Arc::clone(&host.fs), &at)
}

/// The run is begun by this process: the reactors act only in the run it began, so it says so before the record does.
async fn begin(
    app: &Arc<Shop>,
    handling: &Handling,
    args: &Args,
    host: &Host<'_>,
    order: Order,
    ways: &[worker_ports::Way],
) -> Result<(), Failure> {
    let (mut loadout, resume, texts, cut) = order_parts(order)?;
    // What the program takes is known to the program's own body: the run lowers a message to what it takes.
    loadout.ways = ways
        .iter()
        .filter_map(|way| words::domain::Way::try_from(way.to_wire()).ok())
        .collect();
    let resume = resumable(host, args, &loadout, resume)?;
    let taking = taking(host, args, &loadout, &resume, texts, &cut)?;
    handling.began();
    let begun = RunClient::new(Arc::clone(app))
        .begin_run(RunRoot::of(ids::run_uuid(&args.run)))
        .worker(args.worker.to_string())
        .loadout(loadout)
        .resume(resume)
        .texts(taking.texts)
        .taken(taking.taken)
        .answered(taking.answered)
        .protocol(spoken())
        .send(ids::command_id(&args.run, "begin"), WITHIN)
        .await
        .map_err(|e| failed("the beginning of the run", e))?;
    match begun.accepted() {
        Some(_) => Ok(()),
        None => Err(failed(
            "the beginning of the run",
            "an earlier process began this run",
        )),
    }
}

#[cfg(test)]
#[path = "life.test.rs"]
mod tests;
