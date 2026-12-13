//! The daemon's policy runner, planned (D28 S-d, S-e): what the holder of the
//! policy lock does next for one project, from the project's [`Board`] and
//! [`Pending`] messages (owed state, never an event's arrival) and what this
//! daemon hosts now. Pure: the daemon sends what [`plan`] answers, and marks a
//! step's key done once it took effect, so a step is not tried again in this
//! process; a restart plans from 0, and the daemon drops from the plan each
//! message the store already holds ([`Sent::message`]), which would only be
//! answered DUPLICATE after loading its owner's stream.
//!
//! The children of an engine a runner hosts (`sessions::runner_hosts`) are
//! claimed, minted, closed by cascade and told to their owner at a run's end
//! by the policies (`ctxloom-policies`): the plan skips those steps for them.
//! It still starts their runs, and ends and stops them; their turns and their
//! clears are the run feed's (the runner reads them from it), so it plans no
//! clear, feed or delivery for them. Every other engine's children
//! keep every step.
//!
//! The steps, in the order planned:
//!
//! - launch (K2): a child an owner holds whose session its store does not
//!   hold yet is claimed and minted ([`crate::launch`]); its launch's prompt
//!   then goes to it as a wake, `launch:<child>`;
//! - cascade (D29) and child ended: a closed owner closes each child it
//!   holds; a closed child is ended on its owner;
//! - notice: each turn a child's run ended is told to its owner, a message
//!   `notice:<child>:<incarnation>:<turn>`, a wake;
//! - re-host (T19, s4-Q9): a child whose last incarnation was lost (ended
//!   `orphaned`: its host, a killed daemon, was lost) is owed its next
//!   incarnation, `rehost:<child>:<n+1>`, the daemon counting its recent
//!   re-hosts as the evidence; one a draining daemon handed over (ended
//!   `drained`, s4-Q4) likewise, for the cause `drain`, never counted;
//! - start (D2): a child with an incarnation owed and no run enqueued for it
//!   is started, a long-lived child the daemon hosts, resuming its engine's
//!   own conversation from its second incarnation on;
//! - clear (M1): each clear asked of a hosted child no runner hosts is handed to it once, and
//!   is planned AHEAD of feed and delivery, so a task sent after it follows it;
//! - feed (rule 6, owner redesign 2026-12-05): what a hosted run recorded
//!   (`TurnQueued`, `MessagesJoined`) and no `TurnFed` has dropped, the buffer
//!   `pending-messages` holds, is handed to its child in the order recorded,
//!   and each entry then recorded fed (`fed:<run>:<turn>:<first id>:<count>`);
//!   an entry fed in this process is left out until its record is folded;
//! - delivery (S-a): a session the daemon hosts with messages pending is
//!   given its next turn ([`crate::deliver`]), `send:<message_id>`, and the
//!   messages that turn carries are handed to the child in the same step; it
//!   is planned AFTER the feed, so what was recorded earlier reaches the
//!   child first;
//! - end (D13, D14): a hosted child whose session closed is ended;
//! - stop (S19, OD-57): a hosted child whose run was asked to stop has its
//!   run stopped, the child left open;
//! - title: a live untitled session with a prompt is owed a titler, hosted
//!   once, `title:<session>` (the policy of [`crate::title_written`] follows
//!   its answer).
//!
//! Only this project's sessions are planned, though one board holds every
//! project's (the one store, T14); a step on one of them reaches across to
//! another project where its owner or child is (step 8 U2b): an owner's
//! plan launches and closes its child there, a child's plan tells and ends
//! it on its owner there. Each step is planned by one project alone.

use std::collections::{BTreeMap, BTreeSet};

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::Timestamp;
use daemon_board::{run_text, Board, TitleOwed};
use pending_messages::{PendingMessage, Unfed};
use sessions::{Delivery, SendMessage, SessionRef, SessionState};

use crate::{
    cascade, child_ended, deliver, launch, launch_failed, session_cover, Keyed, KeyedFact, Mint,
    RunGate,
};

/// The engines with a child adapter (OD-58): a child the daemon hosts on one
/// takes the deliveries its engine honours over its stream (D15). The composition
/// root's `hosted_engines` is held to this list by its test, so an engine
/// given a child adapter is granted here too.
pub const CHILD_ENGINES: &[&str] = &["claude-code", "opencode"];

