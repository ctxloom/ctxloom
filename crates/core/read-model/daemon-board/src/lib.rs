//! The user daemon's board (D18, D28 S-d), of every project's streams in the
//! one store (T14): every session
//! stream folded as the session aggregate folds it, and every run stream as
//! the run aggregate folds it, plus the turns each run has ended (which the
//! run's own state forgets). The daemon's policy runner plans from it; it
//! decides nothing itself.
//!
//! The streams are caught up one at a time, in no order across them (there is
//! no global position): a reader never assumes a run's stream was folded
//! after its session's. A tombstone (a purge's `StreamClosed`) closes a stream:
//! it leaves the board, and what follows starts afresh.
//!
//! It is HELD in memory ([`catch_up`] is a `CatchUp::new`), rebuilt from each
//! stream's start by a daemon's first step; started over a projection of its own
//! ([`Boards::stored`]) it keeps each stream's fold as a row written with the fold that made
//! it, restores them at a start and resumes its catch-up from the stored marks. On the projector port it is a
//! [`Held`] (S32): the same instance is registered in the daemon's kernel,
//! answering a session stream's state (`ctxloom.sessions.state.v1.SessionState`)
//! as its view.

mod hosting;
mod stored;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, Cover, EventBook};
use angzarr_embedded::Timestamp;
use angzarr_embedded::{
    Aggregate, Any, CatchUp, PageContext, Payload, PayloadError, ProjectorHandler,
};
use held_projection::{Fill, Held, Lock, Model};
use projection_ports::{Doc, Op, Projection as Store, ProjectionError, Shape};
use runs::{RunEvent, RunState, TurnFailureClass, RUN_DOMAIN};
use sessions::{
    AgentLaunch, ChildAdmitted, IncarnationEnded, Origin, SessionAggregate, SessionEvent,
    SessionRef, SessionState, SESSION_DOMAIN,
};

pub use hosting::{Agent, RestartDue};

/// A turn a run ended: its number, the messages it carried, and how it
/// ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedTurn {
    pub turn: u64,
    pub message_ids: Vec<String>,
    /// It failed (a cut nobody asked for is a failure; an interruption is
    /// not).
    pub failed: bool,
    /// It was cut on purpose: who asked, why, and what the engine said.
    pub interruption: Option<Interruption>,
}

/// A turn deliberately cut (`TurnInterrupted`): by whom (a project id and a
/// session id; absent, the user), for what `cause` (`interrupted`, `closed`,
/// `stopped`, `drained`), and the engine's output while it was cut, in full.
/// The output is for people on request; no agent-facing surface shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interruption {
    pub by: Option<(String, String)>,
    pub cause: String,
    pub output: String,
}

/// How a turn failed: its class and the engine's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnFailure {
    pub class: TurnFailureClass,
    pub detail: String,
}

/// One run stream: its folded state and the turns it ended, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunFold {
    pub state: RunState,
    pub ended_turns: Vec<EndedTurn>,
    /// How its last turn failed, until a later turn of it completed (step
    /// 9: `session show` says it).
    pub last_failure: Option<TurnFailure>,
    /// The words its end was recorded with (a launch that failed); empty
    /// before it ended.
    pub end_detail: String,
    /// The diagnostic its end was recorded with: its code (empty for a run
    /// recorded before it) and its args, flattened.
    pub end_code: String,
    pub end_args: Vec<(String, String)>,
    /// The first prompt submitted in it that says anything, whole.
    pub first_prompt: Option<String>,
}

impl RunFold {
    /// Enqueued and not ended.
    pub fn live(&self) -> bool {
        self.state.mode.is_some() && self.state.ended.is_none()
    }
}

/// A run whose lease lapsed and ended it, and what follows is still owed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lapsed {
    /// The run's stream root, as text.
    pub run: String,
    pub session: String,
    pub incarnation: u32,
    /// Its runner had been started (runner loss), else it is orphaned.
    pub started: bool,
}

/// A distill run whose answer is recorded and waits to be written as the
/// item's form: the write its host owes, found again at a daemon's start when
/// the host died before it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct DistillOwed {
    /// The run's stream root, as text.
    pub run: String,
    /// The session's id.
    pub session: String,
    pub purpose: runs::DistillPurpose,
    pub answer: String,
}

