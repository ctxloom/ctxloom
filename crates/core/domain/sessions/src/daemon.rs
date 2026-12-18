//! The daemon's model on the session (owner D28, the corrected CQRS/ES model):
//! the terminal close (K1), the one message type with its delivery (D12), the
//! clear (M1) and the owner link (K2, D26).
//!
//! "Only its own children" is a domain rule (S-f): the listener stamps the
//! requester from the credential into the command, and the rules here judge
//! it. A requester that names no session is the user (ruling 37), who may do
//! what a session may.

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
use angzarr_embedded::CommandBookExt;
use isolation_axes::{no_less_contained, Runtime, Workspace};

use crate::wake::wakeable;
use crate::{
    degraded, live, takes, AgentLaunch, Child, ChildAdmitted, ChildReleased, ClearChild,
    ClearRequested, CloseIntended, CloseSession, Delivery, EndChild, Face, ForgetChild,
    IncarnationOwed, LaunchChild, MessageSent, MintChild, MintSession, Origin,
    RecordChildLaunchFailed, ReleaseCause, SendMessage, SessionClosed, SessionEvent, SessionRef,
    SessionRejection, SessionState,
};

/// The namespace every keyed command id is derived in:
/// UUIDv5(URL namespace, "ctxloom:command"). FIXED: the ids journaled on the
/// streams are derived from it.
fn namespace() -> uuid::Uuid {
    uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, b"ctxloom:command")
}

/// The command id of the command keyed `key` (D28: a message's id, or a
/// policy's `send:<message_id>`, `cascade:<owner>:<child>`, ...): a pure
/// function of the key, so a redelivery is DUPLICATE on its stream.
pub fn command_id(key: &str) -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::new_v5(&namespace(), key.as_bytes()).as_bytes())
}

/// The book that sends `command` to the stream `cover` names under the
/// command id keyed `key` ([`command_id`]): any domain's command, so the
/// policies key a run's command as they key a session's.
pub fn keyed_book<M: DomainMessage>(cover: Cover, command: &M, key: &str) -> CommandBook {
    CommandBook::command(
        cover,
        angzarr_embedded::Any::from_msg(&command.to_wire()).expect("a command encodes"),
    )
    .with_id(command_id(key))
}

/// A delivery's word, as a refusal and the surfaces name it.
pub fn delivery_word(delivery: Delivery) -> &'static str {
    match delivery {
        Delivery::Wake => "wake",
        Delivery::Steer => "steer",
        Delivery::Urgent => "urgent",
        Delivery::Interrupt => "interrupt",
    }
}

/// The cause the daemon closes a session with when it sat idle past its
/// period. It travels with `IdleEvidence`: the evidence, never this text,
/// decides the close.
pub const CAUSE_IDLE: &str = "idle";

/// `requester`'s authority over `held` (S-f): the user's (none named), or
/// the session that is `held`'s owner. Any other session is NotOwner.
pub(crate) fn owner_may(
    held: &SessionState,
    requester: Option<&SessionRef>,
) -> Result<(), SessionRejection> {
    match requester {
        None => Ok(()),
        Some(requester) if held.owner.as_ref() == Some(requester) => Ok(()),
        Some(requester) => Err(SessionRejection::NotOwner {
            requester: requester.session.clone(),
        }),
    }
}

/// `held`, unless it is closed.
fn open(held: &SessionState) -> Result<&SessionState, SessionRejection> {
    if held.closed {
        return Err(SessionRejection::SessionClosed {
            harp: held.harp.clone(),
        });
    }
    Ok(held)
}

/// What a close of a stream records: the close, or, on a stream holding no
/// session yet, the intent to close it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Closing {
    Closed(SessionClosed),
    Intended(CloseIntended),
}

