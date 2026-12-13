//! The daemon's process managers, as pure functions (D28): each takes the
//! event that triggers it and what it reads (its own stream's folded state,
//! or the pending messages, which are "owed" state, S-d) and answers the
//! commands to send, each KEYED by its cause, so a redelivery or a restart
//! that re-runs it from 0 sends the same command id and is DUPLICATE. Nothing
//! here runs anything: the daemon (a later part) sends what they answer.
//!
//! - delivery (S-a): pending messages and a run's gate give `QueueTurn`,
//!   `send:<message_id>`;
//! - cascade (D29): the owner's `SessionClosed` gives `CloseSession` to each
//!   child it holds, `cascade:<owner>:<child>`; a child's `SessionClosed`
//!   gives `EndChild` on its owner, `child-ended:<owner>:<child>`;
//! - notice: a child's `IncarnationEnded{notice_parent}` gives `SendMessage`
//!   to its owner, `notice:<child>:<incarnation>`;
//! - launch (K2): the owner's `ChildAdmitted` gives the child's name claim and
//!   `MintSession{owner}` in the target store, and a refusal of either gives
//!   the fact `RecordChildLaunchFailed` on the owner (the compensation);
//! - title: a live untitled session with a prompt is owed a generated title,
//!   and a titler run's answer is offered to it (`SuggestTitle`,
//!   `generated-title:<run>`; see `title`);
//! - destroy (rulings 94, 98; M3): before a purge, `CloseSession` to each
//!   child, `owner-destroyed:<owner>:<child>`, and `ForgetChild` on the
//!   owner, `destroy:<child>`.
//!
//! A policy acts with the user's authority (D-N9): its commands name no
//! session requester.

mod plan;
mod title;

pub use title::{
    launch_title, title_failed, title_prompt, title_run_key, title_written, TitleFailure,
};

pub use plan::{
    awaited_notices, fed_key, plan, RunAt, Scene, Sent, Step, CHILD_ENGINE, CHILD_ENGINES,
    ENDED_CLOSED, ENDED_DRAINED, ENDED_RESTARTED,
};

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid};
use angzarr_embedded::Any;
use daemon_board::Admission;
use pending_messages::PendingMessage;
use runs::{QueueTurn, Requester, TurnDelivery, RUN_DOMAIN};
use sessions::{
    AgentLaunch, Child, ClaimName, CloseSession, Delivery, EndChild, ForgetChild, IncarnationEnded,
    MintSession, Origin, RecordChildLaunchFailed, SendMessage, SessionClosed, SessionRef,
    NAMES_DOMAIN, SESSION_DOMAIN,
};

/// A command a policy sends: the project whose store holds its stream (owner
/// links cross stores, D19), the stream, its key (the command id is
/// `sessions::command_id(key)`), and the command.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyed<C> {
    pub project_id: String,
    pub cover: Cover,
    pub key: String,
    pub command: C,
}

impl<C: DomainMessage> Keyed<C> {
    /// The book that sends it, under its keyed command id.
    pub fn book(&self) -> CommandBook {
        sessions::keyed_book(self.cover.clone(), &self.command, &self.key)
    }

    /// Its command id.
    pub fn command_id(&self) -> Uuid {
        sessions::command_id(&self.key)
    }
}

/// A fact a policy records: keyed by its `external_id`, so a redelivery is
/// DUPLICATE.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyedFact<F> {
    pub project_id: String,
    pub cover: Cover,
    pub external_id: String,
    pub fact: F,
}

impl<F: DomainMessage> KeyedFact<F> {
    /// The book that records it.
    pub fn book(&self) -> CommandBook {
        CommandBook {
            cover: Some(self.cover.clone()),
            page: Some(CommandPage {
                body: Some(command_page::Body::Fact(Fact {
                    payload: Some(Any::from_msg(&self.fact.to_wire()).expect("a fact encodes")),
                    origin: Some(FactOrigin {
                        external_id: self.external_id.clone(),
                        description: String::new(),
                    }),
                })),
                ..CommandPage::default()
            }),
        }
    }
}

/// The stream of the session whose stable id is `session` (UUID text); a
/// session that is not UUID text has none.
pub fn session_cover(session: &str) -> Option<Cover> {
    let id = uuid::Uuid::parse_str(session).ok()?;
    Some(Cover {
        domain: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(*id.as_bytes())),
        edition: None,
    })
}

/// The stream of `session`'s run for `incarnation`.
pub fn run_cover(session: &str, incarnation: u32) -> Cover {
    Cover {
        domain: RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(session, incarnation)),
        edition: None,
    }
}

// --------------------------------------------------------------- delivery

