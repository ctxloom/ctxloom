//! The daemon's process managers, as pure functions (D28): each takes the
//! event that triggers it and what it reads (its own stream's folded state,
//! or the pending messages, which are "owed" state, S-d) and answers the
//! commands to send, each KEYED by its cause, so a redelivery or a restart
//! that re-runs it from 0 sends the same command id and is DUPLICATE. Nothing
//! here runs anything: the daemon (a later part) sends what they answer.
//!
//! - cascade (D29): a child's `SessionClosed` gives `EndChild` on its owner,
//!   `child-ended:<owner>:<child>`;
//! - launch (K2): a refusal of a child's launch gives the fact
//!   `RecordChildLaunchFailed` on the owner (the compensation);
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
    awaited_notices, plan, RunAt, Scene, Sent, Step, CHILD_ENGINE, CHILD_ENGINES, ENDED_CLOSED,
    ENDED_DRAINED, ENDED_RESTARTED,
};

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid};
use angzarr_embedded::Any;
use pending_messages::PendingMessage;
use runs::RUN_DOMAIN;
use sessions::{
    Child, CloseSession, Delivery, EndChild, ForgetChild, RecordChildLaunchFailed, SendMessage,
    SessionClosed, SessionRef, SESSION_DOMAIN,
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
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(*id.as_bytes())),
        edition: None,
    })
}

/// The stream of `session`'s run for `incarnation`.
pub fn run_cover(session: &str, incarnation: u32) -> Cover {
    Cover {
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(session, incarnation)),
        edition: None,
    }
}

// --------------------------------------------------------------- delivery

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
