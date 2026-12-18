//! The pending approvals (step 8 U4): a read model a projector folds from
//! the run streams, one row per ask the run holds: what it asks to run, the
//! options it offers, where it stands (`waiting`, `answered`, `expired`,
//! `withdrawn`) and when it was asked. An ask is identified by its run and
//! the engine's request id (`runs::ask_uid`), and found by its name
//! (`projects/{project}/approvals/{ask}`, Q7), which maps to both.
//! `session asks` lists the asks of a project (under the ROOT's project,
//! Q-A), the approval tool's wait reads an ask until it is settled, and a
//! `HandleSync` naming `pending-approvals` is answered the ask its stream
//! last changed, as a `ctxloom.v1.Approval`.
//!
//! It is HELD in memory, like `pending-messages`: registered in the
//! daemon's kernel ([`PendingApprovals`] on the projector port, S32) and
//! caught up from the store by the daemon's loop ([`caught_up`]), so an ask
//! a daemon before this one recorded is listed too. Started over a projection of its own
//! ([`PendingApprovals::stored`]) it keeps each run's asks as a row written with the fold that
//! changed them, restores them at a start and resumes its catch-up from the stored marks, so
//! nothing refolds from sequence 0.

mod stored;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::{Any, CatchUp, Payload, PayloadError, ProjectorHandler, Timestamp};
use held_projection::{Fill, Held, Lock, Model};
use projection_ports::{Doc, Op, Projection, ProjectionError, Shape};
use runs::{
    ask_uid, kind_word, ApprovalOption, Requester as SessionRef, RunAskSettledOutcome, RunEvent,
    RUN_DOMAIN,
};

/// The projector's name, as a `HandleSync` names it.
pub const PENDING_APPROVALS: &str = "pending-approvals";

/// Where an ask stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Waiting,
    Answered,
    Expired,
    Withdrawn,
}

impl State {
    /// The word the API says it in.
    pub fn word(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Answered => "answered",
            State::Expired => "expired",
            State::Withdrawn => "withdrawn",
        }
    }
}

/// An ask, as its stream says it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApprovalRow {
    /// Its run's root and its request id (`runs::ask_uid`).
    pub uid: String,
    /// `projects/{project}/approvals/{ask}`.
    pub name: String,
    pub ask_id: String,
    /// The asking session, and its root, by reference and by name.
    pub child: Option<SessionRef>,
    pub child_name: String,
    pub root: Option<SessionRef>,
    pub root_name: String,
    pub run: String,
    pub engine: String,
    pub tool_name: String,
    pub input_excerpt: String,
    pub engine_request_id: String,
    pub options: Vec<ApprovalOption>,
    pub timeout_seconds: u32,
    /// When it was asked: its event's recorded instant.
    pub ask_time: Option<Timestamp>,
    pub state: State,
    /// When answered: the option's id and kind, and the message.
    pub option: String,
    pub option_kind: String,
    pub message: String,
}

impl ApprovalRow {
    /// When its time runs out: its asking plus its timeout.
    pub fn expire_time(&self) -> Option<Timestamp> {
        self.ask_time.map(|asked| Timestamp {
            seconds: asked.seconds + i64::from(self.timeout_seconds),
            nanos: asked.nanos,
        })
    }

    /// The row as the API's resource message.
    pub fn resource(&self) -> daemon_proto::v1::Approval {
        daemon_proto::v1::Approval {
            name: self.name.clone(),
            child: self.child_name.clone(),
            root: self.root_name.clone(),
            engine: self.engine.clone(),
            tool_name: self.tool_name.clone(),
            input_excerpt: self.input_excerpt.clone(),
            ask_time: self.ask_time.map(Into::into),
            expire_time: self.expire_time().map(Into::into),
            message: self.message.clone(),
            options: self
                .options
                .iter()
                .map(|option| daemon_proto::v1::ApprovalOption {
                    id: option.id.clone(),
                    kind: kind_word(option.kind).to_string(),
                    label: option.label.clone(),
                    rule: option.rule.clone(),
                })
                .collect(),
            state: self.state.word().to_string(),
            option: self.option.clone(),
            uid: self.uid.clone(),
            option_kind: self.option_kind.clone(),
            timeout_seconds: self.timeout_seconds,
        }
    }
}

/// The pending approvals.
#[derive(Default)]
pub struct ApprovalIndex {
    /// Each ask's row, by its run's root and its request id.
    rows: BTreeMap<(Vec<u8>, String), ApprovalRow>,
    /// The request id of the ask each run's stream last changed: what a
    /// `HandleSync` on the stream is answered.
    last: BTreeMap<Vec<u8>, String>,
    /// The run streams folded since their rows were last committed.
    dirty: BTreeSet<Vec<u8>>,
}

fn root_of(cover: Option<&Cover>) -> Vec<u8> {
    cover
        .and_then(|cover| cover.root.as_ref())
        .map(|root| root.value.to_vec())
        .unwrap_or_default()
}