/// Where a session's current run stands, as its own stream folds (never a
/// read model): which run, whether it is live (enqueued and not ended), and
/// whether a turn is in flight.
#[derive(Clone, Debug, PartialEq)]
pub struct RunGate {
    pub session: SessionRef,
    pub incarnation: u32,
    pub live: bool,
    pub in_flight: bool,
}

/// The turn delivery of a message's.
pub fn turn_delivery(delivery: Delivery) -> TurnDelivery {
    match delivery {
        Delivery::Wake => TurnDelivery::Wake,
        Delivery::Steer => TurnDelivery::Steer,
        Delivery::Urgent => TurnDelivery::Urgent,
        Delivery::Interrupt => TurnDelivery::Interrupt,
    }
}

/// A message's sender as the runs address them.
fn requester_of(sender: &Option<SessionRef>) -> Option<Requester> {
    sender.as_ref().map(|sender| Requester {
        project_id: sender.project_id.clone(),
        session: sender.session.clone(),
    })
}

/// The messages of `pending`, an owner's, in the order sent, that are not held
/// back. A child's wake to its owner is recorded at send but held while the
/// child's turn is in flight, and after the turn ends until the notice that
/// end owes the owner is recorded (`told`, of [`awaited_notices`]), so the
/// owner reads it in one bundle with the turn's outcome and is woken once,
/// never for the message and then again for the notice. Only a wake from a
/// child to its own owner is held: an urgent, a steer and an interrupt bypass
/// the hold; a message from the user, the daemon or any other session is
/// delivered at once; and a closed child, or one whose last turn owes no
/// notice or has had it recorded, holds nothing.
///
/// `told` is the keys of [`awaited_notices`] the owner's stream holds,
/// copied out of the pending messages (one projection's lock at a time).
/// Deterministic: it reads no clock.
pub fn unheld(
    board: &daemon_board::Board,
    owner: &str,
    pending: &[PendingMessage],
    told: &std::collections::BTreeSet<String>,
) -> Vec<PendingMessage> {
    let busy = |child: &str| {
        let Some(session) = board.session(child) else {
            return false;
        };
        let held_by_owner = session
            .owner
            .as_ref()
            .is_some_and(|its_owner| its_owner.session == owner);
        let in_flight = session
            .open_incarnation
            .and_then(|incarnation| board.run(child, incarnation))
            .is_some_and(|run| run.live() && !run.state.turns.is_empty());
        // A turn that sent the owner a message owes it no notice (the
        // owner's session records none), so the message waiting here is
        // what told it.
        let replied =
            plan::last_ended_turn(board, child, session).is_some_and(|(incarnation, ended)| {
                pending.iter().any(|message| {
                    message
                        .sender
                        .as_ref()
                        .is_some_and(|sender| sender.session == child)
                        && message.sender_turn.as_ref().is_some_and(|turn| {
                            turn.incarnation == incarnation && turn.turn == ended.turn
                        })
                })
            });
        let untold = !replied
            && plan::last_turn_notice(board, child, session)
                .is_some_and(|key| !told.contains(&key));
        held_by_owner && (in_flight || untold) && !session.closed
    };
    pending
        .iter()
        .filter(|message| {
            let held = message.delivery == Delivery::Wake
                && message
                    .sender
                    .as_ref()
                    .is_some_and(|sender| busy(&sender.session));
            !held
        })
        .cloned()
        .collect()
}

/// What a delivery's key starts with: `send:<message_id>`.
pub(crate) const DELIVERY_KEY: &str = "send:";

/// The delivery policy (S-a), run on a `MessageSent` and on a turn's end or
/// a run's start: what the next turn carries, if one is to start now.
///
/// - No live run: nothing (a message owed the incarnation; its run's start
///   runs this again).
/// - Idle: every pending message, in the order sent: each starts a turn when
///   the session is idle, so they ride one turn.
/// - A turn in flight: the first pending message that acts on it (a steer, an
///   urgent or an interrupt), alone, so the run's turn gate judges each by its
///   own mode (a steer joins, an urgent or an interrupt cuts); wakes wait for
///   the turn's end and are offered again then.
///
/// Keyed `send:<message_id>` of the message that starts the turn or acts on
/// the one in flight.
pub fn deliver(gate: &RunGate, pending: &[PendingMessage]) -> Option<Keyed<QueueTurn>> {
    if !gate.live {
        return None;
    }
    let (trigger, carried): (&PendingMessage, Vec<&PendingMessage>) = if gate.in_flight {
        let acting = pending
            .iter()
            .find(|message| message.delivery != Delivery::Wake)?;
        (acting, vec![acting])
    } else {
        (pending.first()?, pending.iter().collect())
    };
    Some(Keyed {
        project_id: gate.session.project_id.clone(),
        cover: run_cover(&gate.session.session, gate.incarnation),
        key: format!("{DELIVERY_KEY}{}", trigger.message_id),
        command: QueueTurn {
            session: String::new(),
            prompt_ref: String::new(),
            resume: true,
            message_ids: carried.iter().map(|m| m.message_id.clone()).collect(),
            delivery: turn_delivery(trigger.delivery),
            requester: requester_of(&trigger.sender),
        },
    })
}