/// The engine a child runs on when neither its launch nor its daemon names
/// one.
pub const CHILD_ENGINE: &str = "claude-code";

/// Whether the session `id` on `board` is a runner-hosted child; one the
/// board does not hold is not.
fn hosted_by_runner(board: &Board, id: &str) -> bool {
    board
        .session(id)
        .is_some_and(|session| sessions::runner_hosts(&session.engine))
}

/// A command (or a fact) to send to `project_id`'s store, under `key`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub key: String,
    pub project_id: String,
    pub book: CommandBook,
}

impl Sent {
    /// The message this sends and the session (its id text) it is sent to,
    /// when it is a `SendMessage`: what the store holds once it is sent.
    pub fn message(&self) -> Option<(String, String)> {
        use angzarr_embedded::v1::command_page::Body;
        use angzarr_embedded::Payload as _;
        let Some(Body::Command(command)) = self.book.page.as_ref()?.body.as_ref() else {
            return None;
        };
        let sessions::SessionCommand::SendMessage(send) =
            sessions::SessionCommand::from_any(command.payload.as_ref()?).ok()?
        else {
            return None;
        };
        let root = self.book.cover.as_ref()?.root.as_ref()?;
        let session = uuid::Uuid::from_slice(&root.value).ok()?;
        Some((session.hyphenated().to_string(), send.message_id))
    }
}

impl<C: angzarr_embedded::markup::DomainMessage> From<Keyed<C>> for Sent {
    fn from(keyed: Keyed<C>) -> Sent {
        Sent {
            book: keyed.book(),
            key: keyed.key,
            project_id: keyed.project_id,
        }
    }
}

impl<F: angzarr_embedded::markup::DomainMessage> From<KeyedFact<F>> for Sent {
    fn from(keyed: KeyedFact<F>) -> Sent {
        Sent {
            book: keyed.book(),
            key: keyed.external_id,
            project_id: keyed.project_id,
        }
    }
}

/// What a run of a session is, for the daemon's steps on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunAt {
    /// The session's stable id.
    pub session: String,
    pub incarnation: u32,
}

impl RunAt {
    /// The run's root, as text.
    pub fn run(&self) -> String {
        run_text(&self.session, self.incarnation)
    }
}

/// One step of the daemon's plan, each under its key.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Send a keyed command or fact.
    Send(Sent),
    /// Claim and mint a child; either refused, record `failed` instead.
    Launch {
        key: String,
        mint: Box<Mint>,
        failed: Sent,
    },
    /// Host a run for a child: enqueue it and start its engine, resuming
    /// the engine's own session `resume` (its bound native id) when there
    /// is one to resume (an incarnation after the first).
    Start {
        key: String,
        at: RunAt,
        harp: String,
        engine: String,
        project_dir: String,
        resume: Option<String>,
    },
    /// Owe a lost child its next incarnation, `at` (T19): the daemon sends
    /// `RehostSession`; the session refuses it for the budget on its own
    /// re-host history, and `owner` is told the child ended.
    Rehost {
        key: String,
        at: RunAt,
        harp: String,
        owner: SessionRef,
        /// Why it is owed: `rehost` (its host was lost, counted against
        /// its budget) or `drain` (a draining daemon handed it over, s4-Q5,
        /// never counted).
        cause: String,
    },
    /// Hand the hosted child what its run recorded and no fed record has
    /// dropped (the buffer of `pending-messages`), in the order recorded.
    Feed {
        key: String,
        at: RunAt,
        entries: Vec<Unfed>,
    },
    /// Give the hosted child's run its next turn: send `queue` (a
    /// `QueueTurn`), then hand the child `messages`, the ones it carries.
    Deliver {
        key: String,
        at: RunAt,
        queue: Sent,
        messages: Vec<PendingMessage>,
    },
    /// Hand the clear `clear_id` to the hosted child.
    Clear {
        key: String,
        at: RunAt,
        clear_id: String,
    },
    /// End the hosted child, its session closed (by `closed_by`: absent, the
    /// user).
    End {
        key: String,
        at: RunAt,
        closed_by: Option<SessionRef>,
    },
    /// Stop the hosted child's run, which its stream asked (S19's `session
    /// stop`, OD-57): its engine ends, the child stays open.
    Stop { key: String, at: RunAt },
    /// Host a titler for a session owed a generated title (`title:<session>`).
    Title { key: String, owed: TitleOwed },
}

