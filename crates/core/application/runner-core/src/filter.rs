//! The session's grant applied to what its agent reaches (design 5, note 31).

use crate::context::Grant;
use crate::error::RunnerError;

/// A grant, applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    grant: Grant,
}

/// The answer to a `PreToolUse` hook for one of the engine's own tools.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeTool {
    Allowed,
    Blocked { tool: String },
}

impl Filter {
    pub fn new(grant: Grant) -> Filter {
        Filter { grant }
    }

    /// The tools of `offered` the agent is shown, in their order.
    pub fn listed(&self, offered: &[&str]) -> Vec<String> {
        let _ = offered;
        Vec::new()
    }

    /// Whether the agent may call `tool`.
    pub fn call(&self, tool: &str) -> Result<(), RunnerError> {
        let _ = tool;
        Ok(())
    }

    /// The engine is about to use its own `tool`.
    pub fn pre_tool_use(&self, tool: &str) -> NativeTool {
        let _ = (tool, &self.grant);
        NativeTool::Allowed
    }
}
