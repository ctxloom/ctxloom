//! A rejection as a typed refusal, and back.
//!
//! The rules raise a [`SessionRejection`]: a stable code, args and English,
//! which the edge prints. On the wire a command refuses with a typed refusal
//! MESSAGE of the protos (`proto/ctxloom/sessions/v1`), one per rejection,
//! listed in the `refuses` of the commands that raise it. The `refuse!`
//! macro turns the one into the other for a handler, and
//! `TryFrom<&TypedRefusal>` turns it back for the application, keyed by the
//! refusal's TYPE and by nothing else: the business status a refusal travels
//! under is its message's `(refusal_status)` option, read here from the
//! generated constant, and never decides what a person is told.

use angzarr_embedded::markup::TypedRefusal;

use crate::{
    ChildTargetMissing, DelegationLimit, DeliveryUnsupported, EngineMismatch, HarpInvalid,
    IsolationAxisInvalid, LessContainedChild, NamesTaken, NoClaim, NoNativeSession,
    NoOpenIncarnation, NoRunToRestart, NoSession, NotHolder, NotOwner, OwnerIsClosed,
    RehostBudgetSpent, SessionExists, SessionIsClosed, SessionIsDestroyed, SessionNotWakeable,
    SessionRejection, SessionRunning, SessionUnknown, UntrustedTarget, WakeOutstanding,
    WorkspaceMismatch,
};

/// What a command handler fails with for `rejection`: the typed refusal
/// message of the variant, one of the command's `refuses(..)` choice
/// `$choice` (its `From` each listed message), under the status the message
/// declares. A rejection the command lists no message for is a bug of the
/// handler, not a refusal.
macro_rules! refuse {
    ($rejection:ident, $value:expr, $choice:ty, [$($variant:ident $({$($field:ident),*})? => $message:ident),* $(,)?]) => {
        match $value {
            $(
                $rejection::$variant $({$($field),*})? => ::angzarr_embedded::markup::Failed::Rejected {
                    rejection: <$choice>::from($crate::$message { $($($field),*)? }),
                    status: <$crate::$message as $crate::Refusal>::REFUSAL_STATUS,
                },
            )*
            #[allow(unreachable_patterns)]
            other => ::angzarr_embedded::markup::Failed::bug(&other),
        }
    };
}

pub(crate) use refuse;

/// A typed refusal that is none of this domain's (no message of the person
/// reaches: the caller reports the refusal as the runtime made it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotOurs;

/// The rejection a session or name-claim command's typed refusal is, by its type.
impl TryFrom<&TypedRefusal> for SessionRejection {
    type Error = NotOurs;

    fn try_from(refusal: &TypedRefusal) -> Result<Self, NotOurs> {
        if let Some(SessionExists { harp }) = refusal.object() {
            return Ok(SessionRejection::SessionExists { harp });
        }
        if refusal.object::<NoSession>().is_some() {
            return Ok(SessionRejection::NoSession);
        }
        if let Some(HarpInvalid { harp, reason }) = refusal.object() {
            return Ok(SessionRejection::HarpInvalid { harp, reason });
        }
        if let Some(NamesTaken { harp }) = refusal.object() {
            return Ok(SessionRejection::NamesTaken { harp });
        }
        if let Some(crate::ProjectNameTaken { harp }) = refusal.object() {
            return Ok(SessionRejection::ProjectNameTaken { harp });
        }
        if let Some(crate::UnnamedProject { project_id }) = refusal.object() {
            return Ok(SessionRejection::ProjectNotNamed { project_id });
        }
        if let Some(crate::ProjectIdentityMismatch {
            project,
            root,
            registered_commit,
            found_commit,
        }) = refusal.object()
        {
            return Ok(SessionRejection::ProjectIdentityChanged {
                project,
                root,
                registered_commit,
                found_commit,
            });
        }
        if let Some(crate::ProjectHarpMismatch { project, expected }) = refusal.object() {
            return Ok(SessionRejection::ProjectHarpMismatch { project, expected });
        }
        if refusal.object::<NoClaim>().is_some() {
            return Ok(SessionRejection::NoClaim);
        }
        if let Some(NotHolder { harp }) = refusal.object() {
            return Ok(SessionRejection::NotHolder { harp });
        }
        if let Some(removal) = removal_rejection(refusal) {
            return Ok(removal);
        }
        if let Some(SessionUnknown { harp }) = refusal.object() {
            return Ok(SessionRejection::SessionUnknown { harp });
        }
        if let Some(SessionIsDestroyed { harp }) = refusal.object() {
            return Ok(SessionRejection::SessionDestroyed { harp });
        }
        if let Some(SessionRunning { harp }) = refusal.object() {
            return Ok(SessionRejection::SessionRunning { harp });
        }
        if let Some(NoNativeSession { harp }) = refusal.object() {
            return Ok(SessionRejection::NoNativeSession { harp });
        }
        if let Some(EngineMismatch {
            harp,
            engine,
            asked,
        }) = refusal.object()
        {
            return Ok(SessionRejection::EngineMismatch {
                harp,
                engine,
                asked,
            });
        }
        if let Some(WorkspaceMismatch {
            harp,
            workspace,
            asked,
        }) = refusal.object()
        {
            return Ok(SessionRejection::WorkspaceMismatch {
                harp,
                workspace,
                asked,
            });
        }
        daemon_rejection(refusal).ok_or(NotOurs)
    }
}

