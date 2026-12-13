//! The requester stamping seam (D28 S-f): a command the owner rule guards
//! gets the requester an [`Identity`] names, a plain address, whatever the
//! payload said; the session aggregate judges it (a tree rule, not a
//! permission: one principal, the user, since slice 2). Where the daemon
//! takes the run and session it stamps from is the transport's (not yet
//! placed: the daemon's gate admits the user and stamps nothing).

use sessions::{
    ClearChild, CloseSession, LaunchChild, RequestRetitle, SendMessage, SessionCommand, SessionRef,
    SetSessionTitle,
};

use crate::identity::Identity;

impl Identity {
    /// The session this identity speaks for, as the owner rule names it: its
    /// project (the store the listener serves) and its session's stable id.
    pub fn requester(&self, project_id: &str) -> SessionRef {
        let session = uuid::Uuid::from_slice(&self.session.value)
            .map(|id| id.hyphenated().to_string())
            .unwrap_or_default();
        SessionRef {
            project_id: project_id.to_string(),
            session,
        }
    }
}

/// `command` with its `requester` replaced by `requester` when it is one the
/// owner rule guards (close, send, clear, launch, title, retitle); any other command as
/// it was.
pub fn stamped(command: SessionCommand, requester: &SessionRef) -> SessionCommand {
    let requester = Some(requester.clone());
    match command {
        SessionCommand::CloseSession(close) => CloseSession { requester, ..close }.into(),
        SessionCommand::SendMessage(send) => SendMessage { requester, ..send }.into(),
        SessionCommand::ClearChild(clear) => ClearChild { requester, ..clear }.into(),
        SessionCommand::LaunchChild(launch) => LaunchChild {
            requester,
            ..launch
        }
        .into(),
        SessionCommand::SetSessionTitle(title) => SetSessionTitle { requester, ..title }.into(),
        SessionCommand::RequestRetitle(retitle) => RequestRetitle {
            requester,
            ..retitle
        }
        .into(),
        other => other,
    }
}

/// `launch` with `output_recorded` replaced by the ids `recorded` holds for the
/// files `output_sources` names, whatever the client put there: a file the
/// stream holds no id for is left out, which the owner's decision reads as
/// stale. A launch that evidences nothing is left recording nothing.
pub(crate) fn recorded_ids(
    launch: LaunchChild,
    recorded: Option<&dyn crate::RecordedIds>,
) -> LaunchChild {
    let files = launch
        .output_sources
        .iter()
        .flat_map(|sources| &sources.files)
        .filter_map(|file| {
            let id = recorded?.id_of(&file.tree, &file.path)?;
            Some(sessions::LoadedFile {
                content_id: id,
                ..file.clone()
            })
        })
        .collect();
    LaunchChild {
        output_recorded: Some(sessions::SourceIds { files }),
        ..launch
    }
}

#[cfg(test)]
#[path = "stamp.test.rs"]
mod tests;