/// The most of a session's first prompt a titler is shown, in bytes.
pub const TITLE_EXCERPT_BYTES: usize = 2048;

/// A live session owed a generated title: untitled, with a prompt to title it
/// from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleOwed {
    /// The session's id.
    pub session: String,
    pub project_id: String,
    pub harp: String,
    pub project_dir: String,
    /// Its first prompt that says anything, cut to [`TITLE_EXCERPT_BYTES`].
    pub prompt: String,
    /// The retitle request it answers; empty for the automatic title.
    pub retitle: String,
    /// The attempt this is, from 1 within the retitle id: the titler run and
    /// its failure are keyed by it.
    pub attempt: u32,
    /// Set when the last attempt failed in a way only a change of what it
    /// depended on cures ([`sessions::TitleFailureKind::NeedsChange`]): the
    /// inputs it failed on. The caller, who can read the current ones, hosts
    /// this attempt only if they differ; a retitle (a new id) is owed with
    /// none set.
    pub needs_change_since: Option<String>,
}

/// A titler attempt that was launched or handed to be, and ended with no
/// answer for want of a daemon (or never began): it counts as a failed
/// attempt, which the daemon records against the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleLost {
    /// The session's id.
    pub session: String,
    pub project_id: String,
    /// The retitle request the attempt answers; empty for the automatic title.
    pub retitle: String,
    pub attempt: u32,
}

/// A titler run whose answer waits to be offered to its session as a title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleDue {
    /// The run's stream root, as text.
    pub run: String,
    /// The session to title (its id), not the titler's own.
    pub session: String,
    pub project_id: String,
    pub answer: String,
}

/// A child an owner admitted: who it is, where it works and how deep.
#[derive(Clone, Debug, PartialEq)]
pub struct Admission {
    pub child: SessionRef,
    pub child_root: String,
    /// The outputs folder the owner's launch was admitted with (the gate's
    /// stamp); empty where none was stamped.
    pub output_dir: String,
    pub depth: u32,
}

impl Admission {
    fn of(admitted: &ChildAdmitted) -> Option<Admission> {
        Some(Admission {
            child: admitted.child.clone()?,
            child_root: admitted.child_root.clone(),
            output_dir: admitted.output_dir.clone(),
            depth: admitted.depth,
        })
    }
}

/// One session stream: its aggregate, and what of its events the aggregate's
/// state does not keep (the launches it made, the clears it was asked).
#[derive(Default)]
struct SessionFold {
    aggregate: sessions::adapters::Session<SessionAggregate>,
    /// The children it admitted, in the order admitted (its `ChildAdmitted`).
    admitted: Vec<Admission>,
    /// Its own launch, as its own stream recorded it.
    own_launch: Option<AgentLaunch>,
    /// The clears it was asked and the daemon has not recorded handing.
    clears: Vec<String>,
    /// Its last incarnation's end: the incarnation and its cause.
    last_end: Option<(u32, String)>,
    /// Every incarnation's end, in the order ended.
    ends: Vec<IncarnationEnded>,
    /// The titler attempts whose launch the daemon recorded handing, by
    /// retitle id and attempt.
    title_handed: BTreeSet<(String, u32)>,
}

impl SessionFold {
    fn fold(&mut self, event: &SessionEvent) {
        match event {
            SessionEvent::ChildAdmitted(admitted) => self.admitted.extend(Admission::of(admitted)),
            SessionEvent::AgentLaunched(launched) => {
                self.own_launch.clone_from(&launched.launch);
            }
            SessionEvent::ClearRequested(clear) => self.clears.push(clear.clear_id.clone()),
            SessionEvent::ClearHanded(handed) => self.clears.retain(|id| *id != handed.clear_id),
            SessionEvent::OneShotHanded(handed) => {
                self.title_handed
                    .insert((handed.retitle.clone(), handed.attempt));
            }
            SessionEvent::IncarnationEnded(ended) => {
                self.last_end = Some((ended.incarnation, ended.cause.clone()));
                self.ends.push(ended.clone());
            }
            _ => {}
        }
    }
}

/// A project's sessions and runs.
#[derive(Default)]
pub struct Board {
    /// Each session stream, by its root's text.
    sessions: BTreeMap<String, SessionFold>,
    /// Each run stream, by its root's text.
    runs: BTreeMap<String, RunFold>,
    /// What changed since the last commit to the projection.
    dirty: Dirty,
}

