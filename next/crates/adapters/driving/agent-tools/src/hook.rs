//! `hook claude-code execute <event>`: Claude's own JSON goes to the runner as it came, and what
//! the runner answers is printed as it comes back. Nothing of either is read here.
//!
//! A hook must never block or break its agent (as today's hook, which holds to a bound, warns on
//! its warning channel and ends well): whatever goes wrong, stdout is empty, the warning is on stderr
//! and the exit is 0.

use std::io::{Read, Write};

use file_system::Fs;
use process_env::EnvSnapshot;

use crate::client::{DoorClient, Patience};
use crate::error::ToolsError;
use crate::link::Link;
use crate::Say;

/// The three streams of the process, handed in.
pub struct Streams<'a> {
    pub stdin: &'a mut dyn Read,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

/// What a hook comes to: what it prints, and what it warns of.
#[derive(Debug, PartialEq, Eq)]
pub struct HookOutcome {
    pub stdout: Vec<u8>,
    pub warning: Option<ToolsError>,
}

/// The hook of `event` with `input`, over `client`: the runner's answer, or nothing and a warning.
pub async fn hook(client: &DoorClient, event: &str, input: Vec<u8>) -> HookOutcome {
    match client.report(event, input).await {
        Ok(stdout) => HookOutcome {
            stdout,
            warning: None,
        },
        Err(warning) => HookOutcome {
            stdout: Vec::new(),
            warning: Some(warning),
        },
    }
}

/// The entry point `ctxloom-next` calls for `hook claude-code execute <event>`. Returns the exit
/// code, which is 0 always.
pub fn run_hook(
    env: &EnvSnapshot,
    fs: &dyn Fs,
    event: &str,
    say: &Say,
    streams: Streams<'_>,
) -> i32 {
    let Streams {
        stdin,
        stdout,
        stderr,
    } = streams;
    let mut input = Vec::new();
    // What cannot be read of stdin is a hook with nothing to report, not a failure.
    let _ = stdin.read_to_end(&mut input);
    let outcome = match Link::from_environment(env, fs) {
        Ok(link) => match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => {
                let client = DoorClient::new(link, Patience::hook());
                runtime.block_on(hook(&client, event, input))
            }
            Err(e) => HookOutcome {
                stdout: Vec::new(),
                warning: Some(ToolsError::McpFailed {
                    ext_err_txt: e.to_string(),
                }),
            },
        },
        Err(warning) => HookOutcome {
            stdout: Vec::new(),
            warning: Some(warning),
        },
    };
    if let Some(warning) = &outcome.warning {
        let _ = writeln!(stderr, "{}", say(warning));
    }
    let _ = stdout
        .write_all(&outcome.stdout)
        .and_then(|()| stdout.flush());
    0
}
