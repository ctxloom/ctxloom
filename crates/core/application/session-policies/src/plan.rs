//! The daemon's policy runner, planned (D28 S-d, S-e): what the holder of the
//! policy lock does next for one project, from the project's [`Board`]
//! (owed state, never an event's arrival) and what this daemon hosts now. Pure: the daemon sends what [`plan`] answers, and marks a
//! step's key done once it took effect, so a step is not tried again in this
//! process; a restart plans from 0, and the daemon drops from the plan each
//! message the store already holds ([`Sent::message`]), which would only be
//! answered DUPLICATE after loading its owner's stream.
//!
//! Children are claimed, minted, closed by cascade and told to their owner at
//! a run's end by the policies (`ctxloom-policies`), whatever their engine.
//! The plan starts their runs, and ends and stops them; their turns and their
//! clears are the run feed's (the runner reads them from it), so it plans no
//! clear, feed or delivery.
//!
//! The steps, in the order planned:
//!
//! - a launched child's first task is no step: it rides the child's launch
//!   record, which the session holds for its first run (`launch:<child>`);
//! - child ended: a closed child is ended on its owner;
//! - notice: a child's failed titler is told to its owner, once;
//! - re-host (T19, s4-Q9): a child whose last incarnation was lost (ended
//!   `orphaned`: its host, a killed daemon, was lost) is owed its next
//!   incarnation, `rehost:<child>:<n+1>`, the daemon counting its recent
//!   re-hosts as the evidence; one a draining daemon handed over (ended
//!   `drained`, s4-Q4) likewise, for the cause `drain`, never counted;
//! - start (D2): a child with an incarnation owed and no run enqueued for it
//!   is started, a long-lived child the daemon hosts, resuming its engine's
//!   own conversation from its second incarnation on;
//! - end (D13, D14): a hosted child whose session closed is ended;
//! - stop (S19, OD-57): a hosted child whose run was asked to stop has its
//!   run stopped, the child left open;
//! - title: a live untitled session with a prompt is owed a titler, hosted
//!   once, `title:<session>` (the `TitleAnswer` policy offers its answer).
//!
//! Only this project's sessions are planned, though one board holds every
//! project's (the one store, T14); a step on one of them reaches across to
//! another project where its owner or child is (step 8 U2b): an owner's
//! plan launches and closes its child there, a child's plan tells and ends
//! it on its owner there. Each step is planned by one project alone.

use std::collections::BTreeSet;

use angzarr_embedded::Timestamp;
use daemon_board::{run_text, Board, TitleOwed};
use runs::RUN_DOMAIN;
use sessions::{Delivery, SendMessage, SessionRef, SessionState, SESSION_DOMAIN};

use crate::{child_ended, session_cover, Keyed, KeyedFact};

/// The engines with a child adapter (OD-58): a child the daemon hosts on one
/// takes the deliveries its engine honours over its stream (D15). The composition
/// root's `hosted_engines` is held to this list by its test, so an engine
/// given a child adapter is granted here too.
pub const CHILD_ENGINES: &[&str] = &["claude-code", "opencode"];

/// The engine a child runs on when neither its launch nor its daemon names
/// one.
pub const CHILD_ENGINE: &str = "claude-code";

/// A command (or a fact) to send to `project_id`'s store, under `key`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub key: String,
    pub project_id: String,
    pub book: run_ports::Book,
}

impl Sent {
    /// The message this sends and the session (its id text) it is sent to,
    /// when it is a `SendMessage`: what the store holds once it is sent.
    pub fn message(&self) -> Option<(String, String)> {
        use angzarr_embedded::Payload as _;
        let run_ports::Book::Command(book) = &self.book else {
            return None;
        };
        let sessions::SessionCommand::SendMessage(send) =
            sessions::SessionCommand::from_any(book.page.as_ref()?.payload.as_ref()?).ok()?
        else {
            return None;
        };
        let root = book.cover.as_ref()?.root.as_ref()?;
        let session = uuid::Uuid::from_slice(&root.value).ok()?;
        Some((session.hyphenated().to_string(), send.message_id))
    }
}

impl<C: angzarr_embedded::markup::DomainMessage> From<Keyed<C>> for Sent {
    fn from(keyed: Keyed<C>) -> Sent {
        Sent {
            book: keyed.book().into(),
            key: keyed.key,
            project_id: keyed.project_id,
        }
    }
}

