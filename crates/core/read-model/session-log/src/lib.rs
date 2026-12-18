//! A session's log: one time-ordered list per session of what happened to it, folded from the
//! streams that already record it, and the ONE copy of its transcript (U4b; the session index
//! holds none). Nothing is evicted: the log keeps every entry, and the top view of it
//! ([`VIEW`]) is a limit on what a read shows, never on what is kept.
//!
//! - its lifecycle, from the session stream (started, exited with its
//!   cause, re-hosted, restarted, closed, reopened, a launch that failed);
//! - its asks, from its runs' streams (asked, settled);
//! - its transcript entries, the same typed entries the session index folds
//!   from the capture events ([`Projection`]), each at its
//!   event's recorded instant.
//!
//! Every entry is one `ctxloom.v1.LogEntry`: the daemon's own (lifecycle, ask)
//! and the engine-neutral transcript's alike, naming no session, harp or
//! engine; `seq` is the order the timeline received it, from 0.
//!
//! Held on the projector port like the other read models
//! ([`SessionLogs`]), woken watchers see each change pushed. Started over a projection of
//! its own ([`SessionLogs::stored`]) it keeps each entry as a row written with the fold that
//! made it, restores them at a start and resumes its catch-up from the stored marks, so nothing
//! refolds from sequence 0.

use std::sync::Arc;

use std::collections::{BTreeMap, BTreeSet};

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler, Timestamp};
use daemon_proto::v1::{self, log_ask, log_entry::Entry as Arm, log_lifecycle};
use held_projection::{Fill, Held, Lock, Model};
use projection_ports::{Doc, Op, Projection as Store, ProjectionError, Shape};
use runs::{RunAskSettledOutcome, RunEvent, RUN_DOMAIN};
use sessions::{SessionEvent, DRAINED, REHOSTED, RESTARTED, SESSION_DOMAIN};

mod printed;
mod projection;
mod stored;
mod title;

pub use printed::printed_len;
pub use projection::Projection;
pub use title::{first_line_summary, title_of, TITLE_BYTES};

/// The projector's name.
pub const SESSION_LOG: &str = "session-log";

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<LogIndex as Model>::NAME)
}

/// The domains the timeline folds.
pub const SOURCES: [&str; 2] = [SESSION_DOMAIN, RUN_DOMAIN];

/// The most entries `ctxloom top` is shown of one session, the newest of them: a limit on a read
/// ([`LogIndex::entries`], [`LogIndex::after`]), never on what the log keeps.
pub const VIEW: usize = 2000;

/// One entry of a session's timeline.
#[derive(Debug, PartialEq)]
pub struct Entry {
    /// The order this timeline received it in, from 1: what a watch says it
    /// has told up to.
    pub n: u64,
    pub time: Timestamp,
    /// What it says, typed; its `seq` is `n - 1`.
    pub log: v1::LogEntry,
}

impl Clone for Entry {
    fn clone(&self) -> Entry {
        #[cfg(test)]
        CLONES.with(|count| count.set(count.get() + 1));
        Entry {
            n: self.n,
            time: self.time,
            log: self.log.clone(),
        }
    }
}

