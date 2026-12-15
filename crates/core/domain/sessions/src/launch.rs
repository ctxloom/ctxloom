//! The launch of a session as one record: the child's own `AgentLaunched`.

use crate::{AgentLaunch, Grant, NativeTool};

/// How many open children a session may hold when nothing says (the
/// delegation limit's default; no config key yet).
pub const DEFAULT_DELEGATION_LIMIT: u32 = 16;

/// What a child an owner launched is granted by default: the default
/// delegation limit, and its engine's own subagents, messaging and questions
/// to the human denied (a child delegates through ctxloom, which records it,
/// and asks by sending its question to its owner). A primary the human drives
/// has no such grant.
pub fn owned_child_grant() -> Grant {
    Grant {
        delegation_limit: DEFAULT_DELEGATION_LIMIT,
        native_denied: vec![
            NativeTool::NativeMessaging,
            NativeTool::Subagents,
            NativeTool::AskUser,
        ],
    }
}

/// The key of the fact recording `session`'s launch: once per session.
pub fn agent_launched_key(session: &str) -> String {
    format!("agent-launched:{session}")
}

/// The fact recording `launch` on `session`'s own stream (its stable id's
/// text), keyed [`agent_launched_key`]: a resend answers DUPLICATE.
pub fn agent_launch_book(
    session: &str,
    launch: AgentLaunch,
) -> Result<angzarr_embedded::v1::ReferenceBook, crate::IdInvalid> {
    let cover = crate::session_cover(session)?;
    let fact = crate::RecordAgentLaunch {
        launch: Some(launch),
    };
    Ok(crate::fact_book(cover, &fact, &agent_launched_key(session)))
}
