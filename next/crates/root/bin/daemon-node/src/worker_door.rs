//! The keeper of the person's calls on the workers of the new core: each call is a command of the page's `worker`, from the person. Its
//! answer is the aggregate's, whole: what it recorded, or why it refused with a stable code and what to do. A call repeated under the same
//! id is the same command, and gets the same answer.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Payload as _;
use angzarr_embedded::{Answer, Timestamp};
use futures::future::BoxFuture;
use harp_core::{name_for, HashSize, NameOptions};
use runner_door::RunDoorKeys;
use session::default_session::DefaultSession;
use session::domain::SessionEvent;
use session_app::{Making, Refused};
use session_views::Views;
use words_v2::domain::{Kind, Message, Urgency};
use worker_ports::outside::WorkerNames;
use worker_ports::{
    CallId, RunPlace, WorkerCall, WorkerDone, WorkerFailure, WorkerKeeper, WorkerRefusal,
};
use worker_v2::domain::{
    Caller, ClearWorkerRefuses, CloseWorkerRefuses, OpenWorkerRefuses, ResumeWorkerRefuses,
    SendToWorkerRefuses, SetStoreAsideRefuses, StopWorkerRefuses, WorkerClient, WorkerEvent,
    WorkerRoot,
};

use crate::new_core::Shop;

/// An event of a session, when it was recorded, and the command that began what led to it.
type Caused = (SessionEvent, i64, Option<Uuid>);

/// How long a command of the person's door is waited for.
const LIMIT: Duration = Duration::from_secs(30);

/// How long the answer to a set-aside waits for the record to be moved, or for the reason that it was not.
const ASIDE_WITHIN: Duration = Duration::from_secs(20);

/// How long a start waits for a run before it whose runner is gone, before it says that the worker is in use. A start that was lost
/// with its daemon is recorded as lost after the grace, and the refusal must come clearly after that record, or the worker is called in
/// use by nobody: so this is longer than the grace by more than the record takes. A test of `ctxloom-next` holds the relation.
pub const IN_USE_WITHIN: Duration = Duration::from_secs(30);

/// How long a resume that has caused no start is waited for before the session is asked again. [inferred]
const ASK_AGAIN: Duration = Duration::from_secs(2);

/// How many names are tried for one call, each after a name that was taken.
const NAMES: u32 = 50;

pub(crate) struct Keeper {
    pub(crate) app: Arc<Shop>,
    pub(crate) making: Arc<dyn Making>,
    pub(crate) views: Views,
    pub(crate) keys: Arc<RunDoorKeys>,
    pub(crate) names: Arc<dyn WorkerNames>,
    pub(crate) runners: Arc<dyn session_app::Runners>,
    pub(crate) fs: Arc<dyn file_system::Fs>,
    pub(crate) moments: Arc<dyn worker_ports::Moments>,
    pub(crate) claims: crate::lock_watch::Claims,
    /// What is the matter with the daemon, while something is: every call says it.
    pub(crate) matter: crate::new_core::Matter,
    /// What a stop or a close gives the run before the daemon ends it: the setting `stop.wait`, as it is when the call is made.
    pub(crate) stop_wait: crate::new_core::StopWait,
    /// The one clock that ctxloom reads: the times that the door puts into what it sends are its, as the alarms that wait on them are.
    pub(crate) clock: Arc<dyn worker_ports::Clock>,
}

/// Reached when a start of her own command has passed the checks and is about to send its resume: a test holds two calls here.
pub const BEFORE_RESUME: worker_ports::Moment = worker_ports::Moment::new("door-before-resume");

/// Reached when a stop or a clear of the person's is on the session's record: a test holds the call here.
pub const RECORDED_ASK: worker_ports::Moment = worker_ports::Moment::new("door-recorded-ask");

fn root(name: &str) -> WorkerRoot {
    WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(name)))
}

fn command(call: &CallId, what: &str) -> Uuid {
    Uuid::from_bytes(worker_rules::call_command(call.as_str(), what))
}

fn unavailable(why: impl std::fmt::Display) -> WorkerFailure {
    WorkerFailure::Unavailable {
        why: why.to_string(),
    }
}

fn refusal(code: &str, advice: &str, worker: &str, names: Vec<String>) -> WorkerFailure {
    WorkerFailure::Refused(Box::new(WorkerRefusal {
        code: code.to_owned(),
        advice: advice.to_owned(),
        worker: worker.to_owned(),
        names,
        since: 0,
        place: String::new(),
        detail: String::new(),
    }))
}

/// What a refusal of the aggregate is called, and what to do about it. [inferred] The words.
fn refused_open(r: &OpenWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        OpenWorkerRefuses::NameTaken(_) => refusal(
            "name-taken",
            "ask again: the name is made anew",
            worker,
            vec![],
        ),
        OpenWorkerRefuses::BadName(_) => refusal(
            "bad-name",
            "a name is letters, digits and dashes",
            worker,
            vec![],
        ),
        OpenWorkerRefuses::NoSuchRole(_) => refusal(
            "no-such-role",
            "choose a role that is: ctxloom role list",
            worker,
            vec![],
        ),
        OpenWorkerRefuses::MessageTooLarge(large) => too_large(large, worker),
    }
}

/// A message of more than the limit: how large it is, what the limit is, and what to do.
fn too_large(large: &worker_v2::domain::MessageTooLarge, worker: &str) -> WorkerFailure {
    let kib = |bytes: u64| bytes.div_ceil(1024);
    refusal(
        "message-too-large",
        &format!(
            "the message has {} KiB and at most {} KiB are taken: put the text into a file and write where it is",
            kib(large.size),
            kib(large.limit)
        ),
        worker,
        vec![],
    )
}

fn refused_send(r: &SendToWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        SendToWorkerRefuses::IsClosed(_) => refusal(
            "is-closed",
            "it is closed for good: open a new worker",
            worker,
            vec![],
        ),
        SendToWorkerRefuses::IsClosing(_) => refusal(
            "is-closing",
            "it is being closed: write to it when it is open again, or not at all",
            worker,
            vec![],
        ),
        SendToWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        SendToWorkerRefuses::MessageTooLarge(large) => too_large(large, worker),
    }
}

fn refused_stop(r: &StopWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        StopWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        StopWorkerRefuses::NotYourChild(_) => refusal(
            "not-your-child",
            "only its orchestrator or the person stops it",
            worker,
            vec![],
        ),
        StopWorkerRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed for good", worker, vec![])
        }
    }
}

/// A page of the daemon's own store that cannot be read: the door says so, naming the worker whose record it is, and what it was asked
/// is not done on a part of the stream.
fn store_unreadable(worker: &str) -> WorkerFailure {
    refusal(
        "store-unreadable",
        "a page of the daemon's own record cannot be read: see the daemon's log, and do not go on with this worker",
        worker,
        vec![],
    )
}

fn store_is_damaged(worker: &str) -> WorkerFailure {
    refusal(
        "store-is-damaged",
        "its record cannot be read: move it aside with ctxloom worker set-aside-record",
        worker,
        vec![],
    )
}

fn refused_resume(r: &ResumeWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        ResumeWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        ResumeWorkerRefuses::StoreIsDamaged(_) => store_is_damaged(worker),
        ResumeWorkerRefuses::IsClosed(_) => refusal(
            "is-closed",
            "it is closed for good: open a new worker",
            worker,
            vec![],
        ),
        ResumeWorkerRefuses::IsClosing(_) => {
            refusal("is-closing", "it is being closed", worker, vec![])
        }
    }
}

fn refused_clear(r: &ClearWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        ClearWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        ClearWorkerRefuses::NotYourChild(_) => refusal(
            "not-your-child",
            "only its orchestrator or the person clears it",
            worker,
            vec![],
        ),
        ClearWorkerRefuses::NotClearable(_) => refusal(
            "not-clearable",
            "it has no session that can be cleared now: resume it first, or let its clear finish",
            worker,
            vec![],
        ),
        ClearWorkerRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed for good", worker, vec![])
        }
    }
}

fn refused_aside(r: &SetStoreAsideRefuses, worker: &str) -> WorkerFailure {
    match r {
        SetStoreAsideRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        SetStoreAsideRefuses::StoreIsNotDamaged(_) => refusal(
            "store-is-not-damaged",
            "nothing is moved: its record can be read",
            worker,
            vec![],
        ),
        SetStoreAsideRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed for good", worker, vec![])
        }
    }
}

/// The record could not be moved: the code, and why in the detail.
fn not_moved(worker: &str, why: &str) -> WorkerFailure {
    WorkerFailure::Refused(Box::new(WorkerRefusal {
        code: "set-aside-failed".to_owned(),
        advice: "it is still damaged: ask again".to_owned(),
        worker: worker.to_owned(),
        names: Vec::new(),
        since: 0,
        place: String::new(),
        detail: why.to_owned(),
    }))
}

fn refused_close(r: &CloseWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        CloseWorkerRefuses::NotYourChild(_) => refusal(
            "not-your-child",
            "only its orchestrator or the person closes it",
            worker,
            vec![],
        ),
        CloseWorkerRefuses::OpenChildren(c) => refusal(
            "open-children",
            "close them first, or close with them: --with-children",
            worker,
            c.names
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
        ),
        CloseWorkerRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed already", worker, vec![])
        }
        CloseWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
    }
}

/// The name of the worker's session `n`.
fn worker_ports_session(worker: &str, n: u32) -> String {
    worker_app::default_to_session::session_name(worker, n)
}

/// What a refused start is, as the person's door says it: the code is the first word of what the judge said, and the rest is told with it.
fn refused_start(worker: &str, refused: &session::domain::StartRefused) -> WorkerFailure {
    let detail = refused.detail.clone();
    let code = detail
        .split(|c: char| c == ':' || c == '\u{1f}' || c.is_whitespace())
        .next()
        .unwrap_or_default()
        .to_owned();
    WorkerFailure::Refused(Box::new(WorkerRefusal {
        code: if code.is_empty() {
            "start-refused".to_owned()
        } else {
            code
        },
        advice: session_views::advice_of(&format!("{:?}", refused.why), &detail),
        worker: worker.to_owned(),
        names: Vec::new(),
        since: 0,
        place: String::new(),
        detail,
    }))
}

