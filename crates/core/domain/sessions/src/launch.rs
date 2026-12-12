//! The launch of a session as one record. A store recorded the old way holds
//! it on the owner's stream, in the legacy `ChildLaunched`; every reader sees
//! that record as the launch a child's own `AgentLaunched` records now.

use crate::{AgentLaunch, ChildLaunched, Grant, NativeTool, SessionRef};

impl AgentLaunch {
    /// The launch `legacy`, an owner's `ChildLaunched`, recorded for its
    /// child: the same inputs, launched by `owner`, with the grant an owned
    /// child has always been given (its engine's subagents and messaging
    /// denied).
    pub fn lift(legacy: &ChildLaunched, owner: SessionRef) -> AgentLaunch {
        AgentLaunch {
            owner: Some(owner),
            harp: legacy.harp.clone(),
            engine: legacy.engine.clone(),
            agent: legacy.agent.clone(),
            prompt: legacy.prompt.clone(),
            env: legacy.env.clone(),
            settings_places: legacy.settings_places.clone(),
            client_program: legacy.client_program.clone(),
            title: legacy.title.clone(),
            runtime: legacy.runtime.clone(),
            workspace: legacy.workspace.clone(),
            grant: Some(owned_child_grant()),
        }
    }
}

/// How many open children a session may hold when nothing says (the
/// delegation limit's default; no config key yet).
pub const DEFAULT_DELEGATION_LIMIT: u32 = 16;

/// What a child an owner launched is granted by default: the default
/// delegation limit, and its engine's own subagents and messaging denied (a
/// child delegates through ctxloom, which records it).
pub fn owned_child_grant() -> Grant {
    Grant {
        delegation_limit: DEFAULT_DELEGATION_LIMIT,
        native_denied: vec![NativeTool::NativeMessaging, NativeTool::Subagents],
    }
}

/// The engines whose DRIVEN children a runner process hosts, the daemon's
/// policies and launch effect acting for them; every other engine's children
/// stay on the daemon's own loop.
pub const RUNNER_HOSTED_ENGINES: &[&str] = &["claude-code"];

/// The engine a child runs on when its launch names none.
const DEFAULT_CHILD_ENGINE: &str = "claude-code";

/// Whether the children of `engine` (empty: the default engine) are hosted
/// by runner processes, minted and driven by the policies; those of any other
/// engine stay on the daemon loop.
pub fn runner_hosts(engine: &str) -> bool {
    let engine = if engine.is_empty() {
        DEFAULT_CHILD_ENGINE
    } else {
        engine
    };
    RUNNER_HOSTED_ENGINES.contains(&engine)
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
) -> Result<angzarr_embedded::v1::CommandBook, crate::IdInvalid> {
    let cover = crate::session_cover(session)?;
    let fact = crate::RecordAgentLaunch {
        launch: Some(launch),
    };
    Ok(crate::fact_book(cover, &fact, &agent_launched_key(session)))
}
