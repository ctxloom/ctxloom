//! A project rejection as a typed refusal, and back: the `refuse!` macro
//! turns the one into the other for a handler, and
//! `TryFrom<&TypedRefusal>` turns it back for the application, keyed by the
//! refusal's TYPE and by nothing else.

use angzarr_embedded::markup::TypedRefusal;

use crate::{
    ProjectHarpInvalid, ProjectHarpMismatch, ProjectIdentityMismatch, ProjectNameTaken,
    ProjectRejection, UnnamedProject,
};

/// What a command handler fails with for `rejection`: the typed refusal
/// message of the variant, one of the command's `refuses(..)` choice
/// `$choice`, under the status the message declares. A rejection the command
/// lists no message for is a bug of the handler, not a refusal.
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

/// A typed refusal that is none of this domain's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotOurs;

/// The rejection a project command's typed refusal is, by its type.
impl TryFrom<&TypedRefusal> for ProjectRejection {
    type Error = NotOurs;

    fn try_from(refusal: &TypedRefusal) -> Result<Self, NotOurs> {
        if let Some(ProjectHarpInvalid { harp, reason }) = refusal.object() {
            return Ok(ProjectRejection::HarpInvalid { harp, reason });
        }
        if let Some(ProjectNameTaken { harp }) = refusal.object() {
            return Ok(ProjectRejection::NameTaken { harp });
        }
        if let Some(UnnamedProject { project_id }) = refusal.object() {
            return Ok(ProjectRejection::NotNamed { project_id });
        }
        if let Some(ProjectIdentityMismatch {
            project,
            root,
            registered_commit,
            found_commit,
        }) = refusal.object()
        {
            return Ok(ProjectRejection::IdentityChanged {
                project,
                root,
                registered_commit,
                found_commit,
            });
        }
        if let Some(ProjectHarpMismatch { project, expected }) = refusal.object() {
            return Ok(ProjectRejection::HarpMismatch { project, expected });
        }
        Err(NotOurs)
    }
}

#[cfg(test)]
#[path = "refusal.test.rs"]
mod tests;
