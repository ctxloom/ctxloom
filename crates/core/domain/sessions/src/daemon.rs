//! The daemon's model on the session (owner D28, the corrected CQRS/ES model):
//! the terminal close (K1), the one message type with its delivery (D12), the
//! clear (M1) and the owner link (K2, D26).
//!
//! "Only its own children" is a domain rule (S-f): the listener stamps the
//! requester from the credential into the command, and the rules here judge
//! it. A requester that names no session is the user (ruling 37), who may do
//! what a session may.

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{command_page, Command, CommandBook, CommandPage, Cover, Uuid};
use isolation_axes::{no_less_contained, Runtime, Workspace};

use crate::wake::wakeable;
use crate::{
    live, takes, AdmitInternalChild, AgentLaunch, Child, ChildAdmissionRecorded, ChildAdmitted,
    ChildEnded, ChildForgotten, ChildLaunchFailed, ClearChild, ClearRequested, CloseSession,
    Delivery, EndChild, Face, ForgetChild, IncarnationOwed, LaunchChild, MessageSent, MintSession,
    Origin, RecordChildLaunchFailed, SendMessage, SessionClosed, SessionEvent, SessionRef,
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
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&command.to_wire()).expect("a command encodes"),
                ),
                handling: None,
            })),
            command_id: Some(command_id(key)),
            ..CommandPage::default()
        }),
    }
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

/// What a close records: refused from a session that is not the owner;
/// nothing on a session already closed.
pub(crate) fn closed(
    held: &SessionState,
    close: &CloseSession,
) -> Result<Option<SessionClosed>, SessionRejection> {
    let held = live(held)?;
    owner_may(held, close.requester.as_ref())?;
    Ok((!held.closed).then(|| SessionClosed {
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
    }))
}

/// What a message records: nothing for a message id the session already
/// recorded (an idempotent receiver: the repeat is one message, however it
/// was addressed); otherwise refused on a closed session, a steer from
/// a steer, urgent or interrupt from a session that is not the owner, to a
/// primary nobody watches, and with a delivery the session's engine cannot
/// honour (S-c); any delivery to a session
/// with no incarnation open also owes the next (M2), because each starts a
/// turn when the session is idle.
pub(crate) fn message_sent(
    held: &SessionState,
    send: &SendMessage,
) -> Result<Option<(MessageSent, Option<IncarnationOwed>)>, SessionRejection> {
    let held = live(held)?;
    if held.sent_messages.contains(&send.message_id) {
        return Ok(None);
    }
    let held = open(held)?;
    // A wake reaches any session from any session; a steer, urgent or
    // interrupt acts on its target's running turn, so it stays the owner's.
    if send.delivery != Delivery::Wake {
        owner_may(held, send.requester.as_ref())?;
    }
    // A primary that is not wakeable (no watch of it open, its engine none a
    // runner hosts): nothing starts a turn on it, so no delivery reaches it. A daemon's notice is recorded all the same, as
    // pending with no wake and no run owed: the primary's prompt hook
    // delivers it at its next turn.
    let unwatched_primary = held.owner.is_none() && !wakeable(held);
    if unwatched_primary && send.record_unwakeable && send.delivery == Delivery::Wake {
        return Ok(Some((sent(held, send), None)));
    }
    if unwatched_primary {
        return Err(SessionRejection::NotWakeable {
            harp: held.harp.clone(),
        });
    }
    let takes = takes(held);
    if !takes.contains(&send.delivery) {
        return Err(SessionRejection::DeliveryUnsupported {
            delivery: delivery_word(send.delivery).to_string(),
            engine: held.engine.clone(),
            takes: takes
                .iter()
                .map(|delivery| delivery_word(*delivery))
                .collect::<Vec<_>>()
                .join(", "),
        });
    }
    let owed =
        (held.open_incarnation.is_none() && held.removal.is_none()).then(|| IncarnationOwed {
            incarnation: held.incarnation + 1,
            reason: "wake".to_string(),
            runtime: held.runtime.clone(),
        });
    Ok(Some((sent(held, send), owed)))
}