/// What a close records: refused from a session that is not the owner;
/// nothing on a session already closed. On a stream holding no session, a
/// close a session (the owner's cascade) asked for is recorded as an INTENT
/// that the child's mint then records as its close; a close asked for by the
/// user of a session that is not there is still `NoSession`.
pub(crate) fn closed(
    held: &SessionState,
    close: &CloseSession,
) -> Result<Option<Closing>, SessionRejection> {
    if held.harp.is_empty() {
        let Some(requester) = &close.requester else {
            return Err(SessionRejection::NoSession);
        };
        return Ok(held.close_intended.is_none().then(|| {
            Closing::Intended(CloseIntended {
                cause: close.cause.clone(),
                requester: Some(requester.clone()),
            })
        }));
    }
    let held = live(held)?;
    owner_may(held, close.requester.as_ref())?;
    if let Some(idle) = &close.idle {
        if held.closed || idle.incarnation != held.incarnation {
            return Ok(None);
        }
        if held.kept {
            return Err(SessionRejection::SessionKept {
                harp: held.harp.clone(),
            });
        }
    }
    Ok((!held.closed).then(|| {
        Closing::Closed(SessionClosed {
            idle_since: close.idle.as_ref().map(|idle| idle.idle_since),
            idle_period_seconds: close.idle.as_ref().map(|idle| idle.period_seconds),
            cause: close.cause.clone(),
            requester: close.requester.clone(),
            children: held
                .children
                .iter()
                .filter_map(|child| child.session.clone())
                .collect(),
            open_incarnation: held.open_incarnation,
            harp: held.harp.clone(),
            owner: held.owner.clone(),
            project_id: held.project_id.clone(),
        })
    }))
}

/// What a message records: nothing for a message id the session already
/// recorded (an idempotent receiver: the repeat is one message, however it
/// was addressed), nor for a notice of a turn that already sent the session
/// a message; otherwise refused on a closed session, a steer from
/// a steer, urgent or interrupt from a session that is not the owner, to a
/// primary with no engine, and on an engine that takes no wake (S-c). A delivery
/// the engine cannot honour exactly is recorded as the nearest less urgent kind
/// it can ([`degraded`]), with the kind asked beside it; any delivery to a child
/// with no incarnation open also owes the next (M2), because each starts a
/// turn when the session is idle. A message is the run's own only once the
/// session has seen that run enqueued; before it, it waits unhanded and the
/// run's enqueue hands it. A primary owes nothing: no policy starts a run
/// for an owner-less session, so the message waits unhanded for the human's
/// next resume, whose run's enqueue hands it.
pub(crate) fn message_sent(
    held: &SessionState,
    send: &SendMessage,
) -> Result<Option<(MessageSent, Option<IncarnationOwed>)>, SessionRejection> {
    let held = live(held)?;
    if held.sent_messages.contains(&send.message_id) {
        return Ok(None);
    }
    // A notice of a turn that already sent this session a message tells it
    // nothing more: recorded as nothing.
    if send
        .notice_of
        .as_ref()
        .is_some_and(|turn| held.heard_in.contains(turn))
    {
        return Ok(None);
    }
    let held = open(held)?;
    // A wake reaches any session from any session; a steer, urgent or
    // interrupt acts on its target's running turn, so it stays the owner's.
    if send.delivery != Delivery::Wake {
        owner_may(held, send.requester.as_ref())?;
    }
    // A primary that is not wakeable (it names no engine): nothing starts a
    // turn on it, so no delivery reaches it. A daemon's notice is recorded all
    // the same, as pending with no run owed: the first run it is handed to
    // carries it.
    let unwakeable_primary = held.owner.is_none() && !wakeable(held);
    if unwakeable_primary && send.record_unwakeable && send.delivery == Delivery::Wake {
        return Ok(Some((sent(held, send, send.delivery), None)));
    }
    if unwakeable_primary {
        return Err(SessionRejection::NotWakeable {
            harp: held.harp.clone(),
        });
    }
    let takes = takes(held);
    let Some(delivered) = degraded(send.delivery, &takes) else {
        return Err(SessionRejection::DeliveryUnsupported {
            delivery: delivery_word(send.delivery).to_string(),
            engine: held.engine.clone(),
            takes: takes
                .iter()
                .map(|delivery| delivery_word(*delivery))
                .collect::<Vec<_>>()
                .join(", "),
        });
    };
    let owed = (held.owner.is_some() && held.open_incarnation.is_none() && held.removal.is_none())
        .then(|| IncarnationOwed {
            incarnation: held.incarnation + 1,
            reason: "wake".to_string(),
            runtime: held.runtime.clone(),
        });
    Ok(Some((sent(held, send, delivered), owed)))
}

