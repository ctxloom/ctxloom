use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// Why a call to the runner, or the tools that make it, did not go through.
///
/// No variant holds the key: what is said of a door is where it is and what the runner answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolsError {
    /// The variable that names the door's record is not set: this program was not started by a runner.
    NoDoor { variable: String },
    /// The record could not be read.
    DoorUnreadable { path: String, ext_err_txt: String },
    /// The file is not a record this program reads. Its content is not repeated: it holds the key.
    DoorMalformed { path: String },
    /// The runner could not be reached, or did not answer, within the tries given.
    RunnerGone { attempts: u32, ext_err_txt: String },
    /// The runner refused the key: the same answer to every key but the run's own.
    KeyRefused,
    /// The runner answered with a failure that repeating would not mend.
    CallFailed { status: String, ext_err_txt: String },
    /// The runner's answer held none of what it must hold.
    EmptyAnswer { call: String },
    /// No tool of that name is offered.
    UnknownTool { tool: String },
    /// A required argument is absent.
    ArgumentMissing { tool: String, argument: String },
    /// An argument the tool's schema does not declare.
    UnknownArgument { tool: String, argument: String },
    /// An argument not of the type the schema declares.
    ArgumentType {
        tool: String,
        argument: String,
        expected: String,
    },
    /// A way that is none of the four words.
    WayInvalid { given: String },
    /// The daemon refused the tool: what it said and what to do.
    Refused { why: String, what_to_do: String },
    /// The protocol could not be served (the runtime, the transport).
    McpFailed { ext_err_txt: String },
}

impl Diagnostic for ToolsError {
    fn code(&self) -> &str {
        match self {
            Self::NoDoor { .. } => code!("no-door"),
            Self::DoorUnreadable { .. } => code!("door-unreadable"),
            Self::DoorMalformed { .. } => code!("door-malformed"),
            Self::RunnerGone { .. } => code!("runner-gone"),
            Self::KeyRefused => code!("key-refused"),
            Self::CallFailed { .. } => code!("call-failed"),
            Self::EmptyAnswer { .. } => code!("empty-answer"),
            Self::UnknownTool { .. } => code!("unknown-tool"),
            Self::ArgumentMissing { .. } => code!("argument-missing"),
            Self::UnknownArgument { .. } => code!("unknown-argument"),
            Self::ArgumentType { .. } => code!("argument-type"),
            Self::WayInvalid { .. } => code!("way-invalid"),
            Self::Refused { .. } => code!("refused"),
            Self::McpFailed { .. } => code!("mcp-failed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::NoDoor { variable } => vec![("variable", variable.as_str().into())],
            Self::DoorUnreadable { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            Self::DoorMalformed { path } => vec![("path", path.as_str().into())],
            Self::RunnerGone {
                attempts,
                ext_err_txt,
            } => vec![
                ("attempts", Arg::Uint(u64::from(*attempts))),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            Self::KeyRefused => Vec::new(),
            Self::CallFailed {
                status,
                ext_err_txt,
            } => vec![
                ("status", status.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            Self::EmptyAnswer { call } => vec![("call", call.as_str().into())],
            Self::UnknownTool { tool } => vec![("tool", tool.as_str().into())],
            Self::ArgumentMissing { tool, argument } | Self::UnknownArgument { tool, argument } => {
                vec![
                    ("tool", tool.as_str().into()),
                    ("argument", argument.as_str().into()),
                ]
            }
            Self::ArgumentType {
                tool,
                argument,
                expected,
            } => vec![
                ("tool", tool.as_str().into()),
                ("argument", argument.as_str().into()),
                ("expected", expected.as_str().into()),
            ],
            Self::WayInvalid { given } => vec![("given", given.as_str().into())],
            Self::Refused { why, what_to_do } => vec![
                ("why", why.as_str().into()),
                ("what_to_do", what_to_do.as_str().into()),
            ],
            Self::McpFailed { ext_err_txt } => vec![("ext_err_txt", ext_err_txt.as_str().into())],
        }
    }
}

impl fmt::Display for ToolsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ToolsError {}
