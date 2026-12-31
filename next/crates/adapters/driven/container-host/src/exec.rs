//! The one place of this crate that runs a runtime's program: the command line goes through here, bounded in time, with an
//! environment that is made here and holds nothing of the caller's but what a runtime needs to find itself. A login in the caller's
//! environment never reaches a runtime, and so never a box.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use container_ports::{Runtime, RuntimeError};
use process_env::EnvSnapshot;
use run_within::{run_within, Spec, Within};

/// The variables that a runtime's program is given, of the caller's: where to find programs, the user's home and runtime directory
/// (where a rootless runtime keeps its socket and its state), and the words that name which docker daemon to ask.
pub const KEPT: [&str; 9] = [
    "PATH",
    "HOME",
    "USER",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "CONTAINER_HOST",
];

/// What a runtime's program said and how it ended.
#[derive(Debug)]
pub struct Ran {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// More was said than a call keeps; the first part is here and the rest was cut.
    pub truncated: bool,
}

/// One runtime's program, and what it is run with.
#[derive(Clone)]
pub struct Program {
    pub runtime: Runtime,
    pub bin: PathBuf,
    env: Vec<(OsString, OsString)>,
}

impl Program {
    pub fn new(runtime: Runtime, bin: PathBuf, caller: &EnvSnapshot) -> Program {
        let env = caller
            .vars()
            .filter(|(name, _)| name.to_str().is_some_and(|name| KEPT.contains(&name)))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        Program { runtime, bin, env }
    }

    /// This program with more in its own environment than a runtime is ever given: a test that shows the runtime is told to keep its own
    /// environment out of a box puts a made-up secret there.
    #[cfg(test)]
    pub fn with_env(mut self, more: &[(&str, &str)]) -> Program {
        self.env
            .extend(more.iter().map(|(k, v)| ((*k).into(), (*v).into())));
        self
    }

    /// Runs `args` within `deadline`; `asked` says in a few words what that is for.
    pub fn run(
        &self,
        args: &[String],
        deadline: Duration,
        asked: &str,
    ) -> Result<Ran, RuntimeError> {
        let spec = Spec::new(&self.bin)
            .args(args)
            .envs(self.env.iter().map(|(k, v)| (k, v)));
        let outcome =
            run_within(&spec, &Within::new(deadline)).map_err(|e| RuntimeError::NotStarted {
                runtime: self.runtime.name().to_owned(),
                ext_err_txt: e.to_string(),
            })?;
        let Some(status) = outcome.status else {
            return Err(RuntimeError::TimedOut {
                runtime: self.runtime.name().to_owned(),
                asked: asked.to_owned(),
            });
        };
        Ok(Ran {
            code: status.code(),
            stdout: String::from_utf8_lossy(&outcome.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&outcome.stderr).into_owned(),
            truncated: outcome.truncated,
        })
    }

    /// As [`Program::ok`], with `input` on the program's standard input: where the values of a box go to the runtime (`--env-file`
    /// read from there), so that no command line, no file and no variable of the runtime's own environment holds them. What the box
    /// names (`CONTAINERS_CONF`, `LD_PRELOAD`, `HOME`) cannot steer the runtime, which is run with its own environment alone.
    pub fn ok_fed(
        &self,
        args: &[String],
        deadline: Duration,
        asked: &str,
        input: &[u8],
    ) -> Result<Ran, RuntimeError> {
        let spec = Spec::new(&self.bin)
            .args(args)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(input.to_vec());
        let outcome =
            run_within(&spec, &Within::new(deadline)).map_err(|e| RuntimeError::NotStarted {
                runtime: self.runtime.name().to_owned(),
                ext_err_txt: e.to_string(),
            })?;
        let Some(status) = outcome.status else {
            return Err(RuntimeError::TimedOut {
                runtime: self.runtime.name().to_owned(),
                asked: asked.to_owned(),
            });
        };
        let ran = Ran {
            code: status.code(),
            stdout: String::from_utf8_lossy(&outcome.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&outcome.stderr).into_owned(),
            truncated: outcome.truncated,
        };
        if ran.code == Some(0) {
            return Ok(ran);
        }
        Err(self.refused(asked, &ran))
    }

    /// Starts `args` with its input and its two outputs as pipes and no deadline, as a tree of its own: the program of an attached box.
    pub fn piped(
        &self,
        args: &[String],
    ) -> Result<(run_within::Piped, run_within::Pipes), RuntimeError> {
        let spec = Spec::new(&self.bin)
            .args(args)
            .envs(self.env.iter().map(|(k, v)| (k, v)));
        run_within::run_piped(&spec, |_| {}).map_err(|e| RuntimeError::NotStarted {
            runtime: self.runtime.name().to_owned(),
            ext_err_txt: e.to_string(),
        })
    }

    /// As [`Program::run`], and a refusal of the runtime is an error that says its last words.
    pub fn ok(
        &self,
        args: &[String],
        deadline: Duration,
        asked: &str,
    ) -> Result<Ran, RuntimeError> {
        let ran = self.run(args, deadline, asked)?;
        if ran.code == Some(0) {
            return Ok(ran);
        }
        Err(self.refused(asked, &ran))
    }

    pub fn refused(&self, asked: &str, ran: &Ran) -> RuntimeError {
        RuntimeError::Refused {
            runtime: self.runtime.name().to_owned(),
            asked: asked.to_owned(),
            last: last_lines(&ran.stderr, &ran.stdout),
        }
    }
}

/// The last few lines of what a runtime said: a failure carries what was said last, and not a whole build's log.
fn last_lines(stderr: &str, stdout: &str) -> String {
    const LINES: usize = 12;
    const BYTES: usize = 1500;
    let said = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    let lines: Vec<&str> = said.lines().collect();
    let kept = lines[lines.len().saturating_sub(LINES)..].join("\n");
    if kept.len() <= BYTES {
        return kept;
    }
    kept[kept.ceil_char_boundary(kept.len() - BYTES)..].to_owned()
}

#[cfg(test)]
#[path = "exec.test.rs"]
mod tests;