/// The message `send` records, addressed with what its policy cannot read
/// from the session: the incarnation open when it was decided (0: none, the
/// message owes the next), how the session is faced and its engine.
fn sent(held: &SessionState, send: &SendMessage, delivered: Delivery) -> MessageSent {
    MessageSent {
        message_id: send.message_id.clone(),
        delivery: delivered,
        requested: (delivered != send.delivery).then_some(send.delivery),
        text: send.text.clone(),
        sender: send.requester.clone(),
        in_reply_to: send.in_reply_to.clone(),
        // None until the session has seen the open run enqueued (a run that
        // does not exist takes nothing: the enqueue hands the message), and
        // while a restart is owed, or a clear: the message waits for the run
        // the restart brings, or for the clear (which its run feed orders
        // ahead of it), and is handed then.
        run: match held.open_incarnation {
            Some(open)
                if crate::wake::enqueued(held, open)
                    && held.restart_owed.is_none()
                    && held.clears_owed.is_empty() =>
            {
                open
            }
            _ => 0,
        },
        face: if held.owner.is_some() {
            Face::Driven
        } else {
            Face::Terminal
        },
        engine: held.engine.clone(),
        sender_turn: send.sender_turn.clone(),
        settled: false,
    }
}

/// The external id of the fact that the clear `clear_id` was handed to
/// `session`'s engine: `clear-handed:<session>:<clear_id>`.
pub fn clear_handed_key(session: &str, clear_id: &str) -> String {
    format!("clear-handed:{session}:{clear_id}")
}

/// The external id of the fact that the titler one-shot of `session`'s
/// `attempt` for `retitle` was handed to the launcher:
/// `title-run:<session>:<retitle>:<attempt>`.
pub fn title_run_key(session: &str, retitle: &str, attempt: u32) -> String {
    format!("title-run:{session}:{retitle}:{attempt}")
}

/// What a clear records: refused on a closed session and from a session that
/// is not the owner.
pub(crate) fn clear_requested(
    held: &SessionState,
    clear: &ClearChild,
) -> Result<ClearRequested, SessionRejection> {
    let held = open(live(held)?)?;
    owner_may(held, clear.requester.as_ref())?;
    Ok(ClearRequested {
        clear_id: clear.clear_id.clone(),
    })
}

/// What an owner `held`, whose own stream root is `me` (its id text),
/// admits of a launch: refused from any session but the owner itself (D25),
/// on a closed owner, with no incarnation open, past the delegation limit
/// (fail closed), and into another repository that is not trusted (D26).
pub(crate) fn child_launched(
    held: &SessionState,
    me: &str,
    launch: &LaunchChild,
) -> Result<ChildAdmitted, SessionRejection> {
    let held = live(held)?;
    // The stream's root is the owner's identity: a command that reaches the
    // decision with none is refused, never admitted under an empty owner.
    if me.is_empty() {
        return Err(SessionRejection::ChildTargetMissing {
            field: "owner".to_string(),
        });
    }
    if let Some(requester) = &launch.requester {
        if requester.session != me || requester.project_id != held.project_id {
            return Err(SessionRejection::NotOwner {
                requester: requester.session.clone(),
            });
        }
    }
    for (field, value) in [
        ("child_project_id", &launch.child_project_id),
        ("child_root", &launch.child_root),
        ("child_session", &launch.child_session),
    ] {
        if value.is_empty() {
            return Err(SessionRejection::ChildTargetMissing {
                field: field.to_string(),
            });
        }
    }
    let child_runtime = axis(Runtime::of(&launch.runtime), "runtime", &launch.runtime)?;
    axis(
        Workspace::of(&launch.workspace),
        "workspace",
        &launch.workspace,
    )?;
    // The sealed launch is the admission's, carried to the mint: a launch
    // that names none is refused, never admitted to fail at its mint.
    let Some(launched) = launch.launch.clone() else {
        return Err(SessionRejection::ChildTargetMissing {
            field: "launch".to_string(),
        });
    };
    if held.closed {
        return Err(SessionRejection::OwnerClosed {
            harp: held.harp.clone(),
        });
    }
    if held.open_incarnation.is_none() {
        return Err(SessionRejection::NoOpenIncarnation {
            harp: held.harp.clone(),
        });
    }
    // An owner with no recorded runtime constrains no child: any child is as
    // contained as it.
    let owner_runtime = Runtime::of(&held.runtime).unwrap_or(child_runtime);
    if !no_less_contained(child_runtime, owner_runtime) {
        return Err(SessionRejection::LessContainedChild {
            owner: owner_runtime.word().to_string(),
            child: child_runtime.word().to_string(),
        });
    }
    let open = held.children.len() as u64;
    if open >= u64::from(launch.delegation_limit) {
        return Err(SessionRejection::DelegationLimit {
            limit: u64::from(launch.delegation_limit),
            open,
        });
    }
    if !launch.trust.same_project && !launch.trust.trusted {
        return Err(SessionRejection::UntrustedTarget {
            root: launch.child_root.clone(),
        });
    }
    // The gate states the child's outputs folder, or leaves it empty where it
    // could not place it: no owner folder, a harp that names no folder, a target
    // config that could not be read. A child is minted with a folder or not at all.
    if launch.output_dir.is_empty() {
        return Err(SessionRejection::ChildOutputUnplaced {
            harp: launch.harp.clone(),
        });
    }
    Ok(ChildAdmitted {
        child: Some(SessionRef {
            project_id: launch.child_project_id.clone(),
            session: launch.child_session.clone(),
        }),
        child_root: launch.child_root.clone(),
        depth: held.depth + 1,
        harp: launch.harp.clone(),
        output_dir: launch.output_dir.clone(),
        owner: Some(SessionRef {
            project_id: held.project_id.clone(),
            session: me.to_string(),
        }),
        runtime: launch.runtime.clone(),
        workspace: launch.workspace.clone(),
        launch: Some(launched),
    })
}

