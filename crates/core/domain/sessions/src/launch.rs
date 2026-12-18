//! The launch of a session as one record: the child's own `AgentLaunched`,
//! which its mint records from the sealed launch the admission carried.

use crate::{Grant, NativeTool};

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
