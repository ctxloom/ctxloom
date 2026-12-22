//! `WatchTop` (`ctxloom top`, DRAFT): what the daemon hosts, live. A watch
//! is a snapshot of its scope, then the changes the daemon's read models
//! make, PUSHED: it awaits the models' own positions (`SessionIndexes::
//! changed`, `PendingApprovals::changed`, moved when a fold changes them)
//! and, woken, reads them and says what differs from what it last said. It
//! is a task, never a thread parked on a channel, and it never polls.
//!
//! Filtering and scope are the daemon's, here; sorting is the client's.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use daemon_proto::v1;
use pending_approvals::{PendingApprovals, State as AskState};
use run_ports::Edge;
use session_index::{SessionIndexes, SessionRecord, SessionRow};
use session_log::{Entry, SessionLogs};
use sessions::{ProjectName, SessionName};

use crate::server::{invalid, probe_state, Api, SessionStates, EVERY_PROJECT};
use daemon_api_contract::{ApiError, ApiRefusal};

/// How long after a wake the watch waits before each look again.
const SETTLE: [Duration; 3] = [
    Duration::from_millis(100),
    Duration::from_millis(400),
    Duration::from_millis(1500),
];

/// A time to wait, which the edge gives (the application owns no runtime).
pub trait Timer: Send + Sync {
    /// Resolves after `wait`.
    fn sleep(&self, wait: Duration) -> Pin<Box<dyn Future<Output = ()> + Send>>;
}

impl<E: Edge + 'static> Api<E> {
    /// `WatchTop`: the scope `request` names, filtered, watched from now.
    pub async fn watch_top(&self, request: v1::WatchTopRequest) -> Result<TopStream, ApiError> {
        let project = match request.parent.as_str() {
            EVERY_PROJECT => None,
            parent => Some(
                ProjectName::parse(parent)
                    .map_err(|rejection| invalid(parent, &rejection))?
                    .harp()
                    .to_string(),
            ),
        };
        let within = self.subtree_of(&request.requester)?;
        let allowed = within.as_ref().map(|(_, subtree)| subtree);
        self.owners_exist(&request, project.as_deref(), allowed)?;
        let found = |named: &str| -> Result<String, ApiError> {
            let name = SessionName::parse(named).map_err(|rejection| invalid(named, &rejection))?;
            let record = self.parts.index.index().find_by_id(&name.uid());
            record
                .map(|record| record.id)
                .filter(|id| allowed.is_none_or(|allowed| allowed.contains(id)))
                .ok_or_else(|| {
                    ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                        name: named.to_string(),
                    }))
                })
        };
        let scope = match (request.session.as_str(), &within) {
            ("", None) => None,
            ("", Some((root, _))) => Some((root.clone(), true)),
            (named, _) => Some((found(named)?, request.subtree)),
        };
        let log = match (request.log_session.as_str(), &scope) {
            ("", Some((id, false))) => Some(id.clone()),
            ("", _) => None,
            (named, _) => Some(found(named)?),
        };
        let scene = Scene {
            states: Arc::clone(&self.parts.states),
            index: self.parts.index.clone(),
            approvals: self
                .approving
                .as_ref()
                .map(|approving| approving.index.clone()),
            timelines: self.timelines.clone(),
            log,
            all_logs: request.all_logs,
            project,
            scope,
            titling: self.titling_off(),
            request,
        };
        Ok(TopStream::open(scene))
    }
}

impl<E: Edge + 'static> Api<E> {
    /// The session `requester` names (a run's own) and the ids of it and its
    /// descendants: all a run's watch may hold. None for the user's, which
    /// names no requester.
    fn subtree_of(&self, requester: &str) -> Result<Option<(String, BTreeSet<String>)>, ApiError> {
        if requester.is_empty() {
            return Ok(None);
        }
        let name =
            SessionName::parse(requester).map_err(|rejection| invalid(requester, &rejection))?;
        let index = self.parts.index.index();
        let record = index.find_by_id(&name.uid()).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                name: requester.to_string(),
            }))
        })?;
        let records = index.records();
        let subtree = descendants(records.iter(), &record.id, true);
        Ok(Some((record.id, subtree)))
    }

    /// Every session `--owner` names is one the project has.
    fn owners_exist(
        &self,
        request: &v1::WatchTopRequest,
        project: Option<&str>,
        allowed: Option<&BTreeSet<String>>,
    ) -> Result<(), ApiError> {
        let index = self.parts.index.index();
        for owner in &request.owners {
            let known = index.records().iter().any(|record| {
                index.name_of(record).rsplit('/').next() == Some(owner.as_str())
                    && allowed.is_none_or(|allowed| allowed.contains(&record.id))
                    && project
                        .is_none_or(|harp| index.project_harp(&record.project_id) == Some(harp))
            });
            if !known {
                return Err(ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                    name: format!("{}/sessions/{owner}", request.parent),
                })));
            }
        }
        Ok(())
    }
}

