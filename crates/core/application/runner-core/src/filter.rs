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
        offered
            .iter()
            .filter(|tool| self.granted(tool))
            .map(|tool| tool.to_string())
            .collect()
    }

    /// Whether the agent may call `tool`.
    pub fn call(&self, tool: &str) -> Result<(), RunnerError> {
        if self.granted(tool) {
            Ok(())
        } else {
            Err(RunnerError::ToolNotGranted {
                tool: tool.to_string(),
            })
        }
    }

    /// The engine is about to use its own `tool`.
    pub fn pre_tool_use(&self, tool: &str) -> NativeTool {
        if self.grant.denied_native.contains(tool) {
            NativeTool::Blocked {
                tool: tool.to_string(),
            }
        } else {
            NativeTool::Allowed
        }
    }

    fn granted(&self, tool: &str) -> bool {
        self.grant
            .tools
            .as_ref()
            .is_none_or(|tools| tools.contains(tool))
    }
}