impl Step {
    /// Whether it delivers a session's pending messages to its run as its
    /// next turn ([`crate::deliver`], keyed `send:<message_id>`): what a
    /// draining daemon no longer does (s4-Q4), the messages left pending
    /// for the daemon that re-hosts the child.
    pub fn delivers(&self) -> bool {
        matches!(self, Step::Deliver { .. })
    }

    /// The step's key: what the daemon marks done.
    pub fn key(&self) -> &str {
        match self {
            Step::Send(sent) => &sent.key,
            Step::Launch { key, .. }
            | Step::Start { key, .. }
            | Step::Rehost { key, .. }
            | Step::Feed { key, .. }
            | Step::Deliver { key, .. }
            | Step::Clear { key, .. }
            | Step::End { key, .. }
            | Step::Stop { key, .. }
            | Step::Title { key, .. } => key,
        }
    }
}

/// What a plan is made from.
pub struct Scene<'a> {
    /// The project planned for: whose store `board` and `pending` are of.
    pub project_id: &'a str,
    pub board: &'a Board,
    /// What each session (stable id) is owed, copied out of the pending
    /// messages (`Pending::owed`) before the board is locked, so a plan holds
    /// no second projection's lock; one with nothing owed is absent.
    pub pending: &'a BTreeMap<String, Vec<PendingMessage>>,
    /// What each run (its root's text) recorded and no fed record dropped,
    /// copied out of the pending messages likewise (`Pending::unfed_runs`);
    /// a run with none is absent.
    pub unfed: &'a BTreeMap<String, Vec<Unfed>>,
    /// The keys of the notices the holds of the children's reports wait on
    /// ([`awaited_notices`]) that their owners' streams hold, copied out of
    /// the pending messages likewise.
    pub told: &'a BTreeSet<String>,
    /// The runs (their roots' text) this daemon hosts now.
    pub hosted: &'a BTreeSet<String>,
    /// The keys of the steps already taken in this process.
    pub done: &'a BTreeSet<String>,
    /// The instant of the plan: what a titler's backoff is measured to.
    pub now: Timestamp,
}

impl<'a> Scene<'a> {
    /// The board's sessions of this scene's project, by stable id: one board
    /// holds every project's (T14), and a plan is its project's alone.
    fn sessions(&self) -> impl Iterator<Item = (&'a str, &'a SessionState)> + '_ {
        self.board
            .sessions()
            .filter(|(_, session)| session.project_id == self.project_id)
    }
}

/// The reference to `session` of this project.
fn here(project_id: &str, session: &str) -> SessionRef {
    SessionRef {
        project_id: project_id.to_string(),
        session: session.to_string(),
    }
}

/// The steps for `scene`, none already done.
pub fn plan(scene: &Scene<'_>) -> Vec<Step> {
    let mut steps = Vec::new();
    launches(scene, &mut steps);
    closes(scene, &mut steps);
    notices(scene, &mut steps);
    rehosts(scene, &mut steps);
    runs(scene, &mut steps);
    titles(scene, &mut steps);
    steps.retain(|step| !scene.done.contains(step.key()));
    steps
}

/// The titles owed: a titler is hosted for each live untitled session of this
/// project that has a prompt, once for each attempt
/// ([`crate::title_run_key`]).
fn titles(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    steps.extend(
        scene
            .board
            .titles_owed(scene.now)
            .into_iter()
            .filter(|owed| owed.project_id == scene.project_id)
            .map(|owed| Step::Title {
                key: crate::title_run_key(&owed),
                owed,
            }),
    );
}