/// What a watch reads: its scope and filters, over the models.
struct Scene {
    states: Arc<dyn SessionStates>,
    index: SessionIndexes,
    approvals: Option<PendingApprovals>,
    timelines: Option<SessionLogs>,
    /// The stable id of the session whose log the watch carries.
    log: Option<String>,
    /// Every session in view carries its log.
    all_logs: bool,
    /// The project's harp; none, every project's.
    project: Option<String>,
    /// The session scoped to, by its stable id, and whether its subtree.
    scope: Option<(String, bool)>,
    /// What derives a session's "titling off" from its project's config.
    titling: Option<crate::titles::TitlingOff>,
    request: v1::WatchTopRequest,
}

/// `root`'s id, and with `subtree` the ids of its descendants (by owner, to a
/// fixed point).
fn descendants<'r>(
    records: impl Iterator<Item = &'r SessionRecord> + Clone,
    root: &str,
    subtree: bool,
) -> BTreeSet<String> {
    let mut scoped = BTreeSet::from([root.to_string()]);
    let mut grown = subtree;
    while grown {
        let before = scoped.len();
        for record in records.clone() {
            if record
                .owner
                .as_ref()
                .is_some_and(|owner| scoped.contains(&owner.session))
            {
                scoped.insert(record.id.clone());
            }
        }
        grown = scoped.len() > before;
    }
    scoped
}

/// The scene as it stands.
struct View {
    sessions: BTreeMap<String, v1::Session>,
    /// Every session of the index, in scope or not: what tells a session
    /// destroyed from one that only left the filter.
    known: BTreeSet<String>,
    asks: BTreeMap<String, v1::Approval>,
}

impl Scene {
    fn view(&self) -> View {
        let (sessions, known, in_scope) = self.sessions();
        let asks = self.asks(&known, &in_scope);
        View {
            sessions,
            known,
            asks,
        }
    }

    /// The sessions in view, the names of every session of the project(s),
    /// and the names of those in scope whatever the filters say.
    fn sessions(
        &self,
    ) -> (
        BTreeMap<String, v1::Session>,
        BTreeSet<String>,
        BTreeSet<String>,
    ) {
        // The rows as the index's folds left them: the index's lock is held
        // only to copy their handle, and everything here is read without it.
        let rows = self.index.rows();
        let rows: Vec<&SessionRow> = rows
            .values()
            .map(|row| row.as_ref())
            .filter(|row| match &self.project {
                None => true,
                Some(harp) => row.project_harp.as_deref() == Some(harp.as_str()),
            })
            .collect();
        let known = rows.iter().map(|row| row.resource.name.clone()).collect();
        let scoped = self.scoped(rows.iter().map(|row| &row.record));
        let in_scope = rows
            .iter()
            .filter(|row| scoped.contains(&row.record.id))
            .map(|row| row.resource.name.clone())
            .collect();
        let resources: Vec<(&SessionRecord, v1::Session)> = rows
            .iter()
            .filter(|row| scoped.contains(&row.record.id))
            .map(|row| (&row.record, row.resource.clone()))
            .collect();
        // The states are lock files, read from disk: with the index's lock
        // let go, so no commit's fold waits on a probe.
        let mut resources: Vec<(String, v1::Session)> = resources
            .into_iter()
            .map(|(record, mut session)| {
                probe_state(self.states.as_ref(), record, &mut session);
                apply_outbox(&mut session, record.outbox.as_ref());
                (record.id.clone(), session)
            })
            .collect();
        if let Some(titling) = &self.titling {
            titling.mark(resources.iter_mut().map(|(_, session)| session));
        }
        let timelines = self.timelines.as_ref().map(|held| held.index());
        let sessions = resources
            .into_iter()
            .map(|(id, mut session)| {
                // The title is the first prompt, which only the log holds.
                if let Some(timelines) = &timelines {
                    session.summary = timelines.first_prompt(&id).unwrap_or_default();
                }
                let latest = timelines
                    .as_ref()
                    .and_then(|timelines| timelines.last_activity_at(&id));
                match &timelines {
                    Some(timelines) => apply_activity(
                        &mut session,
                        latest,
                        timelines.is_working(&id),
                        timelines.waiting_on(&id),
                    ),
                    None => session.state_change_time = state_change_time(latest, &session),
                }
                session
            })
            .filter(|session| self.matches(session))
            .map(|session| (session.name.clone(), session))
            .collect();
        (sessions, known, in_scope)
    }