/// What a child's mint records.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Minted {
    /// The session is there already, minted for this owner under this name:
    /// the mint is its own resend, and records nothing.
    Again,
    /// The mint, and the close recorded before it if the owner closed the
    /// child unminted (`CloseIntended`).
    New {
        mint: Box<MintSession>,
        /// The launch the child's stream records with its mint.
        launch: Box<AgentLaunch>,
        /// The id its first task is fed under; empty: the launch has none.
        first_task: String,
        closed: Option<Box<SessionClosed>>,
    },
}

/// The mint `held` (the child's stream) and `cmd` (the owner's admission, in
/// full) decide. A resend finds the same session minted for the same owner
/// under the same name and records nothing, so it can never kill a child that
/// was minted; another session's stream there is `SessionExists`. The
/// launch's engine and title are the command's own sealed launch's: the
/// decision reads nothing another writer put on the stream, and a command
/// with none refuses, naming the field.
pub(crate) fn child_minted(
    held: &SessionState,
    cmd: &MintChild,
) -> Result<Minted, SessionRejection> {
    if !held.harp.is_empty() {
        return match held.harp == cmd.harp && held.owner == cmd.owner {
            true => Ok(Minted::Again),
            false => Err(SessionRejection::SessionExists {
                harp: held.harp.clone(),
            }),
        };
    }
    let Some(launch) = cmd.launch.as_ref() else {
        return Err(SessionRejection::ChildTargetMissing {
            field: "launch".to_string(),
        });
    };
    // The task is keyed by the child's own id: with none to key it by, it
    // would be dropped, so the mint is refused instead.
    let first_task = match (launch.prompt.trim().is_empty(), cmd.session.is_empty()) {
        (true, _) => String::new(),
        (false, true) => {
            return Err(SessionRejection::ChildTargetMissing {
                field: "session".to_string(),
            })
        }
        (false, false) => first_task_id(&cmd.session),
    };
    let mint = Box::new(MintSession {
        harp: cmd.harp.clone(),
        project_id: cmd.project_id.clone(),
        project_dir: cmd.project_dir.clone(),
        output_dir: cmd.output_dir.clone(),
        engine: launch.engine.clone(),
        origin: Origin::Agent,
        started_at: None,
        depth: cmd.depth,
        owner: cmd.owner.clone(),
        workspace: cmd.workspace.clone(),
        title: launch.title.clone(),
        runtime: cmd.runtime.clone(),
    });
    // Only the owner's own close of the unminted child counts.
    let closed = held
        .close_intended
        .as_ref()
        .filter(|intent| intent.requester == cmd.owner)
        .map(|intent| {
            Box::new(SessionClosed {
                idle_since: None,
                idle_period_seconds: None,
                cause: intent.cause.clone(),
                requester: intent.requester.clone(),
                children: Vec::new(),
                open_incarnation: None,
                harp: cmd.harp.clone(),
                owner: cmd.owner.clone(),
                project_id: cmd.project_id.clone(),
            })
        });
    Ok(Minted::New {
        mint,
        launch: Box::new(launch.clone()),
        first_task,
        closed,
    })
}