/// The launches owed, and each launched child's first task: its owner's
/// plan's, a child in another project's too (step 8 Q1), minted in its own
/// project (one store holds every project's, T14).
fn launches(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (owner_id, owner) in scene.sessions() {
        let owner_ref = here(scene.project_id, owner_id);
        for admitted in scene.board.admitted(owner_id) {
            let child = &admitted.child;
            let held = owner
                .children
                .iter()
                .any(|c| c.session.as_ref() == Some(child));
            // The child's launch is recorded before its owner admits it; one
            // not yet folded waits for the next round.
            let Some(launched) = scene.board.launch_of(&child.session) else {
                continue;
            };
            match scene.board.session(&child.session) {
                // A runner-hosted child is claimed and minted by the policies.
                None if held && sessions::runner_hosts(&launched.engine) => {}
                None if held => {
                    let (Some(mint), Some(failed)) = (
                        launch(&owner_ref, admitted, &launched),
                        launch_failed(&owner_ref, child, "sessions-launch-refused"),
                    ) else {
                        continue;
                    };
                    steps.push(Step::Launch {
                        key: mint.mint.key.clone(),
                        mint: Box::new(mint),
                        failed: failed.into(),
                    });
                }
                Some(state) if !state.closed && !launched.prompt.trim().is_empty() => {
                    if let Some(sent) = prompt(child, &launched.prompt) {
                        steps.push(Step::Send(sent));
                    }
                }
                _ => {}
            }
        }
    }
}

/// A launched child's first task, as a wake keyed `launch:<child>`.
fn prompt(child: &SessionRef, text: &str) -> Option<Sent> {
    let key = format!("launch:{}", child.session);
    Some(
        Keyed {
            project_id: child.project_id.clone(),
            cover: session_cover(&child.session)?,
            key: key.clone(),
            command: SendMessage {
                message_id: key,
                delivery: Delivery::Wake,
                text: text.to_string(),
                requester: None,
                in_reply_to: None,
                record_unwakeable: false,
                sender_turn: None,
                notice_of: None,
            },
        }
        .into(),
    )
}

/// The cascade of each closed owner, and the end of each closed child on its
/// owner.
fn closes(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (id, session) in scene.sessions().filter(|(_, s)| s.closed) {
        let me = here(scene.project_id, id);
        // Every child it holds, one in another project too (step 8 U2b):
        // its close is sent to that project's store (one board, T14).
        // A runner-hosted child's close is the cascade policy's.
        let cascaded: Vec<_> = session
            .children
            .iter()
            .filter(|child| {
                child
                    .session
                    .as_ref()
                    .is_none_or(|held| !hosted_by_runner(scene.board, &held.session))
            })
            .cloned()
            .collect();
        steps.extend(
            cascade(&me, &cascaded)
                .into_iter()
                .map(|k| Step::Send(k.into())),
        );
        let Some(owner) = session.owner.as_ref() else {
            continue;
        };
        let holds = scene
            .board
            .session(&owner.session)
            .is_some_and(|o| o.children.iter().any(|c| c.session.as_ref() == Some(&me)));
        let closed = sessions::SessionClosed {
            cause: session.closed_cause.clone(),
            requester: session.closed_by.clone(),
            ..Default::default()
        };
        // Its owner, in this project or another (step 8 U2b).
        if holds {
            steps.extend(child_ended(&me, owner, &closed).map(|k| Step::Send(k.into())));
        }
    }
}

/// The one line an owner is told of a turn cut on purpose, or none: its own
/// interrupt is no news, and a close, stop or drain is told as the run's end.
/// The engine's output is never in it.
fn interrupted_line(
    board: &Board,
    cut: &daemon_board::Interruption,
    owner: &SessionRef,
    child: &str,
) -> Option<String> {
    let own = cut.by.as_ref().is_some_and(|(_, by)| by == &owner.session);
    if cut.cause != INTERRUPTED || own {
        return None;
    }
    let who = cut.by.as_ref().map_or("the user".to_string(), |(_, by)| {
        board
            .session(by)
            .map_or_else(|| by.clone(), |session| session.harp.clone())
    });
    Some(format!("child {child}'s turn was interrupted by {who}"))
}