    /// The ids of the sessions in scope: all, one, or one with its
    /// descendants (by owner, to a fixed point).
    fn scoped<'r>(
        &self,
        records: impl Iterator<Item = &'r SessionRecord> + Clone,
    ) -> BTreeSet<String> {
        let Some((root, subtree)) = &self.scope else {
            return records.map(|record| record.id.clone()).collect();
        };
        descendants(records, root, *subtree)
    }

    /// Whether `session` passes the filters: kinds AND, a kind's values OR.
    fn matches(&self, session: &v1::Session) -> bool {
        let request = &self.request;
        // No states named: every state but the ended, which `ended` adds.
        let in_state = match request.states.is_empty() {
            true => request.ended || session.state != v1::session::State::Ended as i32,
            false => request.states.contains(&session.state),
        };
        let any = |wanted: &[String], have: &[&str]| {
            wanted.is_empty() || wanted.iter().any(|want| have.contains(&want.as_str()))
        };
        let harp_of = |name: &str| name.rsplit('/').next().unwrap_or_default().to_string();
        // An internal one-shot is out of view unless asked for, or scoped to.
        (request.oneshots || !session.internal || !request.session.is_empty())
            && in_state
            && any(&request.agents, &[session.agent.as_str()])
            && any(&request.engines, &[session.engine.as_str()])
            && any(
                &request.profiles,
                &session
                    .profiles
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            )
            && any(
                &request.tags,
                &session.tags.iter().map(String::as_str).collect::<Vec<_>>(),
            )
            && (request.owners.is_empty()
                || (!session.owner.is_empty() && request.owners.contains(&harp_of(&session.owner))))
    }

    /// The asks waiting on the sessions in scope, by id (their listed names widen
    /// and renumber as asks settle). The filters
    /// narrow the session table, never the asks: an ask on a session the
    /// filters hide (a one-shot, another agent) is still sent, so a waiting
    /// ask is never unseen. Only a scope (one session, a subtree) bounds it.
    fn asks(
        &self,
        known: &BTreeSet<String>,
        in_scope: &BTreeSet<String>,
    ) -> BTreeMap<String, v1::Approval> {
        let Some(approvals) = &self.approvals else {
            return BTreeMap::new();
        };
        let projects: BTreeSet<&str> = known
            .iter()
            .map(String::as_str)
            .filter_map(|name| name.split("/sessions/").next())
            .collect();
        let index = approvals.index();
        projects
            .into_iter()
            .flat_map(|project| index.listed(project, None, true))
            .filter(|row| in_scope.contains(&row.child_name))
            .map(|row| (row.uid.clone(), row.resource()))
            .collect()
    }

    /// The log entries received since `said` (each session's newest told),
    /// of the sessions whose logs the watch carries, oldest first by session.
    fn log_after(
        &self,
        said: &mut BTreeMap<String, u64>,
        carried: &BTreeSet<String>,
    ) -> Vec<v1::TopLog> {
        let Some(timelines) = &self.timelines else {
            return Vec::new();
        };
        let ids: Vec<String> = match (self.all_logs, &self.log) {
            (true, _) => carried
                .iter()
                .filter_map(|name| SessionName::parse(name).ok())
                .map(|name| name.uid())
                .collect(),
            (false, Some(id)) => vec![id.clone()],
            (false, None) => Vec::new(),
        };
        let mut told = Vec::new();
        for id in ids {
            let name = {
                let index = self.index.index();
                index
                    .find_by_id(&id)
                    .map(|record| index.name_of(&record))
                    .unwrap_or_default()
            };
            let after = said.get(&id).copied().unwrap_or(self.request.log_from_seq);
            let entries = timelines.index().after(&id, after);
            if let Some(newest) = entries.iter().map(|entry| entry.n).max() {
                said.insert(id, newest);
            }
            told.extend(entries.iter().map(|entry| log_of(&name, entry)));
        }
        told
    }

    /// The ask `uid` as the index has it now, settled or not.
    fn ask(&self, uid: &str) -> Option<v1::Approval> {
        let row = self.approvals.as_ref()?.index().by_uid(uid)?;
        (row.state != AskState::Waiting).then(|| row.resource())
    }
}