/// Whether the event is a start that was wanted: `StartWanted` once more, with only a later end (SESSION-START-001), is the same start.
fn is_start(e: &SessionEvent) -> bool {
    matches!(e, SessionEvent::StartWanted(w) if !w.again)
}

/// Whether the session has recorded the end of a run whose record cannot be read, and the worker does not yet hold it against a resume:
/// the damage travels from the session to the worker by a policy, a moment after the end is recorded, and a resume that is sent in that
/// moment is accepted by a worker that does not know. Only the last end counts, and not if a start was wanted after it. A worker that
/// holds a damaged record already (it will refuse), or has had it set aside, does not wait.
fn damage_not_yet_on_the_worker(session: &[SessionEvent], worker: &[WorkerEvent]) -> bool {
    let Some(at) = session
        .iter()
        .rposition(|e| matches!(e, SessionEvent::RunEnded(_)))
    else {
        return false;
    };
    let SessionEvent::RunEnded(ended) = &session[at] else {
        return false;
    };
    if !ended.store_damaged || session[at + 1..].iter().any(is_start) {
        return false;
    }
    // Held now (it refuses by itself), or heard of before and set aside since: nothing to wait for.
    let held = worker.iter().fold(false, |held, e| match e {
        WorkerEvent::StoreDamaged(_) => true,
        WorkerEvent::StoreSetAside(_) => false,
        _ => held,
    });
    let heard = worker
        .iter()
        .any(|e| matches!(e, WorkerEvent::StoreDamaged(d) if d.run == ended.run));
    !(held || heard)
}

/// Since when a session is as it is: from the start that it last wanted, or, for a session that a typed clear began (it wanted none: its
/// run goes on in the process that is there), from its opening.
fn since_of(events: &[(SessionEvent, i64)]) -> i64 {
    events
        .iter()
        .rev()
        .find(|(e, _)| is_start(e))
        .or_else(|| {
            events
                .iter()
                .find(|(e, _)| matches!(e, SessionEvent::SessionOpened(_)))
        })
        .map_or(0, |(_, at)| *at)
}

/// Whether the session has ended for good.
fn ended(events: &[SessionEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, SessionEvent::SessionEnded(_)))
}