/// The message `send` records, addressed with what its policy cannot read
/// from the session: the incarnation open when it was decided (0: none, the
/// message owes the next), how the session is faced and its engine.
fn sent(held: &SessionState, send: &SendMessage) -> MessageSent {
    MessageSent {
        message_id: send.message_id.clone(),
        delivery: send.delivery,
        text: send.text.clone(),
        sender: send.requester.clone(),
        in_reply_to: send.in_reply_to.clone(),
        // None while a restart is owed, or a runner-hosted engine's clear: the
        // message waits for the run the restart brings, or for the clear
        // (which its run feed orders ahead of it), and is handed then.
        run: if held.restart_owed.is_some()
            || (!held.clears_owed.is_empty() && crate::runner_hosts(&held.engine))
        {
            0
        } else {
            held.open_incarnation.unwrap_or(0)
        },
        face: if held.owner.is_some() {
            Face::Driven
        } else {
            Face::Terminal
        },
        engine: held.engine.clone(),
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
    let open = held.children.iter().filter(|c| !c.internal).count() as u64;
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
    evidence_current(
        "output_sources",
        launch.output_sources.as_ref(),
        launch.output_recorded.as_ref(),
    )?;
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
        internal: false,
    })
}

/// Whether the evidence `supplied` (named `field`) is current against the ids
/// the library stream `recorded` for the same files: refused
/// `EvidenceMissing` when the sender evidences nothing (an absent message,
/// where an empty one evidences no files), and `EvidenceStale` for the first
/// file whose supplied id is not the recorded one. A file the stream holds no
/// id for, whether its tree was never observed or the file is not in it, is
/// stale with nothing recorded.
pub(crate) fn evidence_current(
    field: &str,
    supplied: Option<&crate::SourceIds>,
    recorded: Option<&crate::SourceIds>,
) -> Result<(), SessionRejection> {
    let Some(supplied) = supplied else {
        return Err(SessionRejection::EvidenceMissing {
            field: field.to_string(),
        });
    };
    let held = |file: &crate::LoadedFile| {
        recorded
            .into_iter()
            .flat_map(|ids| &ids.files)
            .find(|held| held.tree == file.tree && held.path == file.path)
            .map(|held| held.content_id.as_str())
            .unwrap_or_default()
    };
    match supplied
        .files
        .iter()
        .find(|file| held(file) != file.content_id)
    {
        None => Ok(()),
        Some(file) => Err(SessionRejection::EvidenceStale {
            tree: file.tree.clone(),
            path: file.path.clone(),
            supplied: file.content_id.clone(),
            recorded: held(file).to_string(),
        }),
    }
}

/// What an owner `held`, whose own stream root is `me`, admits of an
/// INTERNAL child (a titler, a distiller): refused from any session but the
/// owner itself, on a closed owner, and for a target left empty. It asks no
/// open run and counts toward no limit, and takes no project-wide name.
pub(crate) fn internal_admitted(
    held: &SessionState,
    me: &str,
    admit: &AdmitInternalChild,
) -> Result<ChildAdmitted, SessionRejection> {
    let held = live(held)?;
    if let Some(requester) = &admit.requester {
        if requester.session != me || requester.project_id != held.project_id {
            return Err(SessionRejection::NotOwner {
                requester: requester.session.clone(),
            });
        }
    }
    for (field, value) in [
        ("child_project_id", &admit.child_project_id),
        ("child_root", &admit.child_root),
        ("child_session", &admit.child_session),
        ("harp", &admit.harp),
    ] {
        if value.is_empty() {
            return Err(SessionRejection::ChildTargetMissing {
                field: field.to_string(),
            });
        }
    }
    if held.closed {
        return Err(SessionRejection::OwnerClosed {
            harp: held.harp.clone(),
        });
    }
    Ok(ChildAdmitted {
        child: Some(SessionRef {
            project_id: admit.child_project_id.clone(),
            session: admit.child_session.clone(),
        }),
        child_root: admit.child_root.clone(),
        depth: held.depth + 1,
        harp: admit.harp.clone(),
        output_dir: admit.output_dir.clone(),
        owner: Some(SessionRef {
            project_id: held.project_id.clone(),
            session: me.to_string(),
        }),
        internal: true,
    })
}