fn uid_of(root: &[u8]) -> String {
    uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

/// Oldest first, then by name.
fn ordered(mut rows: Vec<ApprovalRow>) -> Vec<ApprovalRow> {
    rows.sort_by(|a, b| {
        let at = |row: &ApprovalRow| row.ask_time.map(|t| (t.seconds, t.nanos));
        at(a).cmp(&at(b)).then_with(|| a.name.cmp(&b.name))
    });
    rows
}

impl ApprovalIndex {
    /// An empty index.
    pub fn new() -> ApprovalIndex {
        ApprovalIndex::default()
    }

    /// Fold `book`, one stream's events after the last projected of it. A
    /// tombstone (a purge's `StreamClosed`) closes the stream: its asks leave
    /// the index. Another domain's book is none of its.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        if book.cover.as_ref().map(|c| c.aggregate.as_str()) != Some(RUN_DOMAIN) {
            return Ok(());
        }
        let root = root_of(book.cover.as_ref());
        if !book.pages.is_empty() {
            self.dirty.insert(root.clone());
        }
        for page in &book.pages {
            if tombstone::is(page) {
                self.rows.retain(|(run, _), _| *run != root);
                self.last.remove(&root);
                continue;
            }
            let Some(event_page::Body::Event(event)) = &page.body else {
                continue;
            };
            let recorded = page.meta.as_ref().and_then(|meta| meta.recorded_at);
            let settle = |index: &mut ApprovalIndex,
                          request_id: String,
                          apply: &dyn Fn(&mut ApprovalRow)| {
                if let Some(row) = index.rows.get_mut(&(root.clone(), request_id.clone())) {
                    apply(row);
                    index.last.insert(root.clone(), request_id);
                }
            };
            match RunEvent::from_any(event)? {
                RunEvent::RunAsked(asked) => {
                    let uid = ask_uid(&uid_of(&root), &asked.request_id);
                    self.last.insert(root.clone(), asked.request_id.clone());
                    self.rows.insert(
                        (root.clone(), asked.request_id.clone()),
                        ApprovalRow {
                            uid,
                            name: asked.name,
                            ask_id: asked.ask_id,
                            child: Some(asked.child),
                            child_name: asked.child_name,
                            root: Some(asked.root),
                            root_name: asked.root_name,
                            run: uid_of(&root),
                            engine: asked.engine,
                            tool_name: asked.tool_name,
                            input_excerpt: asked.input_excerpt,
                            engine_request_id: asked.request_id,
                            options: asked.options,
                            timeout_seconds: asked.timeout_seconds,
                            ask_time: recorded,
                            ..ApprovalRow::default()
                        },
                    );
                }
                RunEvent::RunAskSettled(settled) => {
                    settle(self, settled.request_id, &|row| match &settled.outcome {
                        RunAskSettledOutcome::Answered(answered) => {
                            row.state = State::Answered;
                            row.option = answered.option.clone();
                            row.option_kind = kind_word(answered.kind).to_string();
                            row.message = answered.message.clone();
                        }
                        RunAskSettledOutcome::Expired(_) => row.state = State::Expired,
                        RunAskSettledOutcome::Withdrawn(_) => row.state = State::Withdrawn,
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The ask `uid` names (`runs::ask_uid`).
    pub fn by_uid(&self, uid: &str) -> Option<ApprovalRow> {
        self.rows.values().find(|row| row.uid == uid).cloned()
    }

    /// The ask named `name` (`projects/{project}/approvals/{ask}`): by the
    /// name it is listed under, else by its full uid (which never collides),
    /// else, once settled, by the name it was derived.
    pub fn named(&self, name: &str) -> Option<ApprovalRow> {
        let waiting = self
            .rows
            .values()
            .filter(|row| row.state == State::Waiting)
            .map(|row| self.shown(row))
            .find(|row| row.name == name);
        waiting
            .or_else(|| {
                let (project, ask) = name.split_once("/approvals/")?;
                self.rows
                    .values()
                    .find(|row| row.uid == ask && row.name.starts_with(&format!("{project}/")))
                    .map(|row| self.shown(row))
            })
            .or_else(|| {
                self.rows
                    .values()
                    .find(|row| row.name == name)
                    .map(|row| self.shown(row))
            })
    }

    /// `row` as it is listed: a pending ask whose derived name another pending
    /// ask of the project is older to hold takes the number of its place after
    /// it (`-2`, `-3`), so no two listed asks share a name. A settled ask keeps
    /// its derived name.
    fn shown(&self, row: &ApprovalRow) -> ApprovalRow {
        let mut shown = row.clone();
        if row.state != State::Waiting {
            return shown;
        }
        let key = |r: &ApprovalRow| (r.ask_time.map(|t| (t.seconds, t.nanos)), r.uid.clone());
        let before = self
            .rows
            .values()
            .filter(|other| other.state == State::Waiting && other.name == row.name)
            .filter(|other| key(other) < key(row))
            .count();
        if before > 0 {
            shown.name = format!("{}-{}", row.name, before + 1);
        }
        shown
    }

    /// The ask the session `session` (its stable id) made under the
    /// engine's request id `request_id`: a retried create's.
    pub fn asked_by(&self, session: &str, request_id: &str) -> Option<ApprovalRow> {
        self.rows
            .values()
            .find(|row| {
                row.engine_request_id == request_id
                    && row.child.as_ref().is_some_and(|c| c.session == session)
            })
            .cloned()
    }

    /// Whether an ask is waiting on `session` or under it as a root: a
    /// session whose person has yet to answer is waiting, not abandoned.
    pub fn waiting_for(&self, session: &str) -> bool {
        self.rows.values().any(|row| {
            row.state == State::Waiting
                && [&row.child, &row.root]
                    .into_iter()
                    .flatten()
                    .any(|who| who.session == session)
        })
    }

    /// The asks under the project `parent` (`projects/{project}`, the root's
    /// project), oldest first: only those under the root session named
    /// `root` when one is, and only those waiting when `waiting`.
    pub fn listed(&self, parent: &str, root: Option<&str>, waiting: bool) -> Vec<ApprovalRow> {
        let under = format!("{parent}/approvals/");
        ordered(
            self.rows
                .values()
                .filter(|row| row.name.starts_with(&under))
                .filter(|row| root.is_none_or(|root| row.root_name == root))
                .filter(|row| !waiting || row.state == State::Waiting)
                .map(|row| self.shown(row))
                .collect(),
        )
    }
}

impl Model for ApprovalIndex {
    const NAME: &'static str = PENDING_APPROVALS;
    const SHAPE: Option<Shape> = Some(stored::SHAPE);

    fn row_changes(&self) -> Vec<Op> {
        stored::changes(self)
    }

    fn rows_saved(&mut self) {
        self.dirty.clear();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        stored::restore(self, docs)
    }

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        ApprovalIndex::project(self, book)
    }

    /// The ask the run's stream last changed, as the resource message.
    fn view(&self, cover: &Cover) -> Option<Any> {
        let root = root_of(Some(cover));
        let request_id = self.last.get(&root)?;
        let row = self.shown(self.rows.get(&(root, request_id.clone()))?);
        Any::from_msg(&row.resource()).ok()
    }
}

/// The index on angzarr-embedded's projector port: every clone is the same
/// fold ([`Held`]), so one instance can be both a catch-up's and the
/// kernel's.
#[derive(Clone, Default)]
pub struct PendingApprovals(Held<ApprovalIndex>);

impl PendingApprovals {
    /// The index kept in `store`: restored from its rows, its catch-up resuming from the marks
    /// committed with them. `fill` reads what a gap is owed.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Projection>,
    ) -> Result<PendingApprovals, ProjectionError> {
        Held::stored(fill, store).map(PendingApprovals)
    }

    /// Where a catch-up of the index resumes: its stored marks; none when held in memory.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        self.0.positions()
    }

    /// Why the last commit to the projection failed, if it did.
    pub fn unpersisted(&self) -> Option<String> {
        self.0.unpersisted()
    }

    /// An empty index whose gaps are read through `fill`.
    pub fn filled(fill: Arc<dyn Fill>) -> PendingApprovals {
        PendingApprovals(Held::new(Some(fill)))
    }

    /// The index, locked.
    pub fn index(&self) -> Lock<'_, ApprovalIndex> {
        self.0.lock()
    }

    /// `read` given the index, locked on the blocking side: for a caller that
    /// is a task, which must not wait on the lock from an async worker.
    pub async fn read_off_worker<R: Send + 'static>(
        &self,
        read: impl FnOnce(&ApprovalIndex) -> R + Send + 'static,
    ) -> R {
        self.0.read_off_worker(read).await
    }

    /// The model's position: it moves each time a change is announced, so a
    /// reader that read the model at a position awaits [`Self::changed`]
    /// from it and loses no change in between.
    pub fn position(&self) -> u64 {
        self.0.position()
    }

    /// Resolves, with the new position, once the model's position is past
    /// `since`: a future, so a watch is a task and parks no thread.
    pub fn changed(&self, since: u64) -> held_projection::Changed<'_, ApprovalIndex> {
        self.0.changed(since)
    }
}

impl held_projection::Behindness for PendingApprovals {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for PendingApprovals {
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

/// `model` caught up from a store: its catch-up, sharing its fold (S32).
pub fn caught_up(model: PendingApprovals) -> CatchUp<PendingApprovals> {
    match model.positions() {
        Some(positions) => CatchUp::tracked(&SOURCES, model, positions),
        None => CatchUp::new(&SOURCES, model),
    }
    .expect("the pending approvals read the runs domain")
}

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<ApprovalIndex as Model>::NAME)
}

/// The domains the index folds.
pub const SOURCES: [&str; 1] = [RUN_DOMAIN];

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
