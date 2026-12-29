//! `ctxloom-next project trust`: shows the person what the project of this folder would run, asks, and keeps the yes in
//! ctxloom-next's own settings with a digest of what was shown. The command is the person's own and needs no daemon.
//!
//! Never answered by an agent: it is refused without a terminal for both its input and its output, and in the environment of an agent
//! of ctxloom's, which is known by the variables the runners give their agents (`CTXLOOM_DOOR` of this program, `CTXLOOM_RUN` and
//! `CTXLOOM_SESSION` of today's). [inferred] That is a recognition by environment, and it is no wall: an agent that clears its
//! environment and gives itself a terminal, or one that writes the settings file itself, is not stopped by it.

use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;
use worker_cli::plain;
use worker_host::Places;

use crate::error::{boxed, Failure, NextError};
use crate::library::Libraries;
use crate::real::libraries_of;

/// What an agent of ctxloom's has in its environment and the person's terminal has not.
const AGENT_MARKERS: [&str; 3] = ["CTXLOOM_DOOR", "CTXLOOM_RUN", "CTXLOOM_SESSION"];

/// What the person is asked, and by what the answer is taken.
const QUESTION: &str = "Trust this project, as shown above? [y/N] ";

/// Where the command reads and writes: the person's terminal, or what a test puts there.
pub struct Io<'a> {
    pub terminal: bool,
    pub input: &'a mut dyn BufRead,
    pub output: &'a mut dyn Write,
}

/// Runs the command for the project of `folder`. A yes is kept in the settings of `places`; a no, or none, changes nothing.
pub fn trust(
    fs: &Arc<dyn Fs>,
    places: &Places,
    env: &EnvSnapshot,
    folder: &Path,
    io: &mut Io<'_>,
) -> Result<(), Failure> {
    if let Some(variable) = AGENT_MARKERS.iter().find(|v| env.non_empty(v).is_some()) {
        return Err(boxed(NextError::TrustByAgent {
            variable: (*variable).to_owned(),
        }));
    }
    if !io.terminal {
        return Err(boxed(NextError::TrustNeedsTerminal));
    }
    let settings = worker_config::read_settings(fs.as_ref(), places.root()).map_err(boxed)?;
    let libraries: Libraries = libraries_of(fs, env, "");
    let home = libraries.home_for(&settings.library_dir);
    let shown = libraries
        .shown(folder, &home)
        .map_err(|refusal| {
            boxed(NextError::ProjectUnreadable {
                why: plain::line(&match refusal {
                    worker_ports::Refusal::RoleInvalid {
                        file, key, problem, ..
                    } => format!("{file}: {key}: {problem}"),
                    other => format!("{other:?}"),
                }),
            })
        })?
        .ok_or_else(|| {
            boxed(NextError::NoProjectHere {
                folder: plain::line(&folder.display().to_string()),
            })
        })?;
    let said = |e: std::io::Error| {
        boxed(NextError::TrustTerminal {
            ext_err_txt: e.to_string(),
        })
    };
    // Everything below that comes from the project is text, and shown as text.
    writeln!(io.output, "This project would run, as you trust it:\n").map_err(said)?;
    for line in &shown.lines {
        writeln!(io.output, "{}", plain::line(line)).map_err(said)?;
    }
    writeln!(
        io.output,
        "\nThe yes is kept for this path alone, as the system resolves it: a link to this project is it, and a moved folder, a copy or another worktree of the same repository is not, and asks again. \
If anything shown above changes after your yes (a file, a key, a server, a hook, a command, or a skill with each file of it: a script that it runs is held by its hash), the project is not trusted for a start until you say yes again. What is not shown above, such as the text of a fragment, is not part of your yes, and a change in it does not ask you again."
    )
    .map_err(said)?;
    if shown.unread > 0 {
        return Err(boxed(NextError::TrustPartlyRead {
            project: plain::line(&shown.app),
            found: shown.found,
            folder: plain::line(&shown.busiest.0),
            held: shown.busiest.1,
        }));
    }
    write!(io.output, "{QUESTION}").map_err(said)?;
    io.output.flush().map_err(said)?;
    let mut answer = String::new();
    // Read within a bound: a terminal gives one line, and nothing longer than a few characters is a yes.
    let _ = std::io::Read::take(&mut *io.input, 64).read_line(&mut answer);
    let yes = matches!(answer.trim().to_lowercase().as_str(), "y" | "yes");
    if !yes {
        return Err(boxed(NextError::NotTrusted {
            project: plain::line(&shown.app),
        }));
    }
    worker_config::trust_project_in(
        fs.as_ref(),
        places.root(),
        &shown.app,
        &shown.folder,
        &shown.digest,
    )
    .map_err(boxed)?;
    writeln!(io.output, "Trusted: {}", plain::line(&shown.app)).map_err(said)?;
    Ok(())
}

#[cfg(test)]
#[path = "project.test.rs"]
mod tests;