/// The positions of the models a watch reads, as they stood when it last
/// read them: a change after is a position past these, so none is lost
/// between a read and the wait.
#[derive(Clone, Copy, Default)]
struct Positions {
    /// The session index's rows' position: a fold no row shows is no change
    /// to a view of the sessions.
    rows: u64,
    approvals: u64,
    timelines: u64,
    /// The session log's titles' position: a first prompt arriving changes the row a view shows.
    titles: u64,
}

/// A watch's events, as `WatchTop` streams them: the snapshot, then each
/// change as it is pushed, awaited as a future (the edge drives it on a
/// task). What it last said, and what it is owed. The watch ends when it is
/// dropped, or when the one session it is scoped to is destroyed.
pub struct TopStream {
    /// Out only while a refresh reads the models on the blocking pool.
    watching: Option<Watching>,
}

/// A watch's state: what it reads, what it last said and what it owes.
struct Watching {
    scene: Scene,
    seen: Positions,
    said_sessions: BTreeMap<String, v1::Session>,
    said_asks: BTreeMap<String, v1::Approval>,
    owed: VecDeque<v1::TopEvent>,
    /// The newest log entry told.
    said_log: BTreeMap<String, u64>,
    /// The sessions it said had left the view, and may be destroyed after.
    left: BTreeSet<String>,
    /// When it looks again after a wake, soonest first.
    settle: VecDeque<Duration>,
    /// The one session scoped to was destroyed: the watch ends once its
    /// last event is read.
    ended: bool,
}

/// What a live session is doing: working while a turn is in flight, else
/// idle; a session that is not live has no activity.
fn activity(working: bool, session: &v1::Session) -> v1::session::Activity {
    use v1::session::Activity;
    match (session.state == v1::session::State::Live as i32, working) {
        (false, _) => Activity::Unspecified,
        (true, true) => Activity::Working,
        (true, false) => Activity::Idle,
    }
}

/// What a live session is doing, and since when, as the timeline says: a turn
/// in flight is `working`, or `waiting on a tool` (the tool's name in
/// `activity_tool`) from the tool's start, which is then the session's state
/// change time, not its newest entry's; a session not live has neither.
fn apply_activity(
    session: &mut v1::Session,
    latest: Option<angzarr_embedded::Timestamp>,
    working: bool,
    waiting: Option<(String, angzarr_embedded::Timestamp)>,
) {
    use v1::session::Activity;
    let live = session.state == v1::session::State::Live as i32;
    let waiting = waiting.filter(|_| live && working);
    session.activity = match &waiting {
        Some(_) => Activity::WaitingOnTool,
        None => activity(working, session),
    } as i32;
    session.state_change_time = match &waiting {
        Some((_, since)) => Some((*since).into()),
        None => state_change_time(latest, session),
    };
    session.activity_tool = waiting.map(|(tool, _)| tool);
}

/// Where the session's outbox stands, said beside its row: the folded state
/// the index kept, as the wire says it; none when no outbox fact was recorded.
fn apply_outbox(session: &mut v1::Session, outbox: Option<&sessions::OutboxState>) {
    use sessions::OutboxPhase;
    use v1::session_outbox::Phase;
    session.outbox = outbox.map(|outbox| v1::SessionOutbox {
        phase: match outbox.phase {
            OutboxPhase::Queued => Phase::Queued,
            OutboxPhase::Draining => Phase::Draining,
            OutboxPhase::Clear => Phase::Clear,
        } as i32,
        entries: outbox.entries,
        oldest: outbox.oldest.map(Into::into),
    });
}

/// When `session` was last active: the timeline's newest entry, else, for a session the timeline holds none of, its end time
/// once it has ended, else its start time.
fn state_change_time(
    latest: Option<angzarr_embedded::Timestamp>,
    session: &v1::Session,
) -> Option<daemon_proto::google::protobuf::Timestamp> {
    let ended = session.state == v1::session::State::Ended as i32;
    latest
        .map(Into::into)
        .or(ended.then_some(session.end_time).flatten())
        .or(session.start_time)
}

fn log_of(session: &str, entry: &Entry) -> v1::TopLog {
    v1::TopLog {
        session: session.to_string(),
        time: Some(entry.time.into()),
        entry: Some(entry.log.clone()),
    }
}