/// What the projection has not yet been told: the streams folded (or forgotten), by their root's
/// text.
#[derive(Default)]
struct Dirty {
    sessions: BTreeSet<String>,
    runs: BTreeSet<String>,
}

/// A stream root as UUID text; a root that is no UUID is empty.
fn root_text(book: &EventBook) -> String {
    book.cover
        .as_ref()
        .and_then(|cover| cover.root.as_ref())
        .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

/// The text of the run root of `session`'s `incarnation`.
pub fn run_text(session: &str, incarnation: u32) -> String {
    let root = runs::run_root(session, incarnation);
    uuid::Uuid::from_slice(&root.value)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

/// `prompt` cut to [`TITLE_EXCERPT_BYTES`], never splitting a character.
fn excerpt(prompt: &str) -> String {
    prompt[..prompt.floor_char_boundary(TITLE_EXCERPT_BYTES)].to_string()
}

impl Board {
    /// An empty board.
    pub fn new() -> Board {
        Board::default()
    }

    /// Fold `book`, one stream's events after the last folded of it. A
    /// tombstone closes the stream: it leaves the board.
    // One arm per event of the board's streams: its length is their count.
    #[allow(clippy::too_many_lines)]
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let domain = book.cover.as_ref().map_or("", |c| c.aggregate.as_str());
        let root = root_text(book);
        if book.pages.is_empty() {
            return Ok(());
        }
        match domain {
            SESSION_DOMAIN => {
                self.dirty.sessions.insert(root.clone());
                let mut session = self.sessions.remove(&root).unwrap_or_default();
                let mut closed = false;
                for page in &book.pages {
                    if tombstone::is(page) {
                        session = SessionFold::default();
                        closed = true;
                        continue;
                    }
                    let Some(event_page::Body::Event(event)) = &page.body else {
                        continue;
                    };
                    closed = false;
                    let at = PageContext {
                        cover: book.cover.as_ref(),
                        sequence: page.sequence.unwrap_or_default(),
                        meta: page.meta.as_ref(),
                    };
                    let event = SessionEvent::from_any(event)?;
                    session.fold(&event);
                    <sessions::adapters::Session<SessionAggregate> as Aggregate>::apply(
                        &mut session.aggregate,
                        &event,
                        &at,
                    );
                }
                if !closed {
                    self.sessions.insert(root, session);
                }
            }
            RUN_DOMAIN => {
                self.dirty.runs.insert(root.clone());
                let mut run = self.runs.remove(&root).unwrap_or_default();
                let mut closed = false;
                for page in &book.pages {
                    if tombstone::is(page) {
                        run = RunFold::default();
                        closed = true;
                        continue;
                    }
                    let Some(event_page::Body::Event(event)) = &page.body else {
                        continue;
                    };
                    closed = false;
                    let event = RunEvent::from_any(event)?;
                    match &event {
                        RunEvent::TurnCompletedRecorded(done) => {
                            run.last_failure = None;
                            run.ended_turns.push(EndedTurn {
                                turn: done.turn,
                                message_ids: done.message_ids.clone(),
                                failed: false,
                                interruption: None,
                            });
                        }
                        RunEvent::TurnFailedRecorded(failed) => {
                            run.last_failure = Some(TurnFailure {
                                class: failed.class,
                                detail: failed.detail.clone(),
                            });
                            run.ended_turns.push(EndedTurn {
                                turn: failed.turn,
                                message_ids: failed.message_ids.clone(),
                                failed: true,
                                interruption: None,
                            });
                        }
                        RunEvent::TurnInterrupted(cut) => {
                            run.ended_turns.push(EndedTurn {
                                turn: cut.turn,
                                message_ids: cut.message_ids.clone(),
                                failed: false,
                                interruption: Some(Interruption {
                                    by: cut
                                        .requester
                                        .as_ref()
                                        .map(|by| (by.project_id.clone(), by.session.clone())),
                                    cause: cut.cause.clone(),
                                    output: cut.output.clone(),
                                }),
                            });
                        }
                        RunEvent::PromptSubmitted(submitted) => {
                            if run.first_prompt.is_none() && !submitted.prompt.trim().is_empty() {
                                run.first_prompt = Some(submitted.prompt.clone());
                            }
                        }
                        RunEvent::RunEnded(ended) => {
                            run.end_detail = ended.detail.clone();
                            run.end_code = ended.code.clone();
                            run.end_args = ended
                                .args
                                .iter()
                                .map(|a| (a.name.clone(), a.text.clone()))
                                .collect();
                        }
                        _ => {}
                    }
                    runs::apply(
                        &mut run.state,
                        &event,
                        page.sequence.map_or(0, |at| at.sequence),
                        page.meta.as_ref().and_then(|meta| meta.recorded_at),
                    );
                }
                if !closed {
                    self.runs.insert(root, run);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Every session, by its stable id's text, in id order. A stream that
    /// holds only its launch (a hand-off's, before the mint) is no session.
    pub fn sessions(&self) -> impl Iterator<Item = (&str, &SessionState)> {
        self.sessions
            .iter()
            .map(|(id, session)| (id.as_str(), session.aggregate.state()))
            .filter(|(_, state)| !state.harp.is_empty())
    }

    /// Whether the session `harp` of the project `project_id` has a run open,
    /// as its records alone say (no lock file is asked). Some(true): its open
    /// incarnation's run exists and has not ended. Some(false): that run ended
    /// by its holder's or its engine's report or by a stop that was honoured,
    /// or the session records an end and holds no run. None, unproven: the
    /// board does not hold the session, or its record is no proof of either:
    /// no run and no end (a session started by hand through hooks has no run
    /// until it is given one; an incarnation owed whose run was never
    /// enqueued), or a run ended by a lapse, a lost runner or an orphaned
    /// launch, an end the holder never reported (a terminal may still run).
    pub fn run_open(&self, project_id: &str, harp: &str) -> Option<bool> {
        let (id, state) = self
            .sessions()
            .find(|(_, state)| state.project_id == project_id && state.harp == harp)?;
        self.run_open_of(id, state)
    }

    /// The run the session's record answers for: its open incarnation's, else its last's.
    fn run_of(&self, id: &str, state: &SessionState) -> Option<&RunFold> {
        let incarnation = state.open_incarnation.unwrap_or(state.incarnation);
        (incarnation > 0)
            .then(|| self.run(id, incarnation))
            .flatten()
    }

    fn run_open_of(&self, id: &str, state: &SessionState) -> Option<bool> {
        match self.run_of(id, state) {
            Some(run) => match run.state.ended {
                None => Some(true),
                Some(cause) => confirmed_end(&cause).then_some(false),
            },
            // An incarnation owed with no run yet is unproven, whatever an earlier run's end
            // says: the end stands only when no incarnation is open.
            None if state.open_incarnation.is_some() => None,
            // An end the daemon inferred for want of any run (`orphaned`) proves nothing
            // about a terminal that may still run, as a lapse's end does not.
            None if self
                .last_end(id)
                .is_some_and(|(_, cause)| cause == sessions::CAUSE_ORPHANED) =>
            {
                None
            }
            None => state.ended_at.map(|_| false),
        }
    }

    /// The sessions, with the incarnation each owes, that no daemon plan will start and no
    /// opener has enqueued a run for: owner-less (a frontend's, not a child the plan
    /// hosts), an incarnation open, its run not enqueued.
    ///
    /// This bounds, on purpose, S20's hand-started session of the hooks line
    /// (design 7.5) while that line is paused: a station that enqueues a hooks
    /// run for an incarnation this watch ended `orphaned` must open a NEW
    /// incarnation (D-station-lost), never rely on the owed one staying open.
    pub fn unvisited(&self) -> Vec<(String, u32)> {
        self.sessions()
            .filter(|(_, state)| state.owner.is_none())
            .filter_map(|(id, state)| Some((id, state.open_incarnation?)))
            .filter(|(id, incarnation)| self.run(id, *incarnation).is_none())
            .map(|(id, incarnation)| (id.to_string(), incarnation))
            .collect()
    }

    /// The harps of `project_id`'s sessions a move of its directories must wait for: a run
    /// open, an incarnation owed whose run is not enqueued yet, or a run ended unconfirmed
    /// (its terminal may still run there). A session with no run in sight is not waited for.
    pub fn unsettled(&self, project_id: &str) -> Vec<String> {
        let mut harps: Vec<String> = self
            .sessions()
            .filter(|(_, state)| state.project_id == project_id)
            .filter(|(id, state)| match self.run_open_of(id, state) {
                Some(open) => open,
                None => state.open_incarnation.is_some() || self.run_of(id, state).is_some(),
            })
            .map(|(_, state)| state.harp.clone())
            .collect();
        harps.sort();
        harps
    }

    /// The session whose stable id is `id`.
    pub fn session(&self, id: &str) -> Option<&SessionState> {
        self.sessions
            .get(id)
            .map(|session| session.aggregate.state())
            .filter(|state| !state.harp.is_empty())
    }

    /// Every child `owner` (its id) admitted, in the order admitted, held or
    /// not (its state's `children` says which it still holds).
    pub fn admitted(&self, owner: &str) -> &[Admission] {
        self.sessions
            .get(owner)
            .map_or(&[], |session| session.admitted.as_slice())
    }

    /// The launch of `session` (its id): its own `AgentLaunched`. It holds the
    /// inputs its starts are made from (its agent, the launcher's program and
    /// places, its sealed environment). None for a session no launch is known
    /// for.
    pub fn launch_of(&self, session: &str) -> Option<AgentLaunch> {
        self.sessions.get(session)?.own_launch.clone()
    }

    /// The clears `session` was asked and the daemon has not recorded handing,
    /// by id, in the order asked.
    pub fn clears(&self, session: &str) -> &[String] {
        self.sessions
            .get(session)
            .map_or(&[], |session| session.clears.as_slice())
    }

    /// The last incarnation of `session` that ended, and its cause (`orphaned`
    /// for one whose run's owner was lost, T19); none before any ended.
    pub fn last_end(&self, session: &str) -> Option<(u32, &str)> {
        self.sessions
            .get(session)?
            .last_end
            .as_ref()
            .map(|(incarnation, cause)| (*incarnation, cause.as_str()))
    }

    /// Every incarnation of `session` that ended, in the order ended.
    pub fn ends(&self, session: &str) -> &[IncarnationEnded] {
        self.sessions
            .get(session)
            .map_or(&[], |session| session.ends.as_slice())
    }

    /// The session whose harp is `harp`.
    pub fn find(&self, harp: &str) -> Option<(&str, &SessionState)> {
        self.sessions().find(|(_, state)| state.harp == harp)
    }

    /// The distill runs whose answer is recorded and whose outcome is not: the
    /// effect that hosts a run writes it once the run has ended, and a daemon
    /// that restarts before that finds it here again.
    pub fn distills_owed(&self) -> Vec<DistillOwed> {
        self.runs
            .iter()
            .filter_map(|(run, fold)| {
                let state = &fold.state;
                match (&state.distill, &state.answer, state.distill_written) {
                    (Some(purpose), Some(answer), false) => Some(DistillOwed {
                        run: run.clone(),
                        session: state.session.clone(),
                        purpose: purpose.clone(),
                        answer: answer.clone(),
                    }),
                    _ => None,
                }
            })
            .collect()
    }

    /// The sessions owed a generated title at `now`: live, of a person's or a
    /// delegated agent's (a one-shot is never titled), untitled, with a first
    /// prompt, and owed an attempt: the first, or the one after the failures
    /// recorded for the retitle id, when the failure's kind and age allow it
    /// (retryable: under [`sessions::TITLE_RETRYABLE_ATTEMPTS`] and past its backoff;
    /// needs-change: listed with the inputs it failed on, for the caller to
    /// compare). An attempt whose launch was recorded handed, or whose titler
    /// run is enqueued, is asked, and never owed again (rule 6, D28): one that
    /// ended without an answer for want of a daemon to finish it (a stop, a
    /// drain, a lost runner) is [`Board::titles_lost`], a failed attempt.
    pub fn titles_owed(&self, now: Timestamp) -> Vec<TitleOwed> {
        let asked: BTreeSet<(&str, &str, u32)> = self
            .runs
            .values()
            .filter_map(|fold| fold.state.title.as_ref())
            .map(|purpose| {
                (
                    purpose.session.as_str(),
                    purpose.retitle.as_str(),
                    purpose.attempt,
                )
            })
            .collect();
        self.sessions
            .iter()
            .filter_map(|(id, fold)| {
                let state = fold.aggregate.state();
                if !wants_title(state) {
                    return None;
                }
                let failures = sessions::failures_for(state, &state.retitle);
                let attempt = failures + 1;
                if asked.contains(&(id.as_str(), state.retitle.as_str(), attempt))
                    || fold
                        .title_handed
                        .contains(&(state.retitle.clone(), attempt))
                {
                    return None;
                }
                let needs_change_since = retry_gate(state, failures, now)?;
                Some(TitleOwed {
                    session: id.clone(),
                    project_id: state.project_id.clone(),
                    harp: state.harp.clone(),
                    project_dir: state.project_dir.clone(),
                    prompt: excerpt(self.first_prompt_of(id)?),
                    retitle: state.retitle.clone(),
                    attempt: failures + 1,
                    needs_change_since,
                })
            })
            .collect()
    }

    /// The titler attempts asked and lost (rule 6, D28; amending "a lost run is
    /// retried without counting"): the launch was recorded, the run ended
    /// with no answer for want of a daemon, and no failure is recorded for
    /// the attempt yet. Each is a failed attempt for the daemon to record, so
    /// it is retried under the backoff and the cap, never at once.
    pub fn titles_lost(&self) -> Vec<TitleLost> {
        self.runs
            .values()
            .filter(|fold| lost(&fold.state))
            .filter_map(|fold| fold.state.title.as_ref())
            .filter_map(|purpose| {
                self.owed_a_failure(&purpose.session, &purpose.retitle, purpose.attempt)
            })
            .collect()
    }

    /// The titler attempts recorded handed to which no run was ever enqueued:
    /// the daemon died between the record and the launch. Only a daemon that
    /// has launched nothing yet can say so (a live one has launches in
    /// flight), so it asks once, at its start.
    pub fn titles_handed_unrun(&self) -> Vec<TitleLost> {
        let enqueued: BTreeSet<(&str, &str, u32)> = self
            .runs
            .values()
            .filter_map(|fold| fold.state.title.as_ref())
            .map(|purpose| {
                (
                    purpose.session.as_str(),
                    purpose.retitle.as_str(),
                    purpose.attempt,
                )
            })
            .collect();
        self.sessions
            .iter()
            .flat_map(|(id, fold)| {
                fold.title_handed
                    .iter()
                    .filter(|(retitle, attempt)| {
                        !enqueued.contains(&(id.as_str(), retitle.as_str(), *attempt))
                    })
                    .map(move |(retitle, attempt)| (id, retitle, *attempt))
            })
            .filter_map(|(id, retitle, attempt)| self.owed_a_failure(id, retitle, attempt))
            .collect()
    }

    /// `attempt` for `retitle` of `session` as a failure owed it: the
    /// session is live, still wants that retitle's title, and holds exactly
    /// the failures before it.
    fn owed_a_failure(&self, session: &str, retitle: &str, attempt: u32) -> Option<TitleLost> {
        let state = self.sessions.get(session)?.aggregate.state();
        let current = !state.closed && state.open_incarnation.is_some();
        (current
            && wants_title(state)
            && state.retitle == retitle
            && sessions::failures_for(state, retitle) + 1 == attempt)
            .then(|| TitleLost {
                session: session.to_string(),
                project_id: state.project_id.clone(),
                retitle: retitle.to_string(),
                attempt,
            })
    }

    /// The first prompt that says anything of the session `session` (its id),
    /// from the earliest of its runs that has one: the transcript is the
    /// runs' (ruling "Capture").
    fn first_prompt_of(&self, session: &str) -> Option<&str> {
        self.runs
            .values()
            .filter(|run| run.state.session == session)
            .filter_map(|run| Some((run.state.incarnation, run.first_prompt.as_deref()?)))
            .min_by_key(|(incarnation, _)| *incarnation)
            .map(|(_, prompt)| prompt)
    }

    /// The ids of the sessions a generated title is wanted for and no titler
    /// has yet failed for: live, a person's or a delegated agent's, untitled,
    /// with a first prompt. Whether the project's config names a titler is
    /// not the board's to say; a reader that shows "titling off" asks it of
    /// these.
    pub fn awaiting_titler(&self) -> BTreeSet<String> {
        self.sessions
            .iter()
            .filter(|(id, fold)| {
                let state = fold.aggregate.state();
                wants_title(state)
                    && self.first_prompt_of(id).is_some()
                    && sessions::failures_for(state, &state.retitle) == 0
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The titler runs whose answer is recorded and whose outcome is not: a
    /// policy offers each to its session, and a daemon that restarts
    /// mid-way finds it here again.
    pub fn titles_due(&self) -> Vec<TitleDue> {
        self.runs
            .iter()
            .filter_map(|(run, fold)| {
                let state = &fold.state;
                match (&state.title, &state.answer, state.title_written) {
                    (Some(purpose), Some(answer), false) => Some(TitleDue {
                        run: run.clone(),
                        session: purpose.session.clone(),
                        project_id: purpose.project_id.clone(),
                        answer: answer.clone(),
                    }),
                    _ => None,
                }
            })
            .collect()
    }

    /// The runs of `mode` enqueued and not ended, each as its session's id
    /// and its run's root (text), in run order: what a daemon hosting
    /// one-shots counts and stops, from the record and no table of its own.
    pub fn live_runs(&self, mode: runs::RunMode) -> Vec<(String, String)> {
        self.runs
            .iter()
            .filter(|(_, fold)| fold.live() && fold.state.mode == Some(mode))
            .map(|(run, fold)| (fold.state.session.clone(), run.clone()))
            .collect()
    }

    /// The runs a lease's lapse ended (P5) whose session's incarnation is
    /// not yet ended: what still follows each of them (its incarnation
    /// ended `orphaned`, its checkout let go).
    pub fn lapsed(&self) -> Vec<Lapsed> {
        self.runs
            .iter()
            .filter(|(_, fold)| {
                fold.end_detail == runs::LEASE_EXPIRED
                    && matches!(
                        fold.state.ended,
                        Some(runs::EndCause::RunnerLoss | runs::EndCause::LaunchOrphaned)
                    )
            })
            .filter(|(_, fold)| {
                !self
                    .ends(&fold.state.session)
                    .iter()
                    .any(|ended| ended.incarnation == fold.state.incarnation)
            })
            .map(|(run, fold)| Lapsed {
                run: run.clone(),
                session: fold.state.session.clone(),
                incarnation: fold.state.incarnation,
                started: fold.state.runner_started.is_some(),
            })
            .collect()
    }

    /// The run whose stream root is `root` (text), if the board holds it.
    pub fn run_of_root(&self, root: &str) -> Option<&RunFold> {
        self.runs.get(root)
    }

    /// The run of `session`'s `incarnation`, if its stream holds one.
    pub fn run(&self, session: &str, incarnation: u32) -> Option<&RunFold> {
        self.runs.get(&run_text(session, incarnation))
    }
}

impl Model for Board {
    const NAME: &'static str = "daemon-board";
    const SHAPE: Option<Shape> = Some(stored::SHAPE);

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
        Board::project(self, book)
    }

    /// A session stream's state, as the session aggregate folds it; a run
    /// stream has no view here.
    fn view(&self, cover: &Cover) -> Option<Any> {
        if cover.aggregate != SESSION_DOMAIN {
            return None;
        }
        let root = cover.root.as_ref()?;
        let id = uuid::Uuid::from_slice(&root.value)
            .ok()?
            .hyphenated()
            .to_string();
        let state = sessions_proto::state::v1::SessionState::from(self.session(&id)?.clone());
        Any::from_msg(&state).ok()
    }
}

/// The board on angzarr-embedded's projector port: every clone is the same
/// fold ([`Held`]), so one instance is both the daemon's catch-up's and its
/// kernel's.
#[derive(Clone, Default)]
pub struct Boards(Held<Board>);

impl Boards {
    /// The board kept in `store`: restored from its rows, the catch-up resuming from the marks
    /// committed with them. `fill` reads what a gap is owed.
    ///
    /// # Errors
    ///
    /// [`ProjectionError`] where the projection cannot be read or holds rows this build cannot.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Store>,
    ) -> Result<Boards, ProjectionError> {
        Held::stored(fill, store).map(Boards)
    }

    /// Where a catch-up of the board resumes: its stored marks; none when held in memory.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        self.0.positions()
    }

    /// Why the last commit to the projection failed, if it did.
    pub fn unpersisted(&self) -> Option<String> {
        self.0.unpersisted()
    }

    /// An empty board whose gaps are read through `fill`.
    pub fn filled(fill: Arc<dyn Fill>) -> Boards {
        Boards(Held::new(Some(fill)))
    }

    /// The board, locked.
    pub fn board(&self) -> Lock<'_, Board> {
        self.0.lock()
    }

    /// The board, locked if its lock is free; none while it is held.
    pub fn try_board(&self) -> Option<Lock<'_, Board>> {
        self.0.try_lock()
    }

    /// The model's position: it moves each time a change is announced, so a
    /// reader that read the model at a position awaits [`Self::changed`]
    /// from it and loses no change in between.
    pub fn position(&self) -> u64 {
        self.0.position()
    }

    /// How many tasks await [`Self::changed`] now (a test's forcing point).
    pub fn awaiting(&self) -> usize {
        self.0.awaiting()
    }

    /// Resolves, with the new position, once the model's position is past
    /// `since`: a future, so a watch is a task and parks no thread.
    pub fn changed(&self, since: u64) -> held_projection::Changed<'_, Board> {
        self.0.changed(since)
    }
}

impl held_projection::Behindness for Boards {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.behind()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        self.0.try_behind()
    }
}

impl ProjectorHandler for Boards {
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

/// Whether a run's end is CONFIRMED: its holder or its engine reported it, or a stop that was
/// requested was honoured (a drain's included, `Drained`; a drain that gave up on the run,
/// `DrainInterrupted`, is the daemon's own end and proves nothing). An allow-list, so a cause added later reads
/// unproven until it is listed: an end the daemon only inferred (a lapse, a lost runner, an
/// orphaned launch) proves nothing about a terminal that may still run.
fn confirmed_end(cause: &runs::EndCause) -> bool {
    use runs::EndCause;
    matches!(
        cause,
        EndCause::Stopped
            | EndCause::RunnerExit
            | EndCause::LaunchFailed
            | EndCause::IdleReaped
            | EndCause::Drained
    )
}

/// The read model's descriptor, generated from `proto/ctxloom/readmodels`: its name and the
/// aggregates of the events that name it.
pub fn descriptor() -> angzarr_embedded::v1::ComponentDescriptor {
    held_projection::declared(<Board as Model>::NAME)
}

/// The domains the board folds.
pub const SOURCES: [&str; 2] = [SESSION_DOMAIN, RUN_DOMAIN];

/// An empty board on the projector port, held in memory, to catch up from a
/// store.
pub fn catch_up() -> CatchUp<Boards> {
    caught_up(Boards::default())
}

/// `boards` caught up from a store: its catch-up, sharing its fold (S32).
pub fn caught_up(boards: Boards) -> CatchUp<Boards> {
    match boards.positions() {
        Some(positions) => CatchUp::tracked(&SOURCES, boards, positions),
        None => CatchUp::new(&SOURCES, boards),
    }
    .expect("the board reads the session and run domains")
}

/// Whether a titler run ended with no answer, for want of a daemon to see it
/// through: not a failure of the titler.
fn lost(run: &runs::RunState) -> bool {
    use runs::EndCause;
    run.answer.is_none()
        && matches!(
            run.ended,
            Some(
                EndCause::Stopped
                    | EndCause::RunnerLoss
                    | EndCause::Drained
                    | EndCause::DrainInterrupted
                    | EndCause::LaunchOrphaned
            )
        )
}

/// Whether a generated title is wanted for the session: live, of a person's
/// or a delegated agent's (a one-shot is never titled), and untitled or
/// asked to be retitled.
fn wants_title(state: &sessions::SessionState) -> bool {
    let titlable = matches!(state.origin, Some(Origin::Session | Origin::Agent));
    let live = !state.closed && state.open_incarnation.is_some();
    let wanted = !state.titled || !state.retitle.is_empty();
    titlable && live && wanted
}

/// Whether the session, after `failures` failures of its titler for its
/// retitle id, is owed another attempt at `now`: `None` when not, else the
/// inputs a needs-change failure failed on (`Some(None)`: no failure to wait
/// on).
fn retry_gate(
    state: &sessions::SessionState,
    failures: u32,
    now: Timestamp,
) -> Option<Option<String>> {
    if failures == 0 {
        return Some(None);
    }
    if state.title_failure_kind == i32::from(sessions::TitleFailureKind::NeedsChange) {
        return Some(Some(state.title_failure_inputs.clone()));
    }
    let due = sessions::title_retry_at(state.title_failed_at.unwrap_or_default(), failures)?;
    (now.seconds >= due.seconds).then_some(None)
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