/// The id the first task of child `session` is fed under.
pub fn first_task_id(session: &str) -> String {
    format!("launch:{session}")
}

/// `parsed`, an axis word read, or the refusal naming the axis and the word.
fn axis<T>(
    parsed: Result<T, isolation_axes::Unknown>,
    axis: &str,
    value: &str,
) -> Result<T, SessionRejection> {
    parsed.map_err(|_| SessionRejection::IsolationAxisInvalid {
        axis: axis.to_string(),
        value: value.to_string(),
    })
}

/// Whether `held` holds `child` open.
fn holds(held: &SessionState, child: Option<&SessionRef>) -> bool {
    child.is_some_and(|child| {
        held.children
            .iter()
            .any(|c| c.session.as_ref() == Some(child))
    })
}

/// What an owner records of its child's end: nothing for a child it does not
/// hold.
pub(crate) fn child_ended(
    held: &SessionState,
    end: &EndChild,
) -> Result<Option<ChildReleased>, SessionRejection> {
    let held = live(held)?;
    Ok(holds(held, end.child.as_ref()).then(|| ChildReleased {
        child: end.child.clone(),
        cause: ReleaseCause::Ended,
        detail: end.cause.clone(),
        notice: None,
        child_harp: String::new(),
    }))
}

/// What an owner records of forgetting its child (before the child's purge,
/// M3): nothing for a child it does not hold.
pub(crate) fn child_forgotten(
    held: &SessionState,
    forget: &ForgetChild,
) -> Result<Option<ChildReleased>, SessionRejection> {
    let held = live(held)?;
    Ok(holds(held, forget.child.as_ref()).then(|| ChildReleased {
        child: forget.child.clone(),
        cause: ReleaseCause::Forgotten,
        detail: String::new(),
        notice: None,
        child_harp: String::new(),
    }))
}

/// What the launch's compensation records: nothing on a stream holding no
/// session, or for a child the owner does not hold.
pub(crate) fn launch_failed(
    held: &SessionState,
    failed: &RecordChildLaunchFailed,
) -> Option<ChildReleased> {
    (live(held).is_ok() && holds(held, failed.child.as_ref())).then(|| ChildReleased {
        child: failed.child.clone(),
        cause: ReleaseCause::LaunchFailed,
        detail: String::new(),
        notice: failed.notice.clone(),
        child_harp: failed.child_harp.clone(),
    })
}

/// Fold an event of the daemon's model.
pub(crate) fn apply(state: &mut SessionState, event: &SessionEvent) {
    match event {
        SessionEvent::SessionClosed(closed) => {
            state.closed = true;
            state.closed_cause = closed.cause.clone();
            state.closed_by = closed.requester.clone();
        }
        // The owner closed it before its mint: held until the mint records it.
        SessionEvent::CloseIntended(intended) => state.close_intended = Some(intended.clone()),
        // An explicit resume reopened it (owner 2026-11-15): it takes work
        // again, and its close's cause is cleared.
        SessionEvent::SessionReopened(_) => {
            state.closed = false;
            state.closed_cause.clear();
            state.closed_by = None;
        }
        // The owner's admission: it holds the child from here.
        SessionEvent::ChildAdmitted(ChildAdmitted {
            child, child_root, ..
        }) => {
            if !holds(state, child.as_ref()) {
                state.children.push(Child {
                    session: child.clone(),
                    root: child_root.clone(),
                });
            }
        }
        SessionEvent::ChildReleased(ChildReleased { child, .. }) => {
            state.children.retain(|c| c.session != *child);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "daemon.test.rs"]
mod tests;