fn event(event: v1::top_event::Event) -> v1::TopEvent {
    v1::TopEvent { event: Some(event) }
}

impl Watching {
    fn open(scene: Scene) -> Watching {
        let seen = scene.positions();
        let view = scene.view();
        let snapshot = v1::TopSnapshot {
            sessions: view.sessions.values().cloned().collect(),
            approvals: view.asks.values().cloned().collect(),
        };
        let mut owed = VecDeque::from([event(v1::top_event::Event::Snapshot(snapshot))]);
        let mut said_log = BTreeMap::new();
        let told = scene.log_after(&mut said_log, &view.sessions.keys().cloned().collect());
        owed.extend(
            told.into_iter()
                .map(|log| event(v1::top_event::Event::Log(log))),
        );
        Watching {
            scene,
            seen,
            said_sessions: view.sessions,
            said_asks: view.asks,
            owed,
            said_log,
            settle: VecDeque::new(),
            left: BTreeSet::new(),
            ended: false,
        }
    }

    /// Say what differs between what was last said and the scene now. The
    /// positions are read first, so a change during the read is awaited next.
    fn refresh(&mut self) {
        use v1::top_event::Event;
        self.seen = self.scene.positions();
        let view = self.scene.view();
        // What a session said is told while the watch still has it and after
        // it left (the word that explains its leaving is folded about the
        // time its lock is let go): a leaving session's entries come before
        // its removal.
        let leaving: BTreeSet<String> = self
            .said_sessions
            .keys()
            .filter(|name| !view.sessions.contains_key(*name))
            .cloned()
            .collect();
        let carried: BTreeSet<String> = view
            .sessions
            .keys()
            .chain(&leaving)
            .chain(&self.left)
            .cloned()
            .collect();
        let (parting, entries): (Vec<v1::TopLog>, Vec<v1::TopLog>) = self
            .scene
            .log_after(&mut self.said_log, &carried)
            .into_iter()
            .partition(|log| leaving.contains(&log.session));
        self.owed
            .extend(parting.into_iter().map(|log| event(Event::Log(log))));
        for (name, session) in &view.sessions {
            if self.said_sessions.get(name) != Some(session) {
                self.owed
                    .push_back(event(Event::SessionChanged(v1::TopSessionChanged {
                        session: Some(session.clone()),
                    })));
            }
        }
        for name in self.said_sessions.keys() {
            if view.sessions.contains_key(name) {
                continue;
            }
            let destroyed = !view.known.contains(name);
            let reason = match destroyed {
                true => v1::top_session_removed::Reason::Destroyed,
                false => v1::top_session_removed::Reason::LeftFilter,
            };
            self.owed
                .push_back(event(Event::SessionRemoved(v1::TopSessionRemoved {
                    name: name.clone(),
                    reason: reason as i32,
                })));
            if !destroyed {
                self.left.insert(name.clone());
            }
            self.ended |= destroyed && self.scene.scope.is_some() && view.sessions.is_empty();
        }
        // A session that left the view (its lock let go, a destroy's
        // directory taken) and is destroyed after is removed once more, for
        // what became of it; one back in view is no longer gone.
        self.left.retain(|name| !view.sessions.contains_key(name));
        let destroyed: Vec<String> = self
            .left
            .iter()
            .filter(|name| !view.known.contains(*name))
            .cloned()
            .collect();
        for name in destroyed {
            self.left.remove(&name);
            self.owed
                .push_back(event(Event::SessionRemoved(v1::TopSessionRemoved {
                    name,
                    reason: v1::top_session_removed::Reason::Destroyed as i32,
                })));
            self.ended |= self.scene.scope.is_some() && view.sessions.is_empty();
        }
        for (name, ask) in &view.asks {
            if !self.said_asks.contains_key(name) {
                self.owed
                    .push_back(event(Event::ApprovalAsked(v1::TopApprovalAsked {
                        approval: Some(ask.clone()),
                    })));
            }
        }
        for name in self.said_asks.keys() {
            if view.asks.contains_key(name) {
                continue;
            }
            if let Some(settled) = self.scene.ask(name) {
                self.owed
                    .push_back(event(Event::ApprovalSettled(v1::TopApprovalSettled {
                        approval: Some(settled),
                    })));
            }
        }
        self.owed.extend(
            entries
                .into_iter()
                .map(|log| event(v1::top_event::Event::Log(log))),
        );
        self.said_sessions = view.sessions;
        self.said_asks = view.asks;
    }
}