/// The run that the session's latest start (or its opening) made.
fn latest_run_of(events: &[(SessionEvent, i64)]) -> String {
    events
        .iter()
        .rev()
        .find_map(|(e, _)| match e {
            SessionEvent::StartWanted(w) if !w.again => Some(w.run.clone()),
            SessionEvent::SessionOpened(o) => Some(o.run_goes_on.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The name that the next run of `session` will have: one more than the last that it wanted.
/// Whether the session's record has been read far enough for a resume to be sent into it: a session that exists has its opening on
/// record, and until that is read nothing is known of the run that its next start makes (a session that a typed clear began goes on with
/// a run of its own, whose runner's record of itself is what lets its loss be found, and the resume takes away the record of the run that
/// it is about to make).
fn read_for_a_resume(session_number: u32, events: &[SessionEvent]) -> bool {
    session_number == 0 || !events.is_empty()
}

fn next_run_of(session: &str, events: &[SessionEvent]) -> String {
    let last = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::StartWanted(w) if !w.again => Some(w.run.as_str()),
            SessionEvent::SessionOpened(o) => Some(o.run_goes_on.as_str()),
            _ => None,
        })
        .filter_map(|run| run.rsplit('.').next()?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{session}.{}", last + 1)
}

/// Whether the event closes the worker for good, so that a start that was wanted before it has nothing to run for. A session that a
/// clear ended is not closed: the worker goes on in the next session, where the resume is asked again.
fn closes(event: &SessionEvent) -> bool {
    match event {
        SessionEvent::SessionEnded(ended) => ended.how != session::domain::EndHow::Cleared,
        SessionEvent::EndAsked(_) => true,
        _ => false,
    }
}

/// The refusal for a start that was wanted or awaited and then closed, when something after it closes the worker.
fn closed_before_started(worker: &str, after: &[Caused]) -> Option<WorkerFailure> {
    after.iter().any(|(e, _, _)| closes(e)).then(|| {
        refusal(
            "is-closed",
            "it was closed before it started: open a new worker",
            worker,
            vec![],
        )
    })
}

/// The names of what was recorded, each the name of its event.
fn recorded(events: &[WorkerEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            format!("{e:?}")
                .split(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn done(worker: &str, events: &[WorkerEvent]) -> Result<WorkerDone, WorkerFailure> {
    Ok(WorkerDone {
        worker: worker.to_owned(),
        recorded: recorded(events),
        ..WorkerDone::default()
    })
}

fn urgency(way: &str) -> Urgency {
    match way {
        "steer" => Urgency::Steer,
        "urgent" => Urgency::Urgent,
        "interrupt" => Urgency::Interrupt,
        _ => Urgency::Wake,
    }
}

impl Keeper {
    fn now(&self) -> Timestamp {
        crate::new_core::timestamp(self.clock.now())
    }

    fn client(&self) -> WorkerClient {
        WorkerClient::new(Arc::clone(&self.app))
    }

    /// Whether the role is one that a start would admit now, judged as the start-maker judges it, at the door.
    async fn role_exists(
        &self,
        role: &str,
        directory: &str,
        name: &str,
    ) -> Result<(), WorkerFailure> {
        let making = Arc::clone(&self.making);
        let wanted = crate::new_core::wanted_of(name, role, directory);
        let read = tokio::task::spawn_blocking(move || making.judge(&wanted))
            .await
            .map_err(unavailable)?;
        match read {
            Ok(_) => Ok(()),
            Err(Refused::Role { roles, .. }) if !roles.is_empty() => Err(refusal(
                "no-such-role",
                "choose a role that is: ctxloom role list",
                role,
                roles,
            )),
            // A role that is refused for another reason is judged by the start, and told with it: the worker is opened all the same.
            Err(_) => Ok(()),
        }
    }

    /// The words of how a run ended, for the list of runs.
    fn how_words(how: words_v2::domain::Ending) -> &'static str {
        use words_v2::domain::Ending as E;
        match how {
            E::Exited => "exited",
            E::Killed => "killed",
            E::Stopped => "stopped",
            E::CouldNotStart => "could-not-start",
            E::Limit => "limit",
            E::Cleared => "cleared",
            E::Upgrade => "upgrade",
            E::RunnerLost => "runner-lost",
            _ => "ended",
        }
    }

    /// The workers of the new core, as the list shows them: the state is that of the worker's present session's last run.
    async fn lines(&self) -> Result<Vec<worker_ports::WorkerLine>, WorkerFailure> {
        let workers = self.views.workers().await.map_err(unavailable)?;
        let runs = self.views.list().await.map_err(unavailable)?;
        let mut lines = Vec::new();
        for w in workers.into_iter().filter(|w| w.state != "closed") {
            let session = worker_ports_session(&w.name, w.session);
            let latest = runs.iter().rev().find(|r| r.session == session);
            let state = match latest {
                _ if w.state == "halted" => "given-up",
                _ if w.state == "closing" => "closing",
                // Until its record is set aside: a stop, or a close that failed, does not mend it.
                _ if w.damaged => "damaged",
                // A run that has begun holds the lock of its session while it lives: a record that says "working" or "idle" with the
                // lock free is a runner that is gone, before the daemon has noticed and recorded it (as after a kill of all together).
                Some(r)
                    if matches!(r.state.as_str(), "working" | "idle")
                        && self.runners.lock_is_free(&session) =>
                {
                    "stopped"
                }
                Some(r) if matches!(r.state.as_str(), "starting" | "working" | "idle") => {
                    r.state.as_str()
                }
                None if w.state == "running" => "starting",
                _ => "stopped",
            };
            // How long it has been so shows as its age: from the start that the present session last wanted.
            let mut state = state;
            // The session's own record is read for each worker, so that one page that cannot be read is that worker's line and not the
            // whole list's. How long a live one has been so shows as its age.
            let mut since = 0;
            if w.session > 0 {
                match self.session_events(&session).await {
                    Ok(events) if matches!(state, "starting" | "working" | "idle") => {
                        since = since_of(&events);
                    }
                    Ok(_) => {}
                    Err(WorkerFailure::Refused(r)) if r.code == "store-unreadable" => {
                        state = "unreadable";
                    }
                    Err(other) => return Err(other),
                }
            }
            lines.push(worker_ports::WorkerLine {
                name: w.name,
                role: w.role,
                state: state.to_owned(),
                since,
                spawner: w.orchestrator,
                title: w.title,
            });
        }
        Ok(lines)
    }

    async fn shown(&self, worker: &str) -> Result<worker_ports::WorkerShown, WorkerFailure> {
        let line = self
            .lines()
            .await?
            .into_iter()
            .find(|l| l.name == worker)
            .ok_or_else(|| {
                refusal(
                    "no-such-worker",
                    "there is no worker of that name: ctxloom worker list",
                    worker,
                    vec![],
                )
            })?;
        let present = self.present_session(worker).await?;
        let mut runs: Vec<worker_ports::RunSummary> = Vec::new();
        let mut folder = String::new();
        for n in 1..=present {
            let events = self
                .session_events(&worker_ports_session(worker, n))
                .await?;
            let mut number = 0;
            for (event, at) in &events {
                match event {
                    SessionEvent::SessionOpened(o) if folder.is_empty() => {
                        folder.clone_from(&o.opening.directory);
                    }
                    SessionEvent::StartWanted(w) if !w.again => {
                        number += 1;
                        runs.push(worker_ports::RunSummary {
                            number: u32::try_from(runs.len() + 1).unwrap_or(u32::MAX),
                            since: *at,
                            until: 0,
                            how: format!("working {}", w.run),
                            code: 0,
                            signal: 0,
                        });
                    }
                    // A run that goes on after a typed clear began with no start of its own: it is one more line.
                    SessionEvent::RunTakenOver(_) => {
                        runs.push(worker_ports::RunSummary {
                            number: u32::try_from(runs.len() + 1).unwrap_or(u32::MAX),
                            since: *at,
                            until: 0,
                            how: "working".to_owned(),
                            code: 0,
                            signal: 0,
                        });
                    }
                    SessionEvent::RunEnded(e) => {
                        if let Some(last) = runs.last_mut() {
                            last.until = *at;
                            last.how = Self::how_words(e.how).to_owned();
                            last.code = e.code;
                            last.signal = e.signal;
                        }
                    }
                    SessionEvent::StartRefused(_) => {
                        if let Some(last) = runs.pop() {
                            let _ = last;
                        }
                    }
                    _ => {}
                }
            }
            let _ = number;
        }
        for run in &mut runs {
            if run.how.starts_with("working") {
                "working".clone_into(&mut run.how);
            }
        }
        let waiting =
            worker_v2::default_worker::DefaultWorker::folded(self.worker_events(worker).await?)
                .waiting()
                .into_iter()
                .map(|m| worker_ports::WaitingMessage {
                    from: m.from.clone(),
                    at: m.accepted.as_second(),
                    line: m.text.lines().next().unwrap_or_default().to_owned(),
                    way: format!("{:?}", m.urgency).to_lowercase(),
                })
                .collect();
        Ok(worker_ports::WorkerShown {
            line,
            runs,
            folder,
            children: Vec::new(),
            waiting,
        })
    }

    /// The session of the worker's present session, folded, or none when it has no session.
    async fn present_state(&self, worker: &str) -> Result<Option<DefaultSession>, WorkerFailure> {
        let n = self.present_session(worker).await?;
        if n == 0 {
            return Ok(None);
        }
        let events = self
            .session_events(&worker_ports_session(worker, n))
            .await?;
        Ok(Some(DefaultSession::folded(
            events.into_iter().map(|(e, _)| e),
        )))
    }

    /// Waits until what the last ask to set the damaged record aside came to is on record, up to [`ASIDE_WITHIN`]: nothing when it is set
    /// aside; a refusal `set-aside-failed` with the reason when it could not be moved, or when nothing told within the time.
    async fn until_aside_told(&self, worker: &str) -> Result<(), WorkerFailure> {
        let mut changed = self.views.watch();
        let end = tokio::time::Instant::now() + ASIDE_WITHIN;
        loop {
            let events: Vec<WorkerEvent> = self
                .stream(worker, "worker", worker_rules::worker_root(worker), |any| {
                    WorkerEvent::from_any(any).ok()
                })
                .await?
                .into_iter()
                .map(|(e, _)| e)
                .collect();
            let wanted = events
                .iter()
                .rposition(|e| matches!(e, WorkerEvent::StoreAsideWanted(_)));
            let told = wanted.and_then(|at| {
                events[at + 1..].iter().find_map(|e| match e {
                    WorkerEvent::StoreSetAside(_) => Some(String::new()),
                    WorkerEvent::StoreDamaged(d) => Some(d.why.clone()),
                    _ => None,
                })
            });
            match told {
                Some(why) if why.is_empty() => return Ok(()),
                Some(why) => return Err(not_moved(worker, &why)),
                None if tokio::time::Instant::now() >= end => {
                    return Err(not_moved(worker, "nothing told within the time"));
                }
                None => {}
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), changed.changed()).await;
        }
    }

    /// Waits until the worker's present session has no run that lives or ends, up to `within`: whether it has none.
    async fn until_no_run(&self, worker: &str, within: Duration) -> Result<bool, WorkerFailure> {
        let mut changed = self.views.watch();
        let end = tokio::time::Instant::now() + within;
        loop {
            let live = self
                .present_state(worker)
                .await?
                .is_some_and(|s| s.in_use() || s.run_is_ending());
            if !live {
                return Ok(true);
            }
            if tokio::time::Instant::now() >= end {
                return Ok(false);
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), changed.changed()).await;
        }
    }

    /// Whether the worker is one that she types into.
    async fn is_own(&self, worker: &str) -> Result<bool, WorkerFailure> {
        Ok(self
            .views
            .workers()
            .await
            .map_err(unavailable)?
            .iter()
            .any(|w| w.name == worker && w.kind == "Own"))
    }

    /// Whether a worker of this name has events.
    async fn has_stream(&self, name: &str) -> Result<bool, WorkerFailure> {
        let cover = angzarr_embedded::v1::Cover {
            aggregate: "worker".to_owned(),
            root: Some(Uuid::from_bytes(worker_rules::worker_root(name))),
            edition: None,
        };
        self.app
            .events(&cover)
            .await
            .map(|pages| !pages.is_empty())
            .map_err(unavailable)
    }

    async fn open(
        &self,
        call: &CallId,
        role: &str,
        title: &str,
        directory: &str,
        may_miss: bool,
    ) -> Result<WorkerDone, WorkerFailure> {
        let mut judged = false;
        let mut tried: Vec<String> = Vec::new();
        for attempt in 0..NAMES {
            let input = if attempt == 0 {
                call.as_str().to_owned()
            } else {
                format!("{}#{attempt}", call.as_str())
            };
            // The names that there are: a name from the test home's list is passed over when a worker has it already.
            let used: Vec<String> = self
                .views
                .workers()
                .await
                .map_err(unavailable)?
                .into_iter()
                .map(|w| w.name)
                .chain(tried.iter().cloned())
                .collect();
            let name = match self
                .names
                .make(input.as_bytes(), &|n: &str| used.iter().any(|u| u == n))
            {
                Some(name) => name,
                None => name_for(
                    input.as_bytes(),
                    &NameOptions::default(),
                    HashSize::Bits64,
                    |_| false,
                )
                .map_err(unavailable)?,
            };
            tried.push(name.clone());
            // A name that has a stream may be this call's own, opened before: the command is sent, and the worker answers (a repeat is
            // the same answer). The role is judged only for a name that is new, once.
            if !judged && !self.has_stream(&name).await? {
                self.role_exists(role, directory, &name).await?;
                judged = true;
            }
            let answer = self
                .client()
                .open_worker(root(&name))
                .name(name.clone())
                .kind(Kind::Own)
                .role(role.to_owned())
                .orchestrator(String::new())
                .orchestrator_in_container(false)
                .project(directory.to_owned())
                .title(title.to_owned())
                .message(Message {
                    id: String::new(),
                    text: String::new(),
                    urgency: Urgency::Wake,
                    from: String::new(),
                    accepted: Timestamp::UNIX_EPOCH,
                    may_wake: false,
                })
                .has_message(false)
                // A person's own worker works where she is: no worktree.
                .directory(directory.to_owned())
                .commit(String::new())
                .may_miss(may_miss)
                .role_exists(true)
                .send_with(
                    angzarr_embedded::SendOptions::new(command(call, &format!("open/{attempt}")))
                        .within(LIMIT),
                )
                .await
                .map_err(unavailable)?;
            match answer {
                Answer::Accepted(a) => return done(&name, &a.events().map_err(unavailable)?),
                Answer::Refused(OpenWorkerRefuses::NameTaken(_)) => {}
                Answer::Refused(other) => return Err(refused_open(&other, &name)),
            }
        }
        Err(refusal(
            "name-taken",
            "ask again: no free name was found",
            "",
            vec![],
        ))
    }

    /// The person writes to a worker.
    async fn send(
        &self,
        call: &CallId,
        worker: String,
        text: String,
        way: &str,
    ) -> Result<WorkerDone, WorkerFailure> {
        let message = Message {
            id: call.as_str().to_owned(),
            text,
            urgency: urgency(way),
            from: worker_v2::default_worker::PERSON.to_owned(),
            accepted: self.now(),
            may_wake: true,
        };
        match self
            .client()
            .send_to_worker(root(&worker))
            .message(message)
            .name(worker.clone())
            .send_with(angzarr_embedded::SendOptions::new(command(call, "send")).within(LIMIT))
            .await
            .map_err(unavailable)?
        {
            Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
            Answer::Refused(r) => Err(refused_send(&r, &worker)),
        }
    }

    /// The events of the stream `aggregate` of `name`'s root, with the second each was recorded.
    async fn stream<T>(
        &self,
        whose: &str,
        aggregate: &str,
        root: [u8; 16],
        decode: impl Fn(&angzarr_embedded::Any) -> Option<T>,
    ) -> Result<Vec<(T, i64)>, WorkerFailure> {
        Ok(self
            .stream_caused(whose, aggregate, root, decode)
            .await?
            .into_iter()
            .map(|(e, at, _)| (e, at))
            .collect())
    }

    /// As [`Keeper::stream`], with what each event belongs to: the id of the command that began what led to it (a policy keeps it).
    async fn stream_caused<T>(
        &self,
        whose: &str,
        aggregate: &str,
        root: [u8; 16],
        decode: impl Fn(&angzarr_embedded::Any) -> Option<T>,
    ) -> Result<Vec<(T, i64, Option<Uuid>)>, WorkerFailure> {
        let cover = angzarr_embedded::v1::Cover {
            aggregate: aggregate.to_owned(),
            root: Some(Uuid::from_bytes(root)),
            edition: None,
        };
        let pages = self.app.events(&cover).await.map_err(unavailable)?;
        // A page that cannot be read is no page that is not there: a stream with a gap is not folded, and is told as what it is.
        let mut read = Vec::with_capacity(pages.len());
        for page in &pages {
            let at = page
                .meta
                .as_ref()
                .and_then(|m| m.recorded_at.as_ref())
                .map_or(0, |t| t.seconds);
            let belongs = page.meta.as_ref().and_then(|m| m.correlation_id.clone());
            let event = angzarr_embedded::angzarr_router::page_event(page)
                .and_then(&decode)
                .ok_or_else(|| store_unreadable(whose))?;
            read.push((event, at, belongs));
        }
        Ok(read)
    }

    /// What the session `session` has recorded, in order, with when.
    async fn session_events(
        &self,
        session: &str,
    ) -> Result<Vec<(SessionEvent, i64)>, WorkerFailure> {
        self.stream(
            worker_rules::session_of(session),
            "session",
            worker_rules::session_root(session),
            |any| SessionEvent::from_any(any).ok(),
        )
        .await
    }

    /// As [`Keeper::session_events`], with the command that each event belongs to.
    async fn session_events_caused(&self, session: &str) -> Result<Vec<Caused>, WorkerFailure> {
        self.stream_caused(
            worker_rules::session_of(session),
            "session",
            worker_rules::session_root(session),
            |any| SessionEvent::from_any(any).ok(),
        )
        .await
    }

    /// What the worker has recorded, in order.
    async fn worker_events(&self, worker: &str) -> Result<Vec<WorkerEvent>, WorkerFailure> {
        Ok(self
            .stream(worker, "worker", worker_rules::worker_root(worker), |any| {
                WorkerEvent::from_any(any).ok()
            })
            .await?
            .into_iter()
            .map(|(e, _)| e)
            .collect())
    }

    /// The number of the worker's present session: nought when it has none.
    async fn present_session(&self, worker: &str) -> Result<u32, WorkerFailure> {
        let events = self.worker_events(worker).await?;
        Ok(worker_v2::default_worker::DefaultWorker::folded(events).session())
    }

    /// Resumes the worker that she types into, and answers with the run that her command serves once its start is made, or why it was
    /// refused. A worker whose session lives is refused at once, saying since when and where, and how to follow it: the door reads the
    /// session, which is the one that decides it; a resume that crosses with a start changes nothing.
    /// What must hold before a resume is sent: the worker's directory is there, and no run lives (one that is being ended is waited for, and
    /// said). Gives how many starts the present session has had, and the notes for the person.
    async fn ready_to_resume(
        &self,
        worker: &str,
        say: Option<&Say>,
    ) -> Result<(usize, Vec<String>), WorkerFailure> {
        // She works in the directory that the worker has, wherever she resumes from: if that is gone, nothing is started and the refusal
        // names it.
        if let Some(own) = self
            .views
            .workers()
            .await
            .map_err(unavailable)?
            .into_iter()
            .find(|w| w.name == worker && !w.directory.is_empty())
        {
            if !self
                .fs
                .exists(std::path::Path::new(&own.directory))
                .unwrap_or(true)
            {
                return Err(refusal(
                    "directory-gone",
                    "make the directory again and resume it",
                    worker,
                    vec![own.directory],
                ));
            }
        }
        let mut notes = Vec::new();
        let mut told = false;
        let mut before = 0;
        // A session that has a run that lives is in use. A run whose runner is gone (the lock is free) is being settled: the start waits for
        // that, a little while, and says so; a runner that holds its lock is a worker that is in use, and is told so at once.
        let patient = tokio::time::Instant::now() + IN_USE_WITHIN;
        let mut changed = self.views.watch();
        loop {
            let n = self.present_session(worker).await?;
            if n == 0 {
                break;
            }
            let session = worker_ports_session(worker, n);
            let events = self.session_events(&session).await?;
            let state = DefaultSession::folded(events.iter().map(|(e, _)| e.clone()));
            let gone = self.runners.lock_is_free(&session);
            // A worker whose runner lives and whose run is not being ended is in use, and is told so at once: a run that is being ended is
            // not in use, and is not refused.
            // A start whose command is still there (its call is open until the runner takes the lock) is not lost, whatever the lock says: the
            // lock is free because the runner has not begun.

            let until = if gone && !self.claims.is_open(&latest_run_of(&events)) {
                patient
            } else {
                tokio::time::Instant::now()
            };
            if state.in_use() && tokio::time::Instant::now() >= until {
                let since = events
                    .iter()
                    .rev()
                    .find(|(e, _)| is_start(e))
                    .map_or(0, |(_, at)| *at);
                return Err(WorkerFailure::Refused(Box::new(WorkerRefusal {
                    code: "worker-in-use".to_owned(),
                    advice: format!("follow it with ctxloom worker transcript watch {worker}, or stop it with ctxloom worker stop {worker}"),
                    worker: worker.to_owned(),
                    names: Vec::new(),
                    since,
                    place: "this machine".to_owned(),
                    detail: String::new(),
                })));
            }
            if state.in_use() {
                if !told {
                    told = true;
                    note_cleanup(say, &mut notes);
                }
                let _ = tokio::time::timeout(Duration::from_secs(1), changed.changed()).await;
                continue;
            }
            if state.run_is_ending() && !told {
                note_cleanup(say, &mut notes);
            }
            // The run before ended with a record that cannot be read, and the worker has not yet been told: it would accept this resume,
            // and the session would start beside a run that was never settled. The worker is waited for, and then refuses it.
            let plain: Vec<SessionEvent> = events.iter().map(|(e, _)| e.clone()).collect();
            // Not bounded by the patience of the wait above: that wait may have used it all (a settling that is slow under load), and a
            // resume that goes on for want of time starts beside a run that cannot be settled. The policy that tells the worker is kept
            // and tried again by angzarr, so the wait ends.
            if damage_not_yet_on_the_worker(&plain, &self.worker_events(worker).await?) {
                let _ = tokio::time::timeout(Duration::from_millis(200), changed.changed()).await;
                continue;
            }
            before = events.iter().filter(|(e, _)| is_start(e)).count();
            break;
        }
        Ok((before, notes))
    }

    /// The start that this call asked for: the first `StartWanted` that belongs to the id of one of its resumes (a policy keeps the
    /// command that began what it sends), with the events that came after it.
    fn ours<'e>(
        events: &'e [Caused],
        sent: &[Uuid],
    ) -> Option<(&'e session::domain::StartWanted, &'e [Caused])> {
        let by_id = |belongs: &Option<Uuid>| belongs.as_ref().is_some_and(|b| sent.contains(b));
        // A start that this call asked for, while a run was ending or being settled, is awaited: the session says so under this call's
        // command, and the start that it then wants is not under it. The latest of its resumes is the one that counts: an earlier one
        // was over, or was made anew.
        let awaited = events.iter().rposition(|(e, _, belongs)| {
            matches!(e, SessionEvent::StartAwaited(_)) && by_id(belongs)
        });
        let from = awaited.map_or(0, |i| i + 1);
        let mut found = events
            .iter()
            .enumerate()
            .skip(from)
            .filter_map(|(i, (e, _, belongs))| match e {
                SessionEvent::StartWanted(w) if awaited.is_some() || by_id(belongs) => {
                    Some((w, &events[i + 1..]))
                }
                _ => None,
            });
        if awaited.is_some() {
            found.next()
        } else {
            found.last()
        }
    }

    /// The run that a resume is about to make has no start yet, so no runner of it has written of itself: a record of the lock that names
    /// it was written early (by a hook, for a run that never began), and is taken away before the start is made and looked at.
    fn forget_early_record(&self, session: &str, events: &[SessionEvent]) {
        self.runners
            .forget_stale_record(session, &next_run_of(session, events));
    }

    /// Whether the session awaits a start under the id of one of this call's resumes: that is an answer, waited for and not asked again.
    fn awaits(events: &[Caused], sent: &[Uuid]) -> bool {
        events.iter().any(|(e, _, belongs)| {
            matches!(e, SessionEvent::StartAwaited(_))
                && belongs.as_ref().is_some_and(|b| sent.contains(b))
        })
    }

    /// [`Keeper::awaited_then_voided`], with the place of the runners' log where the host knows it.
    fn voided(
        &self,
        worker: &str,
        session: &str,
        events: &[Caused],
        sent: &[Uuid],
    ) -> Option<WorkerFailure> {
        let log = self.runners.runner_log(session);
        Self::awaited_then_voided(worker, events, sent, log.as_deref())
    }

    /// A start that this call's resume found the run before still ending, so the session awaits it, and that a stop or a close then
    /// voided: no start comes for it, and its command is answered as for a start that was voided while it was made.
    fn awaited_then_voided(
        worker: &str,
        events: &[Caused],
        sent: &[Uuid],
        log: Option<&str>,
    ) -> Option<WorkerFailure> {
        let by_id = |belongs: &Option<Uuid>| belongs.as_ref().is_some_and(|b| sent.contains(b));
        // The last of this call's: a repeat awaits again, and a start that the first await had is not the second's.
        let at = events.iter().rposition(|(e, _, belongs)| {
            matches!(e, SessionEvent::StartAwaited(_)) && by_id(belongs)
        })?;
        let after = &events[at + 1..];
        if after.iter().any(|(e, _, _)| is_start(e)) {
            return None;
        }
        // The run that was awaited ended with a record that cannot be read: no start comes for it, and the worker is held until the
        // record is set aside.
        if after
            .iter()
            .any(|(e, _, _)| matches!(e, SessionEvent::RunEnded(r) if r.store_damaged))
        {
            return Some(store_is_damaged(worker));
        }
        // The session gave up on the run before: its old agent still runs where ctxloom cannot end it, and nothing starts beside it.
        if let Some(given_up) = after.iter().find_map(|(e, _, _)| match e {
            SessionEvent::SessionGivenUp(g) => Some(g),
            _ => None,
        }) {
            use session::domain::GiveUpWhy;
            // Why a runner vanished stands in its log, where the runner says it; the person is told where.
            let see = log.map_or_else(String::new, |log| format!(" (the reason stands in {log})"));
            let (code, advice) = match given_up.why {
                GiveUpWhy::OldAgentRuns => (
                    "old-agent-runs",
                    "resume it again once the old agent is gone".to_owned(),
                ),
                GiveUpWhy::RunnerKeptVanishing => (
                    "session-given-up",
                    format!("its runner kept vanishing{see}: resume it again to try once more"),
                ),
                _ => (
                    "session-given-up",
                    format!("its agent kept ending{see}: resume it again to try once more"),
                ),
            };
            return Some(WorkerFailure::Refused(Box::new(WorkerRefusal {
                code: code.to_owned(),
                advice,
                worker: worker.to_owned(),
                names: Vec::new(),
                since: 0,
                place: String::new(),
                detail: given_up.r#where.clone(),
            })));
        }
        if let Some(closed) = closed_before_started(worker, after) {
            return Some(closed);
        }
        after
            .iter()
            .any(|(e, _, _)| matches!(e, SessionEvent::StopAsked(_)))
            .then(|| {
                refusal(
                    "stopped-before-started",
                    "resume it to start it",
                    worker,
                    vec![],
                )
            })
    }

    /// Whether a start of this call's that was made is over: its run was ended, or its runner was found gone, and nothing says that the
    /// person wanted it so (a stop or a close after it is an answer of its own). Such a start is not answered as if it ran: it is made
    /// anew.
    fn is_over(ours: &session::domain::StartWanted, after: &[Caused]) -> bool {
        let made = after.iter().any(|(e, _, _)| match e {
            SessionEvent::StartMade(m) => !m.again && m.launch.run == ours.run,
            _ => false,
        });
        let gone = after.iter().any(|(e, _, _)| match e {
            SessionEvent::RunEnded(r) => r.run == ours.run,
            SessionEvent::RunnerLost(l) => l.run == ours.run,
            _ => false,
        });
        let wanted_so = after.iter().any(|(e, _, _)| {
            matches!(
                e,
                SessionEvent::StopAsked(_)
                    | SessionEvent::SessionEnded(_)
                    | SessionEvent::EndAsked(_)
            )
        });
        made && gone && !wanted_so
    }

    /// A start of its own that is over is no answer: the resume is made anew, once for each such run, under an id of its own.
    fn unless_over<'e>(
        mine: Option<(&'e session::domain::StartWanted, &'e [Caused])>,
        n: u32,
        remade: &mut Vec<String>,
        sent_for: &mut Vec<u32>,
        resent: &mut u32,
    ) -> Option<(&'e session::domain::StartWanted, &'e [Caused])> {
        match mine {
            Some((ours, after)) if Self::is_over(ours, after) => {
                if !remade.contains(&ours.run) {
                    remade.push(ours.run.clone());
                    sent_for.retain(|s| *s != n);
                    *resent += 1;
                }
                None
            }
            other => other,
        }
    }

    /// What a start that is this call's has come to: her command's run, or why there is none; `None` while it is being made.
    #[allow(clippy::too_many_arguments)]
    async fn answer_of_own(
        &self,
        worker: &str,
        session: &str,
        number: u32,
        ours: &session::domain::StartWanted,
        after: &[Caused],
        plain: &[SessionEvent],
        notes: &mut Vec<String>,
        recorded: &mut Vec<String>,
    ) -> Option<Result<WorkerDone, WorkerFailure>> {
        // A close that came after the start was wanted ends it, whether or not the start was made by then: her command has nothing to
        // run for.
        if let Some(closed) = closed_before_started(worker, after) {
            return Some(Err(closed));
        }
        let made = after.iter().find_map(|(e, _, _)| match e {
            SessionEvent::StartMade(m) if !m.again && m.launch.run == ours.run => Some(m.clone()),
            _ => None,
        });
        if let Some(made) = made {
            // What of the role is not as it was at the start before is told.
            match self.start_before(worker, number, plain, &ours.run).await {
                Ok(Some(earlier)) => {
                    notes.extend(session_app::changes(&earlier.launch, &made.launch));
                }
                Ok(None) => {}
                Err(failure) => return Some(Err(failure)),
            }
            notes.extend(made.launch.missing.clone());
            return Some(Ok(WorkerDone {
                worker: worker.to_owned(),
                recorded: std::mem::take(recorded),
                run: Some(RunPlace {
                    session: session.to_owned(),
                    run: ours.run.clone(),
                    record: self.keys.record_path(&ours.run),
                    notes: std::mem::take(notes),
                }),
                ..WorkerDone::default()
            }));
        }
        let refused = after.iter().find_map(|(e, _, _)| match e {
            SessionEvent::StartRefused(r) if r.run == ours.run => Some(r.clone()),
            _ => None,
        });
        if let Some(refused) = refused {
            return Some(Err(refused_start(worker, &refused)));
        }
        // A stop that came while the start was being made voids it: nothing is made for it any more.
        after
            .iter()
            .any(|(e, _, _)| matches!(e, SessionEvent::StopAsked(_)))
            .then(|| {
                Err(refusal(
                    "stopped-before-started",
                    "resume it to start it",
                    worker,
                    vec![],
                ))
            })
    }

    /// Sent, and the session holds a start that is not this call's and has no end yet (neither refused nor over by the end of its run):
    /// the worker is in use by another start.
    fn in_use_by_another(
        worker: &str,
        events: &[Caused],
        plain: &[SessionEvent],
        sent: &[Uuid],
    ) -> Option<WorkerFailure> {
        let open_start = plain.iter().any(|e| match e {
            SessionEvent::StartWanted(w) => !plain.iter().any(|o| match o {
                SessionEvent::RunEnded(r) => r.run == w.run,
                SessionEvent::StartRefused(r) => r.run == w.run,
                _ => false,
            }),
            _ => false,
        });
        // Another terminal's start that waits for the run before (its runner is gone and settling) holds the worker as a start does: until a
        // start is made for it, it is refused, or a stop comes, or the run that it waited for ended with a record that cannot be read (no start comes for it). Only a wait that was recorded before this call's own holds it: the session
        // makes one start for the awaits it has, the first one's, and the later one is the one that is told the worker is in use.
        let own_await = events.iter().rposition(|(e, _, belongs)| {
            matches!(e, SessionEvent::StartAwaited(_))
                && belongs.as_ref().is_some_and(|b| sent.contains(b))
        });
        let awaiting = events[..own_await.unwrap_or(events.len())]
            .iter()
            .rposition(|(e, _, belongs)| {
                matches!(e, SessionEvent::StartAwaited(_))
                    && !belongs.as_ref().is_some_and(|b| sent.contains(b))
            })
            .is_some_and(|at| {
                !plain[at + 1..].iter().any(|e| {
                    matches!(
                        e,
                        SessionEvent::StartWanted(_)
                            | SessionEvent::StartRefused(_)
                            | SessionEvent::StopAsked(_)
                            | SessionEvent::SessionEnded(_)
                            | SessionEvent::SessionGivenUp(_)
                    ) || matches!(e, SessionEvent::RunEnded(r) if r.store_damaged)
                        || closes(e)
                })
            });
        let busy = open_start && DefaultSession::folded(plain.iter().cloned()).in_use();
        if !(busy || awaiting) {
            return None;
        }
        let since = events
            .iter()
            .rev()
            .find(|(e, _, _)| is_start(e))
            .map_or(0, |(_, at, _)| *at);
        Some(WorkerFailure::Refused(Box::new(WorkerRefusal {
            code: "worker-in-use".to_owned(),
            advice: format!("follow it with ctxloom worker transcript watch {worker}, or stop it with ctxloom worker stop {worker}"),
            worker: worker.to_owned(),
            names: Vec::new(),
            since,
            place: "this machine".to_owned(),
            detail: String::new(),
        })))
    }

    /// The start that this one is compared with: the last that the session `n` made earlier, or, where it made none (the session that a
    /// clear began), the last of the session before.
    async fn start_before(
        &self,
        worker: &str,
        n: u32,
        events: &[SessionEvent],
        run: &str,
    ) -> Result<Option<session::domain::StartMade>, WorkerFailure> {
        let last = |events: &[SessionEvent]| {
            events.iter().rev().find_map(|e| match e {
                SessionEvent::StartMade(m) if m.launch.run != run => Some(m.clone()),
                _ => None,
            })
        };
        if let Some(found) = last(events) {
            return Ok(Some(found));
        }
        // A session that a clear began made none: the last of the sessions before it, as far back as there is one (two clears in a row
        // leave a session between that made none either).
        for earlier in (1..n).rev() {
            let before = self
                .session_events(&worker_ports_session(worker, earlier))
                .await?;
            let before: Vec<SessionEvent> = before.into_iter().map(|(e, _)| e).collect();
            if let Some(found) = last(&before) {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Whether the session that the worker has now holds a start that the call with the resume id `first_id` asked for.
    async fn is_repeat(&self, worker: &str, first_id: &Uuid) -> Result<bool, WorkerFailure> {
        let first = self.present_session(worker).await?;
        Ok(first > 0
            && Self::ours(
                &self
                    .session_events_caused(&worker_ports_session(worker, first))
                    .await?,
                std::slice::from_ref(first_id),
            )
            .is_some())
    }

    async fn start_own(
        &self,
        call: &CallId,
        worker: &str,
        may_miss: bool,
        mut recorded: Vec<String>,
        say: Option<&Say>,
    ) -> Result<WorkerDone, WorkerFailure> {
        // A start belongs to one call: what this call's resume recorded is what it waits for. A repeat of the call (the daemon was
        // killed between the record and the answer) finds its own start again; any other call finds a start that is not its own.
        let first_id = command(call, "resume");
        let repeat = self.is_repeat(worker, &first_id).await?;
        let mut notes = Vec::new();
        if !repeat {
            notes = self.ready_to_resume(worker, say).await?.1;
        }
        let moments = Arc::clone(&self.moments);
        let _ = tokio::task::spawn_blocking(move || moments.reached(BEFORE_RESUME)).await;
        let first = self.present_session(worker).await?;
        let mut sent: Vec<Uuid> = Vec::new();
        let mut sent_for: Vec<u32> = Vec::new();
        let (mut last_sent, mut resent, mut remade) =
            (None::<std::time::Instant>, 0u32, Vec::<String>::new());
        let mut changed = self.views.watch();
        loop {
            let n = self.present_session(worker).await?;
            let session = worker_ports_session(worker, n);
            let events = if n == 0 {
                Vec::new()
            } else {
                self.session_events_caused(&session).await?
            };
            let plain: Vec<SessionEvent> = events.iter().map(|(e, _, _)| e.clone()).collect();
            let over = ended(&plain);
            let mine = Self::ours(&events, &sent).or_else(|| {
                // A repeat that has not sent yet: its own id of the first resume is already on record.
                Self::ours(&events, std::slice::from_ref(&first_id))
            });
            let mine = Self::unless_over(mine, n, &mut remade, &mut sent_for, &mut resent);
            let all_sent: Vec<Uuid> = sent.iter().cloned().chain([first_id.clone()]).collect();
            if mine.is_none() {
                if let Some(voided) = self.voided(worker, &session, &events, &all_sent) {
                    return Err(voided);
                }
            }
            // A resume that the session refused as in use (its run was still being ended when it came) records nothing: after a moment of
            // seeing no start that it has caused, and no start of another's, the session is asked again, under an id of its own.
            let again = mine.is_none()
                && !Self::awaits(&events, &all_sent)
                && sent_for.contains(&n)
                && !over
                && last_sent.is_some_and(|at| at.elapsed() >= ASK_AGAIN)
                && !DefaultSession::folded(plain.iter().cloned()).in_use();
            if again {
                sent_for.retain(|s| *s != n);
                resent += 1;
            }
            if mine.is_none() && !sent_for.contains(&n) && !over && read_for_a_resume(n, &plain) {
                let wanted = plain.iter().filter(|e| is_start(e)).count();
                // The resume is sent once for each session that is the worker's present one: a clear that crosses with it ends the
                // session that the resume was for, and the worker's next session is asked again.
                if n == first || wanted == 0 {
                    self.forget_early_record(&session, &plain);
                    sent_for.push(n);
                    let id = if sent_for.len() == 1 && resent == 0 {
                        first_id.clone()
                    } else {
                        command(call, &format!("resume/{n}/{resent}"))
                    };
                    last_sent = Some(std::time::Instant::now());
                    sent.push(id.clone());
                    let resumed = match self
                        .client()
                        .resume_worker(root(worker))
                        .may_miss(may_miss)
                        .send_with(angzarr_embedded::SendOptions::new(id).within(LIMIT))
                        .await
                        .map_err(unavailable)?
                    {
                        Answer::Accepted(a) => a.events().map_err(unavailable)?,
                        Answer::Refused(r) => return Err(refused_resume(&r, worker)),
                    };
                    recorded.extend(self::recorded(&resumed));
                    continue;
                }
            }
            if let Some((ours, after)) = mine {
                if let Some(answer) = self
                    .answer_of_own(
                        worker,
                        &session,
                        n,
                        ours,
                        after,
                        &plain,
                        &mut notes,
                        &mut recorded,
                    )
                    .await
                {
                    return answer;
                }
            } else if !sent_for.is_empty() && !over {
                if let Some(refused) = Self::in_use_by_another(worker, &events, &plain, &all_sent) {
                    return Err(refused);
                }
            }
            // A change of the views is a change somewhere: the look is made again. A backstop of a second looks once more if the views said
            // nothing (a projection that is behind).
            let _ = tokio::time::timeout(Duration::from_secs(1), changed.changed()).await;
        }
    }

    /// Reaches [`RECORDED_ASK`] once the worker's session has the ask of a stop or a clear on record (it comes by a policy, a little after
    /// the worker's own answer), so that a test holds the call there and lets a start go on only after the ask is recorded. A session
    /// that records none within a few seconds is passed by: the answer does not wait for it.
    async fn recorded_ask(&self, worker: &str, asked: impl Fn(&SessionEvent) -> bool) {
        let mut changed = self.views.watch();
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < until {
            // A stream that cannot be read is not waited for: the call goes on and meets the same fault where it reads for its answer.
            let Ok(n) = self.present_session(worker).await else {
                break;
            };
            let events = if n == 0 {
                Vec::new()
            } else {
                match self.session_events(&worker_ports_session(worker, n)).await {
                    Ok(events) => events,
                    Err(_) => break,
                }
            };
            let state = DefaultSession::folded(events.iter().map(|(e, _)| e.clone()));
            // A session that has no start or run to end records no ask of this kind that is worth waiting for.
            if events.iter().any(|(e, _)| asked(e)) || !(state.in_use() || state.run_is_ending()) {
                break;
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), changed.changed()).await;
        }
        let moments = Arc::clone(&self.moments);
        let _ = tokio::task::spawn_blocking(move || moments.reached(RECORDED_ASK)).await;
    }

    /// The person stops the worker: answered when its run is over, or when its time to end is.
    async fn stop(
        &self,
        call: &CallId,
        worker: &str,
        person: Caller,
    ) -> Result<WorkerDone, WorkerFailure> {
        let worker = worker.to_owned();
        let call = call.clone();
        let stop_within = (self.stop_wait)();
        let until = self
            .now()
            .checked_add(stop_within)
            .unwrap_or(Timestamp::MAX);
        let had_run = self
            .present_state(&worker)
            .await?
            .is_some_and(|s| s.in_use() || s.run_is_ending());
        match self
            .client()
            .stop_worker(root(&worker))
            .caller(person)
            .until(until)
            .send_with(angzarr_embedded::SendOptions::new(command(&call, "stop")).within(LIMIT))
            .await
            .map_err(unavailable)?
        {
            Answer::Accepted(a) => {
                self.recorded_ask(&worker, |e| matches!(e, SessionEvent::StopAsked(_)))
                    .await;
                let mut stopped = done(&worker, &a.events().map_err(unavailable)?)?;
                stopped.had_run = had_run;
                // The stop is over when its run is: the person's command says so when it is.
                stopped.over = !had_run
                    || self
                        .until_no_run(&worker, stop_within + Duration::from_secs(10))
                        .await?;
                Ok(stopped)
            }
            Answer::Refused(r) => Err(refused_stop(&r, &worker)),
        }
    }

    /// The person clears the worker: its run ends with its turn, and its next conversation begins empty.
    async fn clear(
        &self,
        call: &CallId,
        worker: &str,
        person: Caller,
    ) -> Result<WorkerDone, WorkerFailure> {
        let worker = worker.to_owned();
        let call = call.clone();
        match self
            .client()
            .clear_worker(root(&worker))
            .caller(person)
            .send_with(angzarr_embedded::SendOptions::new(command(&call, "clear")).within(LIMIT))
            .await
            .map_err(unavailable)?
        {
            Answer::Accepted(a) => {
                self.recorded_ask(&worker, |e| matches!(e, SessionEvent::ClearAsked(_)))
                    .await;
                let mut cleared = done(&worker, &a.events().map_err(unavailable)?)?;
                cleared.had_run = self
                    .present_state(&worker)
                    .await?
                    .is_some_and(|s| s.in_use() || s.run_is_ending());
                Ok(cleared)
            }
            Answer::Refused(r) => Err(refused_clear(&r, &worker)),
        }
    }

    /// The person closes the worker, with its children if she says so.
    async fn close(
        &self,
        call: &CallId,
        worker: &str,
        with_children: bool,
        person: Caller,
    ) -> Result<WorkerDone, WorkerFailure> {
        let worker = worker.to_owned();
        let call = call.clone();
        let stop_within = (self.stop_wait)();
        let until = self
            .now()
            .checked_add(stop_within)
            .unwrap_or(Timestamp::MAX);
        match self
            .client()
            .close_worker(root(&worker))
            .name(worker.clone())
            .caller(person)
            .with_children(with_children)
            .until(until)
            .send_with(angzarr_embedded::SendOptions::new(command(&call, "close")).within(LIMIT))
            .await
            .map_err(unavailable)?
        {
            Answer::Accepted(a) => {
                self.recorded_ask(&worker, |e| matches!(e, SessionEvent::EndAsked(_)))
                    .await;
                done(&worker, &a.events().map_err(unavailable)?)
            }
            Answer::Refused(r) => Err(refused_close(&r, &worker)),
        }
    }

    async fn run(
        &self,
        call: CallId,
        what: WorkerCall,
        say: Option<&Say>,
    ) -> Result<WorkerDone, WorkerFailure> {
        let matter = self.matter.borrow().clone();
        if let Some(why) = matter {
            return Err(unavailable(why));
        }
        let person = Caller {
            person: true,
            worker: String::new(),
        };
        match what {
            WorkerCall::Open {
                role,
                title,
                directory,
                may_miss,
            } => {
                self.open(
                    &call,
                    &role,
                    &title,
                    &directory.display().to_string(),
                    may_miss,
                )
                .await
            }
            WorkerCall::Run {
                role,
                title,
                directory,
                may_miss,
            } => {
                let opened = self
                    .open(
                        &call,
                        &role,
                        &title,
                        &directory.display().to_string(),
                        may_miss,
                    )
                    .await?;
                self.start_own(&call, &opened.worker, may_miss, opened.recorded, say)
                    .await
            }
            WorkerCall::List => Ok(WorkerDone {
                lines: self.lines().await?,
                ..WorkerDone::default()
            }),
            WorkerCall::Show { worker } => Ok(WorkerDone {
                worker: worker.clone(),
                shown: Some(self.shown(&worker).await?),
                ..WorkerDone::default()
            }),
            WorkerCall::Resume { worker, may_miss } if self.is_own(&worker).await? => {
                self.start_own(&call, &worker, may_miss, Vec::new(), say)
                    .await
            }
            WorkerCall::Resume { worker, may_miss } => {
                match self
                    .client()
                    .resume_worker(root(&worker))
                    .may_miss(may_miss)
                    .send_with(
                        angzarr_embedded::SendOptions::new(command(&call, "resume")).within(LIMIT),
                    )
                    .await
                    .map_err(unavailable)?
                {
                    Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
                    Answer::Refused(r) => Err(refused_resume(&r, &worker)),
                }
            }
            WorkerCall::Send { worker, text, way } => self.send(&call, worker, text, &way).await,
            WorkerCall::Stop { worker } => self.stop(&call, &worker, person).await,
            WorkerCall::Clear { worker } => self.clear(&call, &worker, person).await,
            WorkerCall::Close {
                worker,
                with_children,
            } => self.close(&call, &worker, with_children, person).await,
            WorkerCall::SetStoreAside { worker } => {
                match self
                    .client()
                    .set_store_aside(root(&worker))
                    .send_with(
                        angzarr_embedded::SendOptions::new(command(&call, "aside")).within(LIMIT),
                    )
                    .await
                    .map_err(unavailable)?
                {
                    Answer::Accepted(a) => {
                        let asked = done(&worker, &a.events().map_err(unavailable)?);
                        // The record is moved by a reactor after the ask is on record: the answer comes when that is told, so that the
                        // resume that she types next is not refused for a damage that is already mended.
                        self.until_aside_told(&worker).await?;
                        asked
                    }
                    Answer::Refused(r) => Err(refused_aside(&r, &worker)),
                }
            }
        }
    }
}

/// Where a call speaks before it answers.
type Say = futures::channel::mpsc::UnboundedSender<String>;

/// The note that a start which waits for the run before gives: said at once where the call can speak, else kept for the answer.
fn note_cleanup(say: Option<&Say>, notes: &mut Vec<String>) {
    let note = "the run before is being cleaned up: this start waits for it".to_owned();
    match say {
        Some(say) if say.unbounded_send(note.clone()).is_ok() => {}
        _ => notes.push(note),
    }
}

impl WorkerKeeper for Keeper {
    fn keep_start(
        &self,
        place: RunPlace,
        hung_up: BoxFuture<'static, ()>,
    ) -> BoxFuture<'static, ()> {
        // Her command is here: the watch's grace for a start that it found when the daemon began is over. The call is counted when this
        // is called, before the answer that names the run is sent (not when the future is first polled), so that a call that breaks at
        // that moment knows the other.
        let open = self.claims.open_call(&place.run);
        let (app, runners) = (Arc::clone(&self.app), Arc::clone(&self.runners));
        Box::pin(async move {
            let mut hung_up = hung_up;
            // The lock is looked at as the lock watch looks at it: the file that the runner writes of itself tells that it was taken.
            while !runners.runner_took_lock(&place.session, &place.run) {
                tokio::select! {
                    () = &mut hung_up => {
                        // A call that breaks while another of the same run is open (the command repeated it) says nothing: the start is
                        // the repeat's. Whether it is the last is decided as it leaves, under one lock, so that two that break together
                        // are not each the other's reason to be silent. A command that took the lock and went after that is a lost
                        // runner, found by the lock watch.
                        if open.leave() && !runners.runner_took_lock(&place.session, &place.run) {
                            let id = format!("{}/never-came", place.run);
                            crate::lock_watch::record_gone(&app, &place.session, &place.run, &id).await;
                        }
                        return;
                    }
                    () = tokio::time::sleep(crate::lock_watch::TOOK_LOOK) => {}
                }
            }
        })
    }

    fn call(
        &self,
        call: CallId,
        what: WorkerCall,
    ) -> BoxFuture<'_, Result<WorkerDone, WorkerFailure>> {
        Box::pin(self.run(call, what, None))
    }

    fn call_saying(
        &self,
        call: CallId,
        what: WorkerCall,
        say: Say,
    ) -> BoxFuture<'_, Result<WorkerDone, WorkerFailure>> {
        Box::pin(async move { self.run(call, what, Some(&say)).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_that_a_typed_clear_began_has_its_age_from_its_opening() {
        use session::domain::{SessionOpened, StartWanted};
        use words_v2::domain::{Kind, Opening, Setup, StartWhy};
        let opening = Opening {
            name: "w.1".into(),
            worker: "w".into(),
            kind: Kind::Own,
            role: "r".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: "/p".into(),
            directory: "/p".into(),
            own_directory: false,
            branch: String::new(),
        };
        let setup = Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        };
        let opened = (
            SessionEvent::SessionOpened(SessionOpened {
                request: String::new(),
                opening: opening.clone(),
                setup: setup.clone(),
                yes: false,
                may_miss: false,
                sleeps: false,
                run_goes_on: "w.1.1".into(),
            }),
            77,
        );
        assert_eq!(since_of(std::slice::from_ref(&opened)), 77);
        let wanted = (
            SessionEvent::StartWanted(StartWanted {
                for_message: false,
                again: false,
                run: "w.1.2".into(),
                why: StartWhy::Resume,
                opening,
                setup,
                yes: false,
                may_miss: false,
                conversation: String::new(),
                resumes_cut_turn: false,
                until: Default::default(),
            }),
            90,
        );
        assert_eq!(
            since_of(&[opened, wanted]),
            90,
            "the start that it last wanted is the age"
        );
        assert_eq!(since_of(&[]), 0);
    }

    #[test]
    fn a_start_that_is_wanted_once_more_is_no_new_start_for_the_age_or_the_run_lines() {
        use session::domain::StartWanted;
        use words_v2::domain::{Kind, Opening, Setup, StartWhy};
        let opening = Opening {
            name: "w.1".into(),
            worker: "w".into(),
            kind: Kind::Own,
            role: "r".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: "/p".into(),
            directory: "/p".into(),
            own_directory: false,
            branch: String::new(),
        };
        let wanted = |again: bool, run: &str| {
            SessionEvent::StartWanted(StartWanted {
                again,
                run: run.into(),
                why: StartWhy::Resume,
                opening: opening.clone(),
                setup: Setup {
                    program: String::new(),
                    model: String::new(),
                    effort: String::new(),
                },
                yes: false,
                may_miss: false,
                conversation: String::new(),
                resumes_cut_turn: false,
                until: Default::default(),
                for_message: false,
            })
        };
        let first = wanted(false, "w.1.1");
        let once_more = wanted(true, "w.1.1");
        assert_eq!(
            since_of(&[(first.clone(), 90), (once_more.clone(), 500)]),
            90,
            "the renewal is no new age"
        );
        assert_eq!(
            [first, once_more].iter().filter(|e| is_start(e)).count(),
            1,
            "the renewal is no second start"
        );
    }

    #[test]
    fn a_second_awaited_start_is_looked_at_from_its_own_await_and_not_from_the_first() {
        use session::domain::{StartAwaited, StartWanted, StopAsked};
        use words_v2::domain::{Kind, Opening, Setup, StartWhy};
        let (first, second) = (Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
        let awaited = || {
            SessionEvent::StartAwaited(StartAwaited {
                for_message: false,
                why: StartWhy::Resume,
                yes: false,
                may_miss: false,
            })
        };
        let wanted = SessionEvent::StartWanted(StartWanted {
            for_message: false,
            again: false,
            run: "w.1.1".into(),
            why: StartWhy::Resume,
            opening: Opening {
                name: "w.1".into(),
                worker: "w".into(),
                kind: Kind::Own,
                role: "r".into(),
                orchestrator: String::new(),
                orchestrator_in_container: false,
                project: "/p".into(),
                directory: "/p".into(),
                own_directory: false,
                branch: String::new(),
            },
            setup: Setup {
                program: String::new(),
                model: String::new(),
                effort: String::new(),
            },
            yes: false,
            may_miss: false,
            conversation: String::new(),
            resumes_cut_turn: false,
            until: Default::default(),
        });
        let stopped = SessionEvent::StopAsked(StopAsked {
            run: "w.1.1".into(),
            until: Default::default(),
        });
        let events: Vec<Caused> = vec![
            (awaited(), 1, Some(first.clone())),
            (wanted, 2, None),
            (awaited(), 3, Some(second.clone())),
            (stopped, 4, None),
        ];
        let told = Keeper::awaited_then_voided("w", &events, &[first, second], None)
            .expect("the second await was voided by the stop, whatever the first one had");
        let WorkerFailure::Refused(r) = told else {
            panic!("a refusal: {told:?}");
        };
        assert_eq!(r.code, "stopped-before-started");
    }

    #[test]
    fn the_start_that_awaited_first_is_the_one_that_holds_the_worker_and_the_later_one_is_refused()
    {
        use session::domain::StartAwaited;
        use words_v2::domain::StartWhy;
        let (mine, other) = (Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
        let awaited = |by: &Uuid| {
            (
                SessionEvent::StartAwaited(StartAwaited {
                    for_message: false,
                    why: StartWhy::Resume,
                    yes: false,
                    may_miss: false,
                }),
                1,
                Some(by.clone()),
            )
        };
        let judged = |events: Vec<Caused>| {
            let plain: Vec<SessionEvent> = events.iter().map(|(e, _, _)| e.clone()).collect();
            Keeper::in_use_by_another("w", &events, &plain, std::slice::from_ref(&mine))
        };
        assert!(
            judged(vec![awaited(&other), awaited(&mine)]).is_some(),
            "another's await came first: it holds the worker"
        );
        assert!(
            judged(vec![awaited(&mine), awaited(&other)]).is_none(),
            "this call's await came first: the later one of another is the one that is refused, not this"
        );
    }

    #[test]
    fn a_wait_whose_run_ended_with_a_damaged_record_holds_no_worker_against_the_next_resume() {
        use session::domain::{Cause, RunEnded, StartAwaited};
        use words_v2::domain::{Ending, StartWhy};
        let (mine, earlier) = (Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
        let awaited = (
            SessionEvent::StartAwaited(StartAwaited {
                for_message: false,
                why: StartWhy::Resume,
                yes: false,
                may_miss: false,
            }),
            1,
            Some(earlier.clone()),
        );
        let ended = |damaged: bool| {
            (
                SessionEvent::RunEnded(RunEnded {
                    run: "w.1.1".into(),
                    how: Ending::Stopped,
                    code: 0,
                    signal: 0,
                    cause: Cause::Crash,
                    when: Timestamp::UNIX_EPOCH,
                    turn_cut: false,
                    plans: false,
                    next_try: Timestamp::UNIX_EPOCH,
                    store_damaged: damaged,
                    unreadable: String::new(),
                    turn_completed: false,
                    problem: String::new(),
                }),
                2,
                None,
            )
        };
        let judged = |events: Vec<Caused>| {
            let plain: Vec<SessionEvent> = events.iter().map(|(e, _, _)| e.clone()).collect();
            Keeper::in_use_by_another("w", &events, &plain, std::slice::from_ref(&mine))
        };
        assert!(
            judged(vec![awaited.clone(), ended(false)]).is_some(),
            "a run that ended plainly is followed by the start that was awaited: the worker is held for it"
        );
        assert!(
            judged(vec![awaited, ended(true)]).is_none(),
            "no start follows a run that ended with a damaged record: nothing holds the worker"
        );
    }

    #[test]
    fn a_resume_waits_while_the_damage_that_the_session_has_is_not_yet_on_the_worker() {
        use session::domain::{Cause, RunEnded, StartWanted};
        use words_v2::domain::Ending;
        use words_v2::domain::{Kind, Opening, Setup, StartWhy};
        use worker_v2::domain::{StoreDamaged, StoreSetAside};
        let wanted = SessionEvent::StartWanted(StartWanted {
            again: false,
            run: "w.1.2".into(),
            why: StartWhy::Resume,
            opening: Opening {
                name: "w.1".into(),
                worker: "w".into(),
                kind: Kind::Own,
                role: "r".into(),
                orchestrator: String::new(),
                orchestrator_in_container: false,
                project: "/p".into(),
                directory: "/p".into(),
                own_directory: false,
                branch: String::new(),
            },
            setup: Setup {
                program: String::new(),
                model: String::new(),
                effort: String::new(),
            },
            yes: false,
            may_miss: false,
            conversation: String::new(),
            resumes_cut_turn: false,
            until: Default::default(),
            for_message: false,
        });
        let ended = |run: &str, damaged: bool| {
            SessionEvent::RunEnded(RunEnded {
                run: run.into(),
                how: Ending::RunnerLost,
                code: 0,
                signal: 0,
                cause: Cause::Crash,
                when: Timestamp::UNIX_EPOCH,
                turn_cut: false,
                plans: false,
                next_try: Timestamp::UNIX_EPOCH,
                store_damaged: damaged,
                unreadable: String::new(),
                turn_completed: false,
                problem: String::new(),
            })
        };
        let damaged = |run: &str| {
            WorkerEvent::StoreDamaged(StoreDamaged {
                run: run.into(),
                ..Default::default()
            })
        };
        let aside = WorkerEvent::StoreSetAside(StoreSetAside::default());
        assert!(
            damage_not_yet_on_the_worker(&[ended("w.1.1", true)], &[]),
            "the end is recorded, the worker has not heard: wait"
        );
        assert!(
            !damage_not_yet_on_the_worker(&[ended("w.1.1", false)], &[]),
            "a plain end has nothing to wait for"
        );
        assert!(
            !damage_not_yet_on_the_worker(&[ended("w.1.1", true)], &[damaged("w.1.1")]),
            "the worker holds it: it refuses by itself"
        );
        assert!(
            !damage_not_yet_on_the_worker(&[ended("w.1.1", true)], &[damaged("w.1.1"), aside]),
            "set aside: the worker heard, and the resume goes on"
        );
        assert!(
            !damage_not_yet_on_the_worker(&[ended("w.1.1", true), wanted], &[]),
            "a start after the end: the run is another"
        );
    }

    #[test]
    fn a_resume_is_not_sent_into_a_session_whose_opening_is_not_read_yet() {
        use session::domain::StartWanted;
        use words_v2::domain::{Kind, Opening, Setup, StartWhy};
        assert!(
            !read_for_a_resume(2, &[]),
            "an opening not read is not waited past"
        );
        assert!(
            read_for_a_resume(0, &[]),
            "no session is no opening to wait for"
        );
        let wanted = SessionEvent::StartWanted(StartWanted {
            for_message: false,
            again: false,
            run: "w.2.1".into(),
            why: StartWhy::Resume,
            opening: Opening {
                name: "w.2".into(),
                worker: "w".into(),
                kind: Kind::Own,
                role: "r".into(),
                orchestrator: String::new(),
                orchestrator_in_container: false,
                project: "/p".into(),
                directory: "/p".into(),
                own_directory: false,
                branch: String::new(),
            },
            setup: Setup {
                program: String::new(),
                model: String::new(),
                effort: String::new(),
            },
            yes: false,
            may_miss: false,
            conversation: String::new(),
            resumes_cut_turn: false,
            until: Default::default(),
        });
        assert!(read_for_a_resume(2, &[wanted]));
    }

    #[test]
    fn a_wait_whose_session_a_clear_ended_is_not_voided_as_closed_and_one_that_a_close_ended_is() {
        use session::domain::{SessionEnded, StartAwaited};
        use words_v2::domain::StartWhy;
        let mine = Uuid::from_bytes([1; 16]);
        let events = |how: session::domain::EndHow| -> Vec<Caused> {
            vec![
                (
                    SessionEvent::StartAwaited(StartAwaited {
                        for_message: false,
                        why: StartWhy::Resume,
                        yes: false,
                        may_miss: false,
                    }),
                    1,
                    Some(mine.clone()),
                ),
                (
                    SessionEvent::SessionEnded(SessionEnded {
                        how,
                        session: "w.1".into(),
                        run_goes_on: "w.2.1".into(),
                    }),
                    2,
                    None,
                ),
            ]
        };
        let told =
            |how| Keeper::awaited_then_voided("w", &events(how), std::slice::from_ref(&mine), None);
        assert!(
            told(session::domain::EndHow::Cleared).is_none(),
            "a clear ends the session and the worker goes on in the next one: the resume is asked again there"
        );
        assert!(
            told(session::domain::EndHow::Closed).is_some(),
            "a close is for good"
        );
    }

    #[test]
    fn a_start_that_a_clear_ended_is_not_answered_as_closed_and_one_that_a_close_ended_is() {
        use session::domain::{EndHow, SessionEnded};
        let ended = |how| -> Vec<Caused> {
            vec![(
                SessionEvent::SessionEnded(SessionEnded {
                    how,
                    session: "w.1".into(),
                    run_goes_on: "w.2.1".into(),
                }),
                2,
                None,
            )]
        };
        assert!(closed_before_started("w", &ended(EndHow::Cleared)).is_none());
        assert!(closed_before_started("w", &ended(EndHow::Closed)).is_some());
    }

    #[test]
    fn the_advice_of_a_session_that_gave_up_fits_why_it_gave_up() {
        use session::domain::{Cause, GiveUpWhy, SessionGivenUp, StartAwaited};
        use words_v2::domain::StartWhy;
        let id = Uuid::from_bytes([1; 16]);
        let advice_with = |why: GiveUpWhy, log: Option<&str>| {
            let events: Vec<Caused> = vec![
                (
                    SessionEvent::StartAwaited(StartAwaited {
                        for_message: false,
                        why: StartWhy::Resume,
                        yes: false,
                        may_miss: false,
                    }),
                    1,
                    Some(id.clone()),
                ),
                (
                    SessionEvent::SessionGivenUp(SessionGivenUp {
                        run: "w.1.1".into(),
                        since: Default::default(),
                        tries: 3,
                        cause: Cause::Crash,
                        why,
                        r#where: String::new(),
                    }),
                    2,
                    None,
                ),
            ];
            let Some(WorkerFailure::Refused(r)) =
                Keeper::awaited_then_voided("w", &events, std::slice::from_ref(&id), log)
            else {
                panic!("a refusal");
            };
            (r.code, r.advice)
        };
        let advice_of = |why: GiveUpWhy| advice_with(why, None);
        // A person who reads that a runner kept vanishing is told where the reason stands, when the host knows the place.
        let log = "/data/workers/w/runner.log";
        for why in [GiveUpWhy::RunnerKeptVanishing, GiveUpWhy::KeptCrashing] {
            let (code, advice) = advice_with(why, Some(log));
            assert_eq!(code, "session-given-up");
            assert!(advice.contains(log), "{advice}");
            assert!(!advice_with(why, None).1.contains("runner.log"));
        }
        let (code, advice) = advice_of(GiveUpWhy::RunnerKeptVanishing);
        assert_eq!(code, "session-given-up");
        assert!(
            !advice.contains("old agent"),
            "there may be no old agent: {advice}"
        );
        let (code, advice) = advice_of(GiveUpWhy::KeptCrashing);
        assert_eq!(code, "session-given-up");
        assert!(
            !advice.contains("old agent"),
            "there may be no old agent: {advice}"
        );
        let (code, advice) = advice_of(GiveUpWhy::OldAgentRuns);
        assert_eq!(code, "old-agent-runs");
        assert!(advice.contains("old agent"), "{advice}");
    }

    #[test]
    fn the_children_that_stay_open_are_named_without_the_space_that_joined_them() {
        let failure = refused_close(
            &worker_v2::domain::OpenChildren {
                names: "brisk-copper-moth, calm-silver-newt".to_owned(),
            }
            .into(),
            "boss",
        );
        let WorkerFailure::Refused(r) = failure else {
            panic!("a refusal: {failure:?}");
        };
        assert_eq!(r.names, ["brisk-copper-moth", "calm-silver-newt"]);
    }
}