/// Each turn a child's run ended, told to its open owner, in this project
/// or another (step 8 U2b): the child's project's plan tells it.
fn notices(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (id, child) in scene.sessions() {
        let Some(owner_ref) = child.owner.as_ref() else {
            continue;
        };
        let Some(owner) = scene
            .board
            .session(&owner_ref.session)
            .filter(|o| !o.closed)
        else {
            continue;
        };
        let Some(cover) = session_cover(&owner_ref.session) else {
            continue;
        };
        let owner_takes = sessions::told_by_the_daemon(owner);
        // Each incarnation its run ended, but one a re-host continues.
        let me = here(scene.project_id, id);
        for ended in scene.board.ends(id) {
            // A lost child with a native session is re-hosted, and a drain or
            // restart is continued: none is news. A lost child with none is
            // started fresh, or, its budget spent, left ended and told once
            // (its end says so in `notice_parent`).
            let continued = match ended.cause.as_str() {
                ORPHANED => !child.native_id.is_empty(),
                ENDED_DRAINED | ENDED_RESTARTED => true,
                _ => false,
            };
            if continued {
                continue;
            }
            // A close its own owner asked for is no news to the owner.
            if ended.cause == ENDED_CLOSED && child.closed_by.as_ref() == Some(owner_ref) {
                continue;
            }
            // A runner-hosted child's end is told by the owner-notice policy.
            if sessions::runner_hosts(&child.engine) {
                continue;
            }
            if let Some(told) = crate::notice(&me, &child.harp, owner_ref, ended, &owner_takes) {
                steps.push(Step::Send(told.into()));
            }
        }
        // A runner-hosted child's turn ends are told by the owner-notice policy.
        let told_by_the_loop = !sessions::runner_hosts(&child.engine);
        for incarnation in (1..=child.incarnation).filter(|_| told_by_the_loop) {
            let Some(run) = scene.board.run(id, incarnation) else {
                continue;
            };
            for ended in &run.ended_turns {
                let Some((key, text)) =
                    turn_notice(scene.board, id, &child.harp, owner_ref, incarnation, ended)
                else {
                    continue;
                };
                steps.push(Step::Send(
                    Keyed {
                        project_id: owner_ref.project_id.clone(),
                        cover: cover.clone(),
                        key: key.clone(),
                        command: SendMessage {
                            message_id: key,
                            delivery: Delivery::Wake,
                            text,
                            requester: None,
                            in_reply_to: None,
                            record_unwakeable: true,
                            sender_turn: None,
                            // The owner's session records it as nothing when
                            // this turn already sent it a message.
                            notice_of: Some(sessions::ChildTurn {
                                session: id.to_string(),
                                incarnation,
                                turn: ended.turn,
                            }),
                        },
                    }
                    .into(),
                ));
            }
        }
        // Its titler failed: its owner is told once, by a notice keyed to the
        // attempt.
        if let Some(retitle) = child.title_failed_for.as_deref() {
            let key = format!("{}{id}:title:{retitle}", crate::NOTICE_PREFIX);
            steps.push(Step::Send(
                Keyed {
                    project_id: owner_ref.project_id.clone(),
                    cover: cover.clone(),
                    key: key.clone(),
                    command: SendMessage {
                        message_id: key,
                        delivery: Delivery::Wake,
                        text: format!(
                            "child {} was not given a generated title: {}",
                            child.harp, child.title_failure
                        ),
                        requester: None,
                        in_reply_to: None,
                        record_unwakeable: true,
                        sender_turn: None,
                        notice_of: None,
                    },
                }
                .into(),
            ));
        }
    }
}

/// The notice `owner` is told of `child`'s (harp `harp`) turn `ended` of its
/// run `incarnation`: its key, `notice:<child>:<incarnation>:<turn>`, and its
/// line; none when the turn tells the owner nothing. A turn cut on purpose is
/// no failure: told only when someone else cut it, as one line.
fn turn_notice(
    board: &Board,
    child: &str,
    harp: &str,
    owner: &SessionRef,
    incarnation: u32,
    ended: &daemon_board::EndedTurn,
) -> Option<(String, String)> {
    let key = format!(
        "{}{child}:{incarnation}:{}",
        crate::NOTICE_PREFIX,
        ended.turn
    );
    let text = match &ended.interruption {
        Some(cut) => interrupted_line(board, cut, owner, harp)?,
        None => {
            let how = if ended.failed { "failed" } else { "finished" };
            format!(
                "child {harp} {how} its turn for {}",
                ended.message_ids.join(", ")
            )
        }
    };
    Some((key, text))
}

/// The key of the notice the last turn `child` (its state `session`) ended
/// owes its owner, none when it ended none or that turn tells nothing: what
/// the hold on its reports waits for ([`crate::unheld`]).
pub(crate) fn last_turn_notice(
    board: &Board,
    child: &str,
    session: &SessionState,
) -> Option<String> {
    let owner = session.owner.as_ref()?;
    let (incarnation, ended) = last_ended_turn(board, child, session)?;
    turn_notice(board, child, &session.harp, owner, incarnation, ended).map(|(key, _)| key)
}