// How many entries this thread has cloned: the seam a test counts through.
#[cfg(test)]
thread_local! {
    static CLONES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One session's entries, oldest first, and what its transcript's lines add up to.
#[derive(Default)]
pub(crate) struct Timeline {
    pub(crate) entries: Vec<Entry>,
    pub(crate) received: u64,
    /// How many of the entries are transcript lines (neither lifecycle nor ask).
    pub(crate) lines: u64,
    /// What the transcript's lines print as ([`printed_len`]), kept as each
    /// arrives so a listing reads one number and no entry.
    pub(crate) printed: u64,
    /// The instant of the newest transcript line.
    pub(crate) last: Option<Timestamp>,
    /// How many times the engine's conversation was reset (a clear, a compaction once
    /// finished): the context epoch a hook's delivery of messages is keyed by.
    pub(crate) epoch: u32,
}

impl Timeline {
    /// The entry's `n`.
    fn push(&mut self, time: Timestamp, mut log: v1::LogEntry) -> u64 {
        self.received += 1;
        log.time = Some(time.into());
        log.seq = self.received - 1;
        let entry = Entry {
            n: self.received,
            time,
            log,
        };
        let key = |t: &Timestamp| (t.seconds, t.nanos);
        // After every entry at the same instant: ties keep arrival order.
        let at = self
            .entries
            .partition_point(|held| key(&held.time) <= key(&time));
        self.entries.insert(at, entry);
        self.received
    }
}

/// Whether `log` is a line of the transcript: the engine-neutral lines the capture events make,
/// as against the daemon's own lifecycle and ask entries.
fn is_transcript(log: &v1::LogEntry) -> bool {
    !matches!(log.entry, Some(Arm::Lifecycle(_) | Arm::Ask(_)) | None)
}

/// Every session's timeline.
#[derive(Default)]
pub struct LogIndex {
    /// By the session's stable id (its stream root as UUID text).
    pub(crate) sessions: BTreeMap<String, Timeline>,
    /// Each run stream's transcript fold, by its root.
    transcripts: BTreeMap<Vec<u8>, Projection>,
    /// The session each run belongs to (its `RunEnqueued` names it, as the
    /// session's stable id), by the run's root.
    run_sessions: BTreeMap<Vec<u8>, String>,
    /// Each ask's session and name, by its run's root and its request id.
    asks: BTreeMap<(Vec<u8>, String), (String, String)>,
    /// What changed since the last commit to the projection.
    dirty: Dirty,
    /// Moved each time a session's title (its first prompt) changes: what a listing of the
    /// sessions shows of the log ([`Model::revision`]).
    revision: u64,
}

/// What the projection has not yet been told.
#[derive(Default)]
struct Dirty {
    /// Entries put, by session and `n`.
    pub(crate) entries: BTreeSet<(String, u64)>,
    /// Sessions whose count of entries received, or whose transcript's sums, moved.
    pub(crate) sessions: BTreeSet<String>,
    /// Sessions a tombstone forgot.
    pub(crate) dropped: BTreeSet<String>,
    /// Run streams folded (or forgotten), by root.
    pub(crate) runs: BTreeSet<Vec<u8>>,
}

fn root_of(book: &EventBook) -> Vec<u8> {
    book.cover
        .as_ref()
        .and_then(|cover| cover.root.as_ref())
        .map(|root| root.value.to_vec())
        .unwrap_or_default()
}

fn uid_of(root: &[u8]) -> String {
    uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

fn log(arm: Arm) -> v1::LogEntry {
    v1::LogEntry {
        entry: Some(arm),
        ..v1::LogEntry::default()
    }
}

fn lifecycle_entry(kind: log_lifecycle::Kind, run: u32, cause: &str) -> v1::LogEntry {
    log(Arm::Lifecycle(v1::LogLifecycle {
        kind: kind as i32,
        run,
        cause: cause.to_string(),
        engine: String::new(),
        child: String::new(),
        notice: None,
    }))
}

/// What the daemon says of a lifecycle event; none for one that is not.
fn lifecycle(event: &SessionEvent) -> Option<v1::LogEntry> {
    use log_lifecycle::Kind;
    Some(match event {
        SessionEvent::SessionMinted(minted) => log(Arm::Lifecycle(v1::LogLifecycle {
            kind: Kind::Started as i32,
            run: 0,
            cause: String::new(),
            engine: minted.engine.clone(),
            child: String::new(),
            notice: None,
        })),
        SessionEvent::IncarnationOwed(owed) => {
            let kind = match owed.reason.as_str() {
                REHOSTED | DRAINED => Kind::Rehosted,
                RESTARTED => Kind::Restarted,
                "resume" => Kind::Resumed,
                _ => return None,
            };
            lifecycle_entry(kind, owed.incarnation, "")
        }
        SessionEvent::IncarnationEnded(ended) => {
            lifecycle_entry(Kind::Exited, ended.incarnation, &ended.cause)
        }
        SessionEvent::RestartOwed(owed) => lifecycle_entry(Kind::RestartOwed, owed.incarnation, ""),
        SessionEvent::SessionClosed(closed) => lifecycle_entry(Kind::Closed, 0, &closed.cause),
        SessionEvent::SessionReopened(reopened) => {
            lifecycle_entry(Kind::Reopened, 0, &reopened.cause)
        }
        // The owner's record that a child's launch failed; its other releases
        // (the child ended, or was forgotten) are no entry of the owner's log.
        SessionEvent::ChildReleased(released)
            if released.cause == sessions::ReleaseCause::LaunchFailed =>
        {
            let notice = released.notice.as_ref();
            log(Arm::Lifecycle(v1::LogLifecycle {
                kind: Kind::LaunchFailed as i32,
                run: 0,
                cause: notice.map(|notice| notice.code.clone()).unwrap_or_default(),
                engine: String::new(),
                child: released.child_harp.clone(),
                notice: notice.map(|notice| v1::Notice {
                    code: notice.code.clone(),
                    args: notice
                        .args
                        .iter()
                        .map(|arg| v1::NeedArg {
                            name: arg.name.clone(),
                            value: arg.text.clone(),
                        })
                        .collect(),
                    text: String::new(),
                }),
            }))
        }
        _ => return None,
    })
}

fn ask_entry(state: log_ask::State, ask: &str, fill: impl FnOnce(&mut v1::LogAsk)) -> v1::LogEntry {
    let mut entry = v1::LogAsk {
        state: state as i32,
        ask: ask.to_string(),
        ..v1::LogAsk::default()
    };
    fill(&mut entry);
    log(Arm::Ask(entry))
}

fn recorded_of(page: &angzarr_embedded::v1::EventPage) -> Timestamp {
    page.meta
        .as_ref()
        .and_then(|meta| meta.recorded_at)
        .unwrap_or_default()
}

impl LogIndex {
    /// Fold `book`, one stream's events after the last projected of it. A
    /// tombstone (a purge's `StreamClosed`) closes the stream: what the
    /// index held of it leaves. Another domain's book is none of its.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        match book.cover.as_ref().map(|cover| cover.aggregate.as_str()) {
            Some(SESSION_DOMAIN) => self.project_session(book),
            Some(RUN_DOMAIN) => self.project_ask(book),
            _ => Ok(()),
        }
    }

    /// `entry` at `time` onto the timeline of `session`, the change noted for the projection.
    fn push(&mut self, session: &str, time: Timestamp, entry: v1::LogEntry) {
        let n = self
            .sessions
            .entry(session.to_string())
            .or_default()
            .push(time, entry);
        self.dirty.entries.insert((session.to_string(), n));
        self.dirty.sessions.insert(session.to_string());
    }

    /// A transcript line `entry`, made by `event` recorded at `recorded`, onto the log of
    /// `session`, and into what the transcript's lines add up to.
    fn take_line(
        &mut self,
        session: &str,
        recorded: Timestamp,
        event: &RunEvent,
        entry: v1::LogEntry,
    ) {
        let sums = self.sessions.entry(session.to_string()).or_default();
        sums.lines += 1;
        sums.printed += printed_len(&entry);
        if sums
            .last
            .is_none_or(|last| (last.seconds, last.nanos) <= (recorded.seconds, recorded.nanos))
        {
            sums.last = Some(recorded);
        }
        // A new context: a clear, and a compaction once finished (its BEFORE leaves the context
        // as it was).
        match event {
            RunEvent::ConversationCleared(_) => sums.epoch += 1,
            RunEvent::Compacted(compacted) if compacted.phase == runs::CompactionPhase::After => {
                sums.epoch += 1;
            }
            _ => {}
        }
        // Only a prompt can change a session's title (its first prompt that says anything).
        let titled =
            matches!(entry.entry, Some(Arm::Prompt(_))).then(|| self.first_prompt(session));
        self.push(session, recorded, entry);
        if let Some(before) = titled {
            if self.first_prompt(session) != before {
                self.revision += 1;
            }
        }
    }

    fn project_session(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let root = root_of(book);
        let id = uid_of(&root);
        for page in &book.pages {
            if tombstone::is(page) {
                self.sessions.remove(&id);
                self.dirty.entries.retain(|(of, _)| *of != id);
                self.dirty.sessions.remove(&id);
                self.dirty.dropped.insert(id.clone());
                let runs = &mut self.dirty.runs;
                self.run_sessions.retain(|run, session| {
                    let keep = *session != id;
                    if !keep {
                        runs.insert(run.clone());
                    }
                    keep
                });
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let recorded = recorded_of(page);
            let event = SessionEvent::from_any(event)?;
            if let Some(entry) = lifecycle(&event) {
                self.push(&id, recorded, entry);
            }
        }
        Ok(())
    }

    /// Fold a run stream's `book`: the asks it records, and the transcript of
    /// the engine's hooks (ruling "Capture"), told to the session the run's
    /// `RunEnqueued` names.
    fn project_ask(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let root = root_of(book);
        for page in &book.pages {
            if tombstone::is(page) {
                self.asks.retain(|(run, _), _| *run != root);
                self.run_sessions.remove(&root);
                self.transcripts.remove(&root);
                self.dirty.runs.insert(root.clone());
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let recorded = recorded_of(page);
            let event = RunEvent::from_any(event)?;
            self.dirty.runs.insert(root.clone());
            if let RunEvent::RunEnqueued(enqueued) = &event {
                if let Ok(session) = uuid::Uuid::parse_str(&enqueued.session) {
                    self.run_sessions
                        .insert(root.clone(), session.hyphenated().to_string());
                }
                continue;
            }
            if let Some(session) = self.run_sessions.get(&root).cloned() {
                let transcript = self.transcripts.entry(root.clone()).or_default();
                if let Some(entry) = transcript.fold(
                    &root,
                    page.sequence.map_or(0, |at| at.sequence),
                    recorded,
                    &event,
                ) {
                    self.take_line(&session, recorded, &event, entry);
                }
            }
            let (request_id, entry) = match event {
                RunEvent::RunAsked(asked) => {
                    self.asks.insert(
                        (root.clone(), asked.request_id.clone()),
                        (asked.child.session, asked.ask_id.clone()),
                    );
                    let entry = ask_entry(log_ask::State::Asked, &asked.ask_id, |ask| {
                        ask.tool = asked.tool_name.clone();
                        ask.input_excerpt = asked.input_excerpt.clone();
                    });
                    (asked.request_id, entry)
                }
                RunEvent::RunAskSettled(settled) => {
                    let entry = match &settled.outcome {
                        RunAskSettledOutcome::Answered(answered) => self.settled(
                            &root,
                            &settled.request_id,
                            log_ask::State::Answered,
                            |ask| {
                                ask.option = answered.option.clone();
                            },
                        ),
                        RunAskSettledOutcome::Expired(_) => self.settled(
                            &root,
                            &settled.request_id,
                            log_ask::State::Expired,
                            |_| {},
                        ),
                        RunAskSettledOutcome::Withdrawn(_) => self.settled(
                            &root,
                            &settled.request_id,
                            log_ask::State::Withdrawn,
                            |_| {},
                        ),
                    };
                    (settled.request_id, entry)
                }
                _ => continue,
            };
            if let Some((session, _)) = self.asks.get(&(root.clone(), request_id)).cloned() {
                self.push(&session, recorded, entry);
            }
        }
        Ok(())
    }

    fn settled(
        &self,
        root: &[u8],
        request_id: &str,
        state: log_ask::State,
        fill: impl FnOnce(&mut v1::LogAsk),
    ) -> v1::LogEntry {
        let ask = self
            .asks
            .get(&(root.to_vec(), request_id.to_string()))
            .map_or("", |(_, ask)| ask.as_str());
        ask_entry(state, ask, fill)
    }

    /// The entries of the session with the stable id `session`, oldest first: the newest
    /// [`VIEW`] of them (the log keeps every one).
    pub fn entries(&self, session: &str) -> Vec<Entry> {
        self.sessions
            .get(session)
            .map(|timeline| {
                let from = timeline.entries.len().saturating_sub(VIEW);
                timeline.entries[from..].to_vec()
            })
            .unwrap_or_default()
    }

    /// How many entries the log of `session` holds, whatever the view shows of them.
    pub fn len(&self, session: &str) -> usize {
        self.sessions.get(session).map_or(0, |t| t.entries.len())
    }

    /// Whether the log of `session` holds no entry.
    pub fn is_empty(&self, session: &str) -> bool {
        self.len(session) == 0
    }

    /// The transcript of the session with the stable id `session`: D27's lines, one per capture
    /// event, in the order they happened, `seq` counting them. `None` when the session has no
    /// capture event.
    pub fn transcript(&self, session: &str) -> Option<Vec<v1::LogEntry>> {
        let timeline = self.sessions.get(session)?;
        let lines: Vec<v1::LogEntry> = timeline
            .entries
            .iter()
            .filter(|entry| is_transcript(&entry.log))
            .enumerate()
            .map(|(seq, entry)| v1::LogEntry {
                seq: seq as u64,
                ..entry.log.clone()
            })
            .collect();
        (!lines.is_empty()).then_some(lines)
    }

    /// Whether the session holds a transcript, and its printed size: the running values the
    /// fold keeps, so no entry is read or cloned.
    pub fn captured(&self, session: &str) -> Option<session_index::Captured> {
        self.sessions
            .get(session)
            .filter(|timeline| timeline.lines > 0)
            .map(|timeline| session_index::Captured {
                bytes: timeline.printed,
            })
    }

    /// What the session is titled by: its first prompt that says anything ([`title_of`]).
    pub fn first_prompt(&self, session: &str) -> Option<String> {
        self.sessions
            .get(session)?
            .entries
            .iter()
            .find_map(|entry| match &entry.log.entry {
                Some(Arm::Prompt(prompt)) if !prompt.text.trim().is_empty() => {
                    Some(first_line_summary(&prompt.text))
                }
                _ => None,
            })
    }

    /// The instant of the session's newest transcript line.
    pub fn last_captured(&self, session: &str) -> Option<Timestamp> {
        self.sessions.get(session)?.last
    }

    /// How many times the session's conversation was reset: the context epoch.
    pub fn context_epoch(&self, session: &str) -> u32 {
        self.sessions
            .get(session)
            .map_or(0, |timeline| timeline.epoch)
    }

    /// When the session with the stable id `session` was last active: the
    /// time of its newest entry, of whatever kind (a prompt, words, a tool
    /// call, a turn's end, a lifecycle or ask entry). None when it has none.
    pub fn last_activity_at(&self, session: &str) -> Option<Timestamp> {
        self.sessions
            .get(session)?
            .entries
            .last()
            .map(|entry| entry.time)
    }

    /// Whether a turn of the session with the stable id `session` is in
    /// flight: the latest of its prompts, turn ends and run exits is a
    /// prompt.
    pub fn is_working(&self, session: &str) -> bool {
        self.sessions.get(session).is_some_and(|timeline| {
            timeline
                .entries
                .iter()
                .rev()
                .find_map(|entry| match &entry.log.entry {
                    Some(Arm::Prompt(_)) => Some(true),
                    Some(Arm::TurnEnd(_) | Arm::TurnFailed(_)) => Some(false),
                    Some(Arm::Lifecycle(lifecycle))
                        if lifecycle.kind == log_lifecycle::Kind::Exited as i32 =>
                    {
                        Some(false)
                    }
                    _ => None,
                })
                .unwrap_or(false)
        })
    }

    /// The tool the session waits on, and since when: while a turn is in
    /// flight, the oldest tool call that started and whose call is not
    /// recorded, paired by the call's id (a start that arrives after its
    /// call, as a held fact does, closes nothing). Nothing is in flight past
    /// the turn's end, a new prompt, a run's exit or a clear, so a call whose
    /// record never arrived cannot strand the state.
    pub fn waiting_on(&self, session: &str) -> Option<(String, Timestamp)> {
        let timeline = self.sessions.get(session)?;
        let mut started: Vec<(&str, &str, Timestamp)> = Vec::new();
        let mut closed: Vec<&str> = Vec::new();
        let mut working = false;
        for entry in timeline.entries.iter().rev() {
            match &entry.log.entry {
                Some(Arm::Prompt(_)) => {
                    working = true;
                    break;
                }
                Some(Arm::TurnEnd(_) | Arm::TurnFailed(_) | Arm::Clear(_)) => break,
                Some(Arm::Lifecycle(lifecycle))
                    if lifecycle.kind == log_lifecycle::Kind::Exited as i32 =>
                {
                    break
                }
                Some(Arm::Tool(tool)) => closed.push(&tool.tool_use_id),
                Some(Arm::ToolFailed(tool)) => closed.push(&tool.tool_use_id),
                Some(Arm::ToolStarted(tool)) => {
                    started.push((&tool.tool_use_id, &tool.name, entry.time));
                }
                _ => {}
            }
        }
        if !working {
            return None;
        }
        started
            .into_iter()
            .rev()
            .find(|(id, _, _)| !closed.contains(id))
            .map(|(_, name, since)| (name.to_string(), since))
    }

    /// The entries of `session` received after `n`, oldest first: at most the newest [`VIEW`] of
    /// the session's entries (the log keeps every one).
    pub fn after(&self, session: &str, n: u64) -> Vec<Entry> {
        // Entries sit in time order, not `n` order (a late fact with an older
        // time slots in earlier), so no binary search on `n`: scan by
        // reference and clone only what is newer.
        self.sessions
            .get(session)
            .map(|timeline| {
                let from = timeline.entries.len().saturating_sub(VIEW);
                let newer: Vec<Entry> = timeline.entries[from..]
                    .iter()
                    .filter(|entry| entry.n > n)
                    .cloned()
                    .collect();
                newer
            })
            .unwrap_or_default()
    }
}

impl Model for LogIndex {
    const NAME: &'static str = SESSION_LOG;
    const SHAPE: Option<Shape> = Some(stored::SHAPE);

    fn revision(&self) -> u64 {
        self.revision
    }

    fn row_changes(&self) -> Vec<Op> {
        stored::changes(self)
    }

    fn rows_saved(&mut self) {
        self.dirty = Dirty::default();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        stored::restore(self, docs)
    }

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        LogIndex::project(self, book)
    }

    fn view(&self, _cover: &Cover) -> Option<Any> {
        None
    }
}

/// The timelines on the projector port: every clone is the same fold.
#[derive(Clone, Default)]
pub struct SessionLogs(Held<LogIndex>);

impl SessionLogs {
    /// The timelines kept in `store`: restored from its rows, the catch-up resuming from the
    /// marks committed with them. `fill` reads what a gap is owed.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Store>,
    ) -> Result<SessionLogs, ProjectionError> {
        Held::stored(fill, store).map(SessionLogs)
    }

    /// Where a catch-up of the timelines resumes: its stored marks; none when held in memory.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        self.0.positions()
    }

    /// Why the last commit to the projection failed, if it did.
    pub fn unpersisted(&self) -> Option<String> {
        self.0.unpersisted()
    }

    /// An empty index whose gaps are read through `fill`.
    pub fn filled(fill: Arc<dyn Fill>) -> SessionLogs {
        SessionLogs(Held::new(Some(fill)))
    }

    /// The index, locked.
    pub fn index(&self) -> Lock<'_, LogIndex> {
        self.0.lock()
    }

    /// The model's position: it moves each time a change is announced, so a
    /// reader that read the model at a position awaits [`Self::changed`]
    /// from it and loses no change in between.
    pub fn position(&self) -> u64 {
        self.0.position()
    }

    /// Resolves, with the new position, once the model's position is past
    /// `since`: a future, so a watch is a task and parks no thread.
    pub fn changed(&self, since: u64) -> held_projection::Changed<'_, LogIndex> {
        self.0.changed(since)
    }

    /// The titles' position: it moves only when a session's title (its first prompt) changed,
    /// never back. What a listing of the sessions awaits of the log.
    pub fn titles_position(&self) -> u64 {
        self.0.revision_position()
    }

    /// Resolves, with the new titles' position, once it is past `since`.
    pub fn titles_changed(&self, since: u64) -> held_projection::Changed<'_, LogIndex> {
        self.0.revised(since)
    }
}

impl held_projection::Behindness for SessionLogs {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for SessionLogs {
    fn name(&self) -> &str {
        self.0.name()
    }

    async fn dispatch(&self, request: &ProjectRequest) -> Result<ProjectResponse, CodedError> {
        self.0.dispatch(request).await
    }

    /// The read model keeps its own position when it keeps a projection of its own.
    fn keeper(&self) -> Option<&dyn angzarr_embedded::angzarr_router::router::PositionKeeper> {
        self.0.keeper()
    }
}

/// `model` caught up from a store, sharing its fold.
pub fn caught_up(model: SessionLogs) -> CatchUp<SessionLogs> {
    match model.positions() {
        Some(positions) => CatchUp::tracked(&SOURCES, model, positions),
        None => CatchUp::new(&SOURCES, model),
    }
    .expect("the timelines read the sessions and approvals domains")
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