/// The rejection a refusal of a session's removal (O2, D18) is, by its type.
fn removal_rejection(refusal: &TypedRefusal) -> Option<SessionRejection> {
    if let Some(crate::SessionLive { harp, reason }) = refusal.object() {
        return Some(SessionRejection::SessionLive { harp, reason });
    }
    if let Some(crate::SessionLockHeld { harp, lock }) = refusal.object() {
        return Some(SessionRejection::SessionLockHeld { harp, lock });
    }
    if let Some(crate::SessionKept { harp }) = refusal.object() {
        return Some(SessionRejection::SessionKept { harp });
    }
    if let Some(crate::WithinRetention { harp, detail }) = refusal.object() {
        return Some(SessionRejection::WithinRetention { harp, detail });
    }
    if let Some(crate::KeepsSession {
        harp,
        spared,
        skipped,
    }) = refusal.object()
    {
        return Some(SessionRejection::KeepsSession {
            harp,
            spared,
            skipped,
        });
    }
    None
}

/// The rejection a refusal of the daemon's commands (D28) is, by its type.
fn daemon_rejection(refusal: &TypedRefusal) -> Option<SessionRejection> {
    if let Some(NotOwner { requester }) = refusal.object() {
        return Some(SessionRejection::NotOwner { requester });
    }
    if let Some(SessionIsClosed { harp }) = refusal.object() {
        return Some(SessionRejection::SessionClosed { harp });
    }
    if let Some(OwnerIsClosed { harp }) = refusal.object() {
        return Some(SessionRejection::OwnerClosed { harp });
    }
    if let Some(NoRunToRestart { harp }) = refusal.object() {
        return Some(SessionRejection::NoRunToRestart { harp });
    }
    if let Some(NoOpenIncarnation { harp }) = refusal.object() {
        return Some(SessionRejection::NoOpenIncarnation { harp });
    }
    if let Some(DelegationLimit { limit, open }) = refusal.object() {
        return Some(SessionRejection::DelegationLimit { limit, open });
    }
    if let Some(UntrustedTarget { root }) = refusal.object() {
        return Some(SessionRejection::UntrustedTarget { root });
    }
    if let Some(ChildTargetMissing { field }) = refusal.object() {
        return Some(SessionRejection::ChildTargetMissing { field });
    }
    if let Some(IsolationAxisInvalid { axis, value }) = refusal.object() {
        return Some(SessionRejection::IsolationAxisInvalid { axis, value });
    }
    if let Some(LessContainedChild { owner, child }) = refusal.object() {
        return Some(SessionRejection::LessContainedChild { owner, child });
    }
    if let Some(DeliveryUnsupported {
        delivery,
        engine,
        takes,
    }) = refusal.object()
    {
        return Some(SessionRejection::DeliveryUnsupported {
            delivery,
            engine,
            takes,
        });
    }
    if let Some(SessionNotWakeable { harp }) = refusal.object() {
        return Some(SessionRejection::NotWakeable { harp });
    }
    if let Some(WakeOutstanding { nonce }) = refusal.object() {
        return Some(SessionRejection::WakeOutstanding { nonce });
    }
    if let Some(RehostBudgetSpent {
        harp,
        limit,
        recent,
    }) = refusal.object()
    {
        return Some(SessionRejection::RehostBudgetSpent {
            harp,
            limit,
            recent,
        });
    }
    None
}

#[cfg(test)]
#[path = "refusal.test.rs"]
mod tests;