/// The last turn `child` (its state `session`) ended, with the incarnation
/// of the run it ended in.
pub(crate) fn last_ended_turn<'a>(
    board: &'a Board,
    child: &str,
    session: &SessionState,
) -> Option<(u32, &'a daemon_board::EndedTurn)> {
    (1..=session.incarnation).rev().find_map(|incarnation| {
        let last = board.run(child, incarnation)?.ended_turns.last()?;
        Some((incarnation, last))
    })
}

/// The keys of the notices `owner`'s children's reports wait on: for each
/// child it holds, the notice its last ended turn owes it, when one does
/// ([`crate::unheld`]). Read from the board; which of them the owner's
/// stream holds is the pending messages' to say.
pub fn awaited_notices(board: &Board, owner: &str) -> Vec<String> {
    let Some(state) = board.session(owner) else {
        return Vec::new();
    };
    state
        .children
        .iter()
        .filter_map(|held| held.session.as_ref())
        .filter_map(|child| {
            let session = board.session(&child.session)?;
            last_turn_notice(board, &child.session, session)
        })
        .collect()
}

/// Why a run's incarnation ends when its owner (its host) was lost.
const ORPHANED: &str = "orphaned";

/// Why a hosted child's incarnation ends when a draining daemon ended it to
/// hand it over to the next daemon (OD-54).
pub const ENDED_DRAINED: &str = "drained";

/// Why a hosted child's incarnation ends when its session was closed and the
/// daemon ended its engine for it.
pub const ENDED_CLOSED: &str = "closed";

/// The cause a `TurnInterrupted` records for an interrupt message (the
/// others are the run's stop: `closed`, `stopped`, `drained`).
pub const INTERRUPTED: &str = "interrupted";

/// Why a hosted child's incarnation ends when the daemon ended its engine to
/// restart it with resume (step 10e Stage 2a): the session owes the next
/// incarnation, cause `restart`.
pub const ENDED_RESTARTED: &str = "restarted";

/// Whether the run was asked to end for good (`stopped`, `closed`): the daemon's own hand-over and
/// restart record a stop too, and those children are continued.
fn asks_to_end(run: &runs::RunState) -> bool {
    run.stop_requested && ![ENDED_DRAINED, ENDED_RESTARTED].contains(&run.stop_cause.as_str())
}

/// Each child of this project whose last incarnation was lost (cause
/// `rehost`) or handed over by a draining daemon (cause `drain`, s4-Q5), and
/// is neither closed nor owed another: its re-host. A child with
/// no native session has no conversation to resume, and is left ended.
fn rehosts(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (id, session) in scene.sessions() {
        let Some(owner) = session.owner.clone() else {
            continue;
        };
        // A restart owed proceeds however the incarnation ended: the daemon
        // ended it for the restart, or the engine exited first (an engine
        // exit forces Idle, step 10e Stage 2a).
        let cause = match scene.board.last_end(id) {
            _ if session.restart_owed.is_some() => sessions::RESTARTED,
            Some((n, ORPHANED)) if n == session.incarnation => sessions::REHOSTED,
            Some((n, ENDED_DRAINED)) if n == session.incarnation => sessions::DRAINED,
            _ => continue,
        };
        let open = session.open_incarnation.is_some() || session.closed;
        if open || session.native_id.is_empty() {
            continue;
        }
        // `session stop` (owner 2026-11-20): a run asked to stop was meant to
        // end; losing its host after the request does not bring it back.
        let stopped = scene
            .board
            .run(id, session.incarnation)
            .is_some_and(|run| asks_to_end(&run.state));
        if stopped {
            continue;
        }
        let at = RunAt {
            session: id.to_string(),
            incarnation: session.incarnation + 1,
        };
        steps.push(Step::Rehost {
            key: format!("rehost:{id}:{}", at.incarnation),
            at,
            harp: session.harp.clone(),
            owner,
            cause: cause.to_string(),
        });
    }
}