// ---------------------------------------------------------------- cascade

/// The children `children` (an owner's own folded state) as sessions.
fn sessions_of(children: &[Child]) -> impl Iterator<Item = &SessionRef> {
    children.iter().filter_map(|child| child.session.as_ref())
}

/// `CloseSession` for `child` with `cause`, keyed `key`.
fn close(child: &SessionRef, cause: &str, key: String) -> Option<Keyed<CloseSession>> {
    Some(Keyed {
        project_id: child.project_id.clone(),
        cover: session_cover(&child.session)?,
        key,
        command: CloseSession {
            cause: cause.to_string(),
            requester: None,
        },
    })
}

/// The cascade (D29): the owner's `SessionClosed` closes every child it
/// still holds (its own stream's `children`, K2, never the cross-project
/// index). Keyed `cascade:<owner>:<child>`.
pub fn cascade(owner: &SessionRef, children: &[Child]) -> Vec<Keyed<CloseSession>> {
    sessions_of(children)
        .filter_map(|child| {
            close(
                child,
                "owner-closed",
                format!("cascade:{}:{}", owner.session, child.session),
            )
        })
        .collect()
}

/// A child's `SessionClosed` ends it on its owner, which stops holding it.
/// Keyed `child-ended:<owner>:<child>`.
pub fn child_ended(
    child: &SessionRef,
    owner: &SessionRef,
    closed: &SessionClosed,
) -> Option<Keyed<EndChild>> {
    Some(Keyed {
        project_id: owner.project_id.clone(),
        cover: session_cover(&owner.session)?,
        key: format!("child-ended:{}:{}", owner.session, child.session),
        command: EndChild {
            child: Some(child.clone()),
            cause: closed.cause.clone(),
        },
    })
}

// ----------------------------------------------------------------- notice

/// The start of the id of a notice the daemon sends (a child's turn or run
/// ended, a re-host's budget). DRAFT (2026-11-19).
pub const NOTICE_PREFIX: &str = "notice:";

/// The start of the id of the drain's guidance.
pub const DRAIN_PREFIX: &str = "drain:";

/// Whether the message `id` was minted by the daemon, not sent by the user.
/// Both carry no requester (the user's authority, ruling 37), so the id is
/// what tells them apart: what a model is told a message is from. A session
/// that is a requester is told by its name, never by an id.
pub fn is_daemon_message(id: &str) -> bool {
    id.starts_with(NOTICE_PREFIX) || id.starts_with(DRAIN_PREFIX)
}

/// The notice: a child's run ended with `notice_parent`, so its owner is
/// sent a wake saying so, none when the owner takes no wake. Its message id
/// is its key, `notice:<child>:<incarnation>`.
pub fn notice(
    child: &SessionRef,
    harp: &str,
    owner: &SessionRef,
    ended: &IncarnationEnded,
    supported: &[Delivery],
) -> Option<Keyed<SendMessage>> {
    if !ended.notice_parent || !supported.contains(&Delivery::Wake) {
        return None;
    }
    let key = format!("{NOTICE_PREFIX}{}:{}", child.session, ended.incarnation);
    Some(Keyed {
        project_id: owner.project_id.clone(),
        cover: session_cover(&owner.session)?,
        key: key.clone(),
        command: SendMessage {
            message_id: key,
            delivery: Delivery::Wake,
            text: format!(
                "child {harp} ended its run {}: {}",
                ended.incarnation, ended.cause
            ),
            requester: None,
            in_reply_to: None,
            record_unwakeable: true,
            sender_turn: None,
            notice_of: None,
        },
    })
}

// ------------------------------------------------------------ the drain

/// The guidance a draining daemon steers a busy child with (owner ruling
/// OD-54, the text approved): it joins the turn in flight, read at its next
/// tool boundary.
pub const DRAIN_GUIDANCE: &str = "ctxloom is being upgraded: finish the step you are on and end your turn; you will be resumed in this conversation.";

