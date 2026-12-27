//! What the agent runs: `mcp serve` and `hook claude-code execute <event>`, both over `agent-tools`. They find the runner's
//! door by the file the variable `CTXLOOM_DOOR` names; this program only gives them their words and their streams.

use std::io::{stderr, stdin, stdout};
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;

use crate::error::{boxed, Failure};
use crate::messages::say;

/// `mcp serve`: ctxloom's tools over this process's standard input and output, until its input ends.
pub fn mcp_serve(env: &EnvSnapshot, fs: &dyn Fs) -> Result<(), Failure> {
    agent_tools::run_mcp(
        env,
        fs,
        env!("CARGO_PKG_VERSION"),
        Arc::new(|d: &dyn coded_diagnostic::Diagnostic| say(d)),
    )
    .map_err(boxed)
}

/// `hook claude-code execute <event>`: Claude's JSON to the runner, its answer back. The exit code is always 0: a hook never
/// breaks its agent.
pub fn hook(env: &EnvSnapshot, fs: &dyn Fs, event: &str) -> i32 {
    agent_tools::run_hook(
        env,
        fs,
        event,
        &|d: &dyn coded_diagnostic::Diagnostic| say(d),
        agent_tools::Streams {
            stdin: &mut stdin().lock(),
            stdout: &mut stdout().lock(),
            stderr: &mut stderr().lock(),
        },
    )
}