/// The steps on the children's runs: start, clear, end and stop; and, for a
/// child no runner hosts, feed and deliver.
fn runs(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (id, session) in scene.sessions() {
        if session.owner.is_none() {
            continue;
        }
        let Some(incarnation) = session.open_incarnation else {
            continue;
        };
        let at = RunAt {
            session: id.to_string(),
            incarnation,
        };
        let run = scene.board.run(id, incarnation);
        let hosted = scene.hosted.contains(&at.run());
        if !hosted {
            let startable = run.is_none() && !session.closed;
            if startable {
                steps.push(Step::Start {
                    key: format!("start:{}", at.run()),
                    at: at.clone(),
                    harp: session.harp.clone(),
                    engine: session.engine.clone(),
                    project_dir: session.project_dir.clone(),
                    // Its own conversation, from its second incarnation on.
                    resume: (incarnation > 1 && !session.native_id.is_empty())
                        .then(|| session.native_id.clone()),
                });
            }
            continue;
        }
        let Some(run) = run.filter(|run| run.live()) else {
            continue;
        };
        if session.closed {
            steps.push(Step::End {
                key: format!("end:{}", at.run()),
                at,
                closed_by: session.closed_by.clone(),
            });
            continue;
        }
        // Its run asked to stop (S19): stopped, the child left open.
        if asks_to_end(&run.state) {
            steps.push(Step::Stop {
                key: format!("stop:{}", at.run()),
                at,
            });
            continue;
        }
        // A runner-hosted child reads its turns, and its clears, from the run
        // feed (a clear is an item of it, queued by a policy): there is nothing
        // to clear, feed or deliver from here.
        if sessions::runner_hosts(&session.engine) {
            continue;
        }
        // A clear is handed to the child before anything delivered or fed
        // in this plan: the engine holds its one queue in the order it is
        // given, so a task sent after a clear (`child_repurpose`) is in the
        // new conversation, never swallowed by the cleared one.
        for clear in scene.board.clears(id) {
            steps.push(Step::Clear {
                key: format!("clear-child:{id}:{clear}"),
                at: at.clone(),
                clear_id: clear.clone(),
            });
        }
        let gate = RunGate {
            session: here(scene.project_id, id),
            incarnation,
            live: true,
            in_flight: !run.state.turns.is_empty(),
        };
        // A restart owed waits for the turn in flight, and a delivery that
        // would start a turn waits for the resumed session (a steer still
        // reaches the turn in flight, step 10e Stage 2a).
        let parked = session.restart_owed.is_some() && !gate.in_flight;
        let owed = crate::unheld(
            scene.board,
            id,
            scene.pending.get(id).map_or(&[][..], Vec::as_slice),
            scene.told,
        );
        // What the run recorded and no fed record has dropped goes first, in
        // the order recorded, then the turn this plan records: the child's one
        // queue holds them in the order they happened. An entry fed in this
        // process (its record not folded yet) is left out.
        let run_key = at.run();
        let unfed: Vec<Unfed> = scene
            .unfed
            .get(&run_key)
            .into_iter()
            .flatten()
            .filter(|entry| !scene.done.contains(&fed_key(&at, entry)))
            .cloned()
            .collect();
        if let Some(first) = unfed.first() {
            steps.push(Step::Feed {
                key: fed_key(&at, first),
                at: at.clone(),
                entries: unfed,
            });
        }
        if let Some(keyed) = deliver(&gate, &owed).filter(|_| !parked) {
            let messages = keyed
                .command
                .message_ids
                .iter()
                .filter_map(|id| owed.iter().find(|m| &m.message_id == id).cloned())
                .collect();
            steps.push(Step::Deliver {
                // The daemon notes a taken step by this key for its whole
                // process: a run's own, or a message given back by it would
                // be filtered from every later run's plan. The command's
                // key stays the policy's, so a resend is a DUPLICATE.
                key: format!("{run_key}/{}", keyed.key),
                at: at.clone(),
                queue: keyed.into(),
                messages,
            });
        }
    }
}

/// The key of the fed record of `entry`, an entry of `at`'s run: the step's
/// key and what the daemon marks done once it recorded it
/// (`runs::turn_fed_key`).
pub fn fed_key(at: &RunAt, entry: &Unfed) -> String {
    let ids: Vec<String> = entry
        .messages
        .iter()
        .map(|m| m.message_id.clone())
        .collect();
    runs::turn_fed_key(&at.run(), entry.turn, &ids)
}

#[cfg(test)]
#[path = "plan.test.rs"]
mod tests;
