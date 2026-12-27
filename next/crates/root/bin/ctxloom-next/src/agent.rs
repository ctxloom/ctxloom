//! What the agent runs: `mcp serve` and `hook claude-code execute <event>`, both over `agent-tools`. They find the runner's
//! door by the file the variable `CTXLOOM_DOOR` names; this program only gives them their words and their streams.

use std::io::{stderr, stdout, Cursor, Write};
use std::os::fd::AsRawFd;
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;

use crate::error::{boxed, Failure, NextError};
use crate::hook_input;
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
    // Read within a bound: an agent that leaves its pipe open must not hold itself up. What was read is passed on and the
    // cut is a warning on stderr, as every other thing that goes wrong in a hook.
    let input = hook_input::read(
        std::io::stdin().as_raw_fd(),
        hook_input::WITHIN,
        hook_input::MOST,
    );
    if let Some(cut) = &input.cut {
        let _ = writeln!(
            stderr().lock(),
            "{}",
            say(&NextError::HookInputCut { why: cut.why() })
        );
    }
    agent_tools::run_hook(
        env,
        fs,
        event,
        &|d: &dyn coded_diagnostic::Diagnostic| say(d),
        agent_tools::Streams {
            stdin: &mut Cursor::new(input.bytes),
            stdout: &mut stdout().lock(),
            stderr: &mut stderr().lock(),
        },
    )
}