/// The mint of the child whose stream `held` is: made from the launch the
/// stream recorded before it (`AgentLaunched`) and the owner's admission
/// recorded beside it (`ChildAdmissionRecorded`). None while the stream holds
/// either: a name's claim answered by a stream that is no child's (a
/// primary's own mint follows its claim) mints nothing, and neither does one
/// of an engine no runner hosts: the daemon loop mints it.
pub(crate) fn child_minted(held: &SessionState) -> Option<MintSession> {
    let (launch, admission) = held.launch.as_ref().zip(held.admission.as_ref())?;
    crate::runner_hosts(&launch.engine).then(|| mint_of(launch, admission))
}

/// The mint of the child `launch` describes, at the place and depth
/// `admission` records.
pub(crate) fn mint_of(launch: &AgentLaunch, admission: &ChildAdmissionRecorded) -> MintSession {
    MintSession {
        harp: launch.harp.clone(),
        project_id: admission.project_id.clone(),
        project_dir: admission.project_dir.clone(),
        output_dir: admission.output_dir.clone(),
        engine: launch.engine.clone(),
        origin: Origin::Agent,
        started_at: None,
        depth: admission.depth,
        owner: launch.owner.clone(),
        workspace: launch.workspace.clone(),
        title: launch.title.clone(),
        runtime: launch.runtime.clone(),
    }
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
) -> Result<Option<ChildEnded>, SessionRejection> {
    let held = live(held)?;
    Ok(holds(held, end.child.as_ref()).then(|| ChildEnded {
        child: end.child.clone(),
        cause: end.cause.clone(),
    }))
}

/// What an owner records of forgetting its child (before the child's purge,
/// M3): nothing for a child it does not hold.
pub(crate) fn child_forgotten(
    held: &SessionState,
    forget: &ForgetChild,
) -> Result<Option<ChildForgotten>, SessionRejection> {
    let held = live(held)?;
    Ok(holds(held, forget.child.as_ref()).then(|| ChildForgotten {
        child: forget.child.clone(),
    }))
}

/// What the launch's compensation records: nothing on a stream holding no
/// session, or for a child the owner does not hold.
pub(crate) fn launch_failed(
    held: &SessionState,
    failed: &RecordChildLaunchFailed,
) -> Option<ChildLaunchFailed> {
    (live(held).is_ok() && holds(held, failed.child.as_ref())).then(|| ChildLaunchFailed {
        child: failed.child.clone(),
        reason: failed.reason.clone(),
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
        // An explicit resume reopened it (owner 2026-11-15): it takes work
        // again, and its close's cause is cleared.
        SessionEvent::SessionReopened(_) => {
            state.closed = false;
            state.closed_cause.clear();
            state.closed_by = None;
        }
        // The owner's admission, and the legacy record of a launch that
        // carried every input (still folded: it holds the child as well).
        SessionEvent::ChildAdmitted(ChildAdmitted {
            child,
            child_root,
            internal,
            ..
        }) => {
            if !holds(state, child.as_ref()) {
                state.children.push(Child {
                    session: child.clone(),
                    root: child_root.clone(),
                    internal: *internal,
                });
            }
        }
        SessionEvent::ChildEnded(ChildEnded { child, .. })
        | SessionEvent::ChildForgotten(ChildForgotten { child })
        | SessionEvent::ChildLaunchFailed(ChildLaunchFailed { child, .. }) => {
            state.children.retain(|c| c.session != *child);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "daemon.test.rs"]
mod tests;