impl TopStream {
    fn open(scene: Scene) -> TopStream {
        TopStream {
            watching: Some(Watching::open(scene)),
        }
    }

    fn state(&mut self) -> &mut Watching {
        self.watching.as_mut().expect("held between refreshes")
    }

    /// The next event, awaited: what is owed, else the next change of a
    /// model it reads. A session's lock is let go just after the fold that
    /// says its run ended, and nothing folds that: after a wake the watch
    /// looks again a few times at set instants (`timer`), then awaits. None
    /// once the session scoped to is destroyed and its last event is read.
    pub async fn next_event(&mut self, timer: &dyn Timer) -> Option<v1::TopEvent> {
        loop {
            let watching = self.state();
            if let Some(next) = watching.owed.pop_front() {
                return Some(next);
            }
            if watching.ended {
                return None;
            }
            let moved = watching.scene.moved(watching.seen);
            match watching.settle.front().copied() {
                Some(wait) => {
                    let woken = woken_within(moved, timer.sleep(wait)).await;
                    let watching = self.state();
                    match woken {
                        true => watching.settle = SETTLE.into_iter().collect(),
                        false => {
                            watching.settle.pop_front();
                        }
                    }
                }
                None => {
                    moved.await;
                    self.state().settle = SETTLE.into_iter().collect();
                }
            }
            self.refresh().await;
        }
    }

    /// [`Watching::refresh`] on the blocking pool: it takes the read models'
    /// locks, and a lock waited on from the task that awaits a watch parks an
    /// async worker.
    async fn refresh(&mut self) {
        let mut watching = self.watching.take().expect("held between refreshes");
        let refreshed = held_projection::blocking_side::spawn_blocking(move || {
            watching.refresh();
            watching
        })
        .await;
        match refreshed {
            Ok(watching) => self.watching = Some(watching),
            Err(joined) => match joined.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                // The runtime is shutting down: this task is dropped with it.
                Err(_) => std::future::pending().await,
            },
        }
    }
}

/// Whether `moved` resolved before `slept` did.
async fn woken_within(
    moved: impl Future<Output = ()>,
    mut slept: Pin<Box<dyn Future<Output = ()> + Send>>,
) -> bool {
    let mut moved = std::pin::pin!(moved);
    std::future::poll_fn(|cx| {
        if moved.as_mut().poll(cx).is_ready() {
            return std::task::Poll::Ready(true);
        }
        match slept.as_mut().poll(cx) {
            std::task::Poll::Ready(()) => std::task::Poll::Ready(false),
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    })
    .await
}

impl Scene {
    /// Where the models this scene reads are now.
    fn positions(&self) -> Positions {
        Positions {
            rows: self.index.rows_position(),
            approvals: self
                .approvals
                .as_ref()
                .map_or(0, PendingApprovals::position),
            timelines: match (&self.timelines, self.log.is_some() || self.all_logs) {
                (Some(timelines), true) => timelines.position(),
                _ => 0,
            },
            titles: self
                .timelines
                .as_ref()
                .map_or(0, SessionLogs::titles_position),
        }
    }

    /// Resolves once a model the scene reads is past `seen`.
    async fn moved(&self, seen: Positions) {
        let mut index = std::pin::pin!(self.index.rows_changed(seen.rows));
        let mut approvals = self
            .approvals
            .as_ref()
            .map(|a| Box::pin(a.changed(seen.approvals)));
        let mut timelines = match (&self.timelines, self.log.is_some() || self.all_logs) {
            (Some(timelines), true) => Some(Box::pin(timelines.changed(seen.timelines))),
            _ => None,
        };
        let mut titles = self
            .timelines
            .as_ref()
            .map(|log| Box::pin(log.titles_changed(seen.titles)));
        std::future::poll_fn(|cx| {
            let mut ready = index.as_mut().poll(cx).is_ready();
            if let Some(titles) = titles.as_mut() {
                ready |= titles.as_mut().poll(cx).is_ready();
            }
            if let Some(approvals) = approvals.as_mut() {
                ready |= approvals.as_mut().poll(cx).is_ready();
            }
            if let Some(timelines) = timelines.as_mut() {
                ready |= timelines.as_mut().poll(cx).is_ready();
            }
            match ready {
                true => std::task::Poll::Ready(()),
                false => std::task::Poll::Pending,
            }
        })
        .await;
    }
}

#[cfg(test)]
#[path = "top.test.rs"]
mod tests;