/// The drain's guidance to `child`'s run `incarnation` (OD-54): the
/// session's own message, a STEER, as `session send --session <child> steer` records
/// one, so it reaches the child by the one delivery path. Keyed
/// `drain:<child>:<incarnation>`, its message id the same; none when the
/// child's engine takes no steer (`supported`).
pub fn drain_guidance(
    child: &SessionRef,
    incarnation: u32,
    supported: &[Delivery],
) -> Option<Keyed<SendMessage>> {
    if !supported.contains(&Delivery::Steer) {
        return None;
    }
    let key = format!("{DRAIN_PREFIX}{}:{incarnation}", child.session);
    Some(Keyed {
        project_id: child.project_id.clone(),
        cover: session_cover(&child.session)?,
        key: key.clone(),
        command: SendMessage {
            message_id: key,
            delivery: Delivery::Steer,
            text: DRAIN_GUIDANCE.to_string(),
            requester: None,
            in_reply_to: None,
            record_unwakeable: false,
            sender_turn: None,
            notice_of: None,
        },
    })
}

// ----------------------------------------------------------------- launch

/// What the launch policy sends the target store for one admitted child:
/// the child's name claim, then its mint.
#[derive(Clone, Debug, PartialEq)]
pub struct Mint {
    pub claim: Keyed<ClaimName>,
    pub mint: Keyed<MintSession>,
}

/// The launch (K2): the owner's admission of a child mints it, for its
/// owner, from its own `AgentLaunched` (`launched`), in the target store, its
/// name claimed first (as every mint's is).
/// Its output folder is left empty: every child keeps its outputs in its
/// OWN folder, `<output.dir>/<its harp>` of the project it is minted in,
/// its owner's project or another (owner ruling 2026-11-16), which the
/// daemon reads from that project's config (step 8 U2b). Keyed
/// `claim:<owner>:<child>` and `mint:<owner>:<child>`.
pub fn launch(owner: &SessionRef, admitted: &Admission, launched: &AgentLaunch) -> Option<Mint> {
    let child = &admitted.child;
    let key = |what: &str| format!("{what}:{}:{}", owner.session, child.session);
    let session = session_cover(&child.session)?;
    Some(Mint {
        claim: Keyed {
            project_id: child.project_id.clone(),
            // The name's claim is rooted where its session is: the UUIDv5 of
            // the name (slice 2 B3/re-root).
            cover: Cover {
                domain: NAMES_DOMAIN.to_string(),
                ..session.clone()
            },
            key: key("claim"),
            command: ClaimName {
                project_id: child.project_id.clone(),
                harp: launched.harp.clone(),
                session: child.session.clone(),
            },
        },
        mint: Keyed {
            project_id: child.project_id.clone(),
            cover: session,
            key: key("mint"),
            command: MintSession {
                harp: launched.harp.clone(),
                project_id: child.project_id.clone(),
                project_dir: admitted.child_root.clone(),
                output_dir: String::new(),
                engine: launched.engine.clone(),
                origin: Origin::Agent,
                started_at: None,
                depth: admitted.depth,
                owner: Some(owner.clone()),
                // The axes its launch named, as given (empty: none named,
                // which the daemon settles for the workspace and reads as the
                // host for the runtime).
                workspace: launched.workspace.clone(),
                runtime: launched.runtime.clone(),
                title: launched.title.clone(),
            },
        },
    })
}

/// The launch's compensation: the claim or the mint was refused (`reason`,
/// its code), so the owner stops holding the child. Keyed
/// `launch-failed:<owner>:<child>`.
pub fn launch_failed(
    owner: &SessionRef,
    child: &SessionRef,
    reason: &str,
) -> Option<KeyedFact<RecordChildLaunchFailed>> {
    Some(KeyedFact {
        project_id: owner.project_id.clone(),
        cover: session_cover(&owner.session)?,
        external_id: format!("launch-failed:{}:{}", owner.session, child.session),
        fact: RecordChildLaunchFailed {
            child: Some(child.clone()),
            reason: reason.to_string(),
        },
    })
}

// ---------------------------------------------------------------- destroy

/// What a destroy sends before its purge (rulings 94, 98; M3).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Destroy {
    /// A close to each child the destroyed session holds.
    pub close: Vec<Keyed<CloseSession>>,
    /// Its owner's forgetting of it, if it has an owner.
    pub forget: Option<Keyed<ForgetChild>>,
}

/// The destroy of `target`: a purge emits no event (K3), so the children it
/// holds are closed first, `owner-destroyed:<target>:<child>`, and its owner
/// forgets it, `destroy:<target>`.
pub fn destroy(target: &SessionRef, owner: Option<&SessionRef>, children: &[Child]) -> Destroy {
    Destroy {
        close: sessions_of(children)
            .filter_map(|child| {
                close(
                    child,
                    "owner-destroyed",
                    format!("owner-destroyed:{}:{}", target.session, child.session),
                )
            })
            .collect(),
        forget: owner.and_then(|owner| {
            Some(Keyed {
                project_id: owner.project_id.clone(),
                cover: session_cover(&owner.session)?,
                key: format!("destroy:{}", target.session),
                command: ForgetChild {
                    child: Some(target.clone()),
                },
            })
        }),
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