impl<F: angzarr_embedded::markup::DomainMessage> From<KeyedFact<F>> for Sent {
    fn from(keyed: KeyedFact<F>) -> Sent {
        Sent {
            book: keyed.book().into(),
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

/// The namespace the engine session ids of a session are derived under.
const ENGINE_SESSION_NAMESPACE: uuid::Uuid =
    uuid::Uuid::from_u128(0x6e37_2b0c_5d4a_4b1e_9c3f_7a18_d2e4_0f56);

/// The engine session id a context's first start SETS: a UUID (claude's
/// `--session-id` takes no other form) derived, never random, from the
/// ctxloom `session` and its context `epoch` (how many conversations it has
/// rotated through), so a start sent again sets the same id and another
/// epoch sets another.
pub fn engine_session_id(session: &str, epoch: u32) -> String {
    uuid::Uuid::new_v5(
        &ENGINE_SESSION_NAMESPACE,
        format!("{session}:{epoch}").as_bytes(),
    )
    .hyphenated()
    .to_string()
}

/// One step of the daemon's plan, each under its key.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Send a keyed command or fact.
    Send(Sent),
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
        /// The engine session id the start SETS (claude's `--session-id`),
        /// when it resumes none: derived from the session and its context
        /// epoch ([`engine_session_id`]), so a resend sets the same one. An
        /// engine that names its own sessions takes none.
        session_id: Option<String>,
    },
    /// Owe a lost child its next incarnation, `at` (T19): the daemon sends
    /// `RehostSession`; the session gives the child up for the budget on its
    /// own re-host history, and a policy tells its owner.
    Rehost {
        key: String,
        at: RunAt,
        harp: String,
        /// Why it is owed: `rehost` (its host was lost, counted against
        /// its budget) or `drain` (a draining daemon handed it over, s4-Q5,
        /// never counted).
        cause: String,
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
    /// End an incarnation whose run was stopped before it was enqueued (a person's
    /// stop in the gap between the incarnation owed and its run): it ends `stopped`, the
    /// child stays open, and the mail that waits stays waiting.
    Unstarted { key: String, at: RunAt },
    /// Host a titler for a session owed a generated title (`title:<session>`).
    Title { key: String, owed: TitleOwed },
}

impl Step {
    /// The step's key: what the daemon marks done.
    pub fn key(&self) -> &str {
        match self {
            Step::Send(sent) => &sent.key,
            Step::Start { key, .. }
            | Step::Rehost { key, .. }
            | Step::End { key, .. }
            | Step::Stop { key, .. }
            | Step::Unstarted { key, .. }
            | Step::Title { key, .. } => key,
        }
    }
}

/// What a plan is made from.
pub struct Scene<'a> {
    /// The project planned for: whose store `board` is of.
    pub project_id: &'a str,
    pub board: &'a Board,
    /// The runs (their roots' text) this daemon hosts now.
    pub hosted: &'a BTreeSet<String>,
    /// The keys of the steps already taken in this process.
    pub done: &'a BTreeSet<String>,
    /// The instant of the plan: what a titler's backoff is measured to.
    pub now: Timestamp,
    /// The dead letters the store keeps, as last surveyed.
    pub letters: &'a [StuckLetter],
}

/// A dead letter the kernel keeps, as the plan tells of it: the stream it is
/// about, where on it, the component that gave up and the reason. The key of
/// a notice of it is built from these alone, so it is the same each time the
/// letter is surveyed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StuckLetter {
    /// The aggregate of the stream the letter is about.
    pub aggregate: String,
    /// That stream's root, as UUID text.
    pub root: String,
    /// Where on the stream: `seq:<n>` or `command:<id>`.
    pub at: String,
    /// The component that could not take its input.
    pub component: String,
    /// The reason key (or refusal type) it was given up on.
    pub why: String,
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
    closes(scene, &mut steps);
    notices(scene, &mut steps);
    stuck_letters(scene, &mut steps);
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

/// Each dead letter about a child's stream (its session's, or a run of it),
/// told to the child's open owner, once, by a notice keyed to the letter
/// (rule 6: the owner's model is told once per letter, whatever restarts or
/// context clears follow). A session with no owner, a stream of another
/// aggregate and a stream the board does not hold have no one to tell:
/// doctor reports them.
fn stuck_letters(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for letter in scene.letters {
        let child = match letter.aggregate.as_str() {
            SESSION_DOMAIN => Some(letter.root.as_str()),
            RUN_DOMAIN => scene
                .board
                .run_of_root(&letter.root)
                .map(|run| run.state.session.as_str()),
            _ => None,
        };
        let Some(child) = child.and_then(|id| scene.board.session(id)) else {
            continue;
        };
        let Some(owner) = child.owner.as_ref() else {
            continue;
        };
        if child.project_id != scene.project_id
            || scene.board.session(&owner.session).is_none_or(|o| o.closed)
        {
            continue;
        }
        let Some(cover) = session_cover(&owner.session) else {
            continue;
        };
        let key = format!(
            "{}stuck:letter:{}/{}:{}:{}",
            crate::NOTICE_PREFIX,
            letter.aggregate,
            letter.root,
            letter.at,
            letter.component
        );
        steps.push(Step::Send(
            Keyed {
                project_id: owner.project_id.clone(),
                cover,
                key: key.clone(),
                command: SendMessage {
                    message_id: key,
                    delivery: Delivery::Wake,
                    text: format!(
                        "child {} has a dead letter: {} could not take an event ({}); \
                         see `ctxloom doctor`",
                        child.harp, letter.component, letter.why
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

/// The end of each closed child on its owner (the cascade of a closed owner
/// to its children is the policies').
fn closes(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (id, session) in scene.sessions().filter(|(_, s)| s.closed) {
        let me = here(scene.project_id, id);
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

/// A child's failed titler, told to its open owner, in this project or
/// another (step 8 U2b): the child's project's plan tells it.
fn notices(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (id, child) in scene.sessions() {
        let Some(owner_ref) = child.owner.as_ref() else {
            continue;
        };
        if scene
            .board
            .session(&owner_ref.session)
            .is_none_or(|o| o.closed)
        {
            continue;
        }
        let Some(cover) = session_cover(&owner_ref.session) else {
            continue;
        };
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

/// Why a run's incarnation ends when its owner (its host) was lost.
const ORPHANED: &str = "orphaned";

/// Why a hosted child's incarnation ends when a draining daemon ended it to
/// hand it over to the next daemon (OD-54).
pub const ENDED_DRAINED: &str = "drained";

/// Why a hosted child's incarnation ends when its session was closed and the
/// daemon ended its engine for it.
pub const ENDED_CLOSED: &str = "closed";

/// Why a hosted child's incarnation ends when the daemon ended its engine to
/// restart it with resume (step 10e Stage 2a): the session owes the next
/// incarnation, cause `restart`.
pub const ENDED_RESTARTED: &str = "restarted";

/// Whether the run was asked to end for good (`stopped`, `closed`): the daemon's own hand-over and
/// restart record a stop too, and those children are continued.
fn asks_to_end(run: &runs::RunState) -> bool {
    run.stop_requested && !runs::rehosts_after(&run.stop_cause)
}

/// Each child of this project whose last incarnation was lost (cause
/// `rehost`) or handed over by a draining daemon (cause `drain`, s4-Q5), and
/// is neither closed nor owed another: its re-host. A child with
/// no native session has no conversation to resume, and is left ended.
fn rehosts(scene: &Scene<'_>, steps: &mut Vec<Step>) {
    for (id, session) in scene.sessions() {
        if session.owner.is_none() {
            continue;
        }
        // A restart owed proceeds however the incarnation ended: the daemon
        // ended it for the restart, or the engine exited first (an engine
        // exit forces Idle, step 10e Stage 2a).
        let cause = match scene.board.last_end(id) {
            _ if session.restart_owed.is_some() => sessions::RESTARTED,
            Some((n, ORPHANED)) if n == session.incarnation => sessions::REHOSTED,
            Some((n, ENDED_DRAINED)) if n == session.incarnation => sessions::DRAINED,
            // Waiting mail owes a new run after every other end but a stop or a
            // close (R-mail-restart-launch-failed), paced (R-retry-backoff): the
            // retry is asked once its wait is over, 5 seconds after the first end of a
            // streak and doubling to 5 minutes. Counted against the re-host budget.
            Some((n, other))
                if n == session.incarnation
                    && !session.unhanded.is_empty()
                    && sessions::retried_end(other) =>
            {
                if scene.now.seconds < sessions::retry_due_at(session).seconds {
                    continue;
                }
                sessions::RETRIED
            }
            _ => continue,
        };
        let open = session.open_incarnation.is_some() || session.closed;
        // A child with no conversation is started fresh by its retry alone.
        if open || (session.native_id.is_empty() && cause != sessions::RETRIED) {
            continue;
        }
        // The session gave up this loss (its budget is spent): it stays ended.
        if session.rehost_given_up == session.incarnation {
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
            cause: cause.to_string(),
        });
    }
}

/// The steps on the children's runs: start, end and stop.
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
                // Its own conversation, from its second incarnation on.
                let resume = (incarnation > 1 && !session.native_id.is_empty())
                    .then(|| session.native_id.clone());
                steps.push(Step::Start {
                    key: format!("start:{}", at.run()),
                    at: at.clone(),
                    harp: session.harp.clone(),
                    engine: session.engine.clone(),
                    project_dir: session.project_dir.clone(),
                    // Its own conversation, from its second incarnation on.
                    resume: resume.clone(),
                    session_id: resume.is_none().then(|| {
                        engine_session_id(
                            id,
                            u32::try_from(session.rotations.len()).unwrap_or(u32::MAX),
                        )
                    }),
                });
            }
            // A stop recorded before its run was enqueued refuses the enqueue: the
            // incarnation can only end, stopped (R1).
            let stopped_unstarted = run.is_some_and(|run| {
                run.state.mode.is_none() && run.state.ended.is_none() && asks_to_end(&run.state)
            });
            if stopped_unstarted {
                steps.push(Step::Unstarted {
                    key: format!("unstarted:{}", at.run()),
                    at,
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
        }
    }
}

#[cfg(test)]
#[path = "plan.test.rs"]
mod tests;
