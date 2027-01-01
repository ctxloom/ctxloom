//! Running git, for every adapter that runs it (step 10, G9: one runner, not
//! a copy per adapter): `remote-git` and `worktree-git`.
//!
//! A git is run in the environment its caller gives, less the variables git
//! itself calls local to a repository (`GIT_DIR` and its siblings, and the
//! numbered config overrides `git -c` exports), so nothing of the caller's
//! can steer which repository it reads; it never prompts; and it is bounded
//! in time (`run-within`): a git that does not finish within its limit is
//! killed with everything it started, and the wait for its output is bounded
//! too, so a hook or a helper that outlives it cannot hang the caller.
//!
//! What a failure means is the caller's: this crate says only what happened
//! (it could not be started, it ran out its time, or it exited unsuccessfully
//! with these words), and each adapter says it in its own terms.

mod contained;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use process_env::EnvSnapshot;
use run_within::{run_within, RunError, Spec, Within};

/// How long, once a git is over, its output is waited for by default: a hook
/// or a helper it started that outlives it can hold the pipes open.
pub const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// What the shell does before it becomes git: holds itself, and so git, to the address space in its first argument, in kibibytes.
const HOLD: &str = r#"ulimit -v "$1" || echo "ctxloom: git could not be held to $1 KiB of memory; it runs without the hold" >&2; shift; exec "$@""#;

/// How long git is given to name its repository-local variables.
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// The variables git itself says are local to a repository, asked of git
/// once, from the filesystem root with an empty environment, so nothing of
/// the caller's can steer the question. None when git cannot be asked (then
/// every `GIT_` variable counts: the scrub errs towards stripping).
pub fn local_variables() -> &'static Option<Vec<String>> {
    static LOCAL: OnceLock<Option<Vec<String>>> = OnceLock::new();
    LOCAL.get_or_init(|| {
        let top = os::host().flavor().top();
        let spec = Spec::new("git")
            .args(["rev-parse", "--local-env-vars"])
            .current_dir(top);
        let output = run_within(&spec, &Within::new(ASK_TIMEOUT).drain_grace(DRAIN_GRACE)).ok()?;
        listed(output.status.is_some_and(|s| s.success()), &output.stdout)
    })
}

/// git's answer to `rev-parse --local-env-vars`, `stdout` once it exited
/// (`succeeded`): its names, or none when it failed or named none.
fn listed(succeeded: bool, stdout: &[u8]) -> Option<Vec<String>> {
    let names: Vec<String> = String::from_utf8_lossy(stdout)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    (succeeded && !names.is_empty()).then_some(names)
}

/// Whether `key` changes which repository git operates on, or how it reads
/// it, by `local` (git's own list; none: every `GIT_` variable).
pub fn is_local(key: &str, local: &Option<Vec<String>>) -> bool {
    let Some(names) = local else {
        return key.starts_with("GIT_");
    };
    if names.iter().any(|n| n == key) {
        return true;
    }
    // The numbered pairs a counter counts are matched by prefix: no fixed
    // list can enumerate them, and git refuses a count whose pairs are gone.
    names.iter().any(|n| n == "GIT_CONFIG_COUNT")
        && (key.starts_with("GIT_CONFIG_KEY_") || key.starts_with("GIT_CONFIG_VALUE_"))
}

/// The transports git may use, whatever the user's or the project's git
/// config says. git reads this variable over `protocol.<name>.allow`, so a
/// transport left out (`ext::`, which runs a program the URL names) stays off
/// even where a config turns it on; `file` stays for local clones.
pub const ALLOWED_PROTOCOLS: &str = "https:ssh:file";

/// The environment git is run in: `inherited`, less the repository-local
/// variables, never interactive (no terminal prompt, no askpass helper) and held to
/// [`ALLOWED_PROTOCOLS`].
pub fn environment(inherited: &EnvSnapshot) -> Vec<(OsString, OsString)> {
    let local = local_variables();
    let mut env: Vec<(OsString, OsString)> = inherited
        .vars()
        .filter(|(key, _)| *key != "GIT_ALLOW_PROTOCOL" && !is_local(&key.to_string_lossy(), local))
        .map(|(key, value)| (key.to_os_string(), value.to_os_string()))
        .collect();
    env.extend([
        ("GIT_ALLOW_PROTOCOL".into(), ALLOWED_PROTOCOLS.into()),
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ("GIT_ASKPASS".into(), "".into()),
        ("SSH_ASKPASS".into(), "".into()),
    ]);
    env
}

/// The first argument that is not a flag: what a git invocation is named by
/// (`status` of `--no-pager status`), or empty when there is none.
pub fn subcommand<'a>(args: &[&'a str]) -> &'a str {
    args.iter()
        .find(|a| !a.starts_with('-'))
        .copied()
        .unwrap_or("")
}

/// Which git, how long each invocation has, and the environment it is run
/// in. The seam tests narrow to a stub program and a tiny limit.
#[derive(Clone, Debug)]
pub struct Runner {
    program: PathBuf,
    timeout: Duration,
    drain_grace: Duration,
    env: Arc<EnvSnapshot>,
    contained: bool,
    /// The most of each output that is kept; none: the default of `run-within`.
    cap: Option<usize>,
    /// The most address space a git may take; none: no hold. See [`Runner::memory_limited`].
    memory: Option<u64>,
}

/// One invocation: its working directory (the process's where none), its
/// arguments, what it is fed, and variables set after the scrub (a
/// credential), so the caller's own never mix with them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Invocation<'a> {
    pub dir: Option<&'a Path>,
    pub args: &'a [&'a str],
    pub stdin: Option<&'a [u8]>,
    pub extra_env: &'a [(OsString, OsString)],
}

impl<'a> Invocation<'a> {
    /// `git args` in `dir`.
    pub fn new(dir: Option<&'a Path>, args: &'a [&'a str]) -> Invocation<'a> {
        Invocation {
            dir,
            args,
            stdin: None,
            extra_env: &[],
        }
    }
}

/// A git that exited successfully: what it wrote.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ran {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// More was written than the runner's output cap: the first part is here and the rest was thrown away.
    pub truncated: bool,
}

/// Why an invocation did not succeed.
#[derive(Debug)]
pub enum Failure {
    /// It could not be started (the program is not there, or cannot be run).
    Spawn(RunError),
    /// It did not finish within its limit; it was killed with what it
    /// started, and reaped.
    TimedOut(Duration),
    /// It exited unsuccessfully: its status and what it wrote.
    Exited {
        status: ExitStatus,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
}

impl Failure {
    /// Whether it failed because the program was not found.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Failure::Spawn(RunError::NotFound { .. }))
    }

    /// git's own words on stderr, trimmed (empty for a failure that is not
    /// an exit).
    pub fn said(&self) -> String {
        match self {
            Failure::Exited { stderr, .. } => String::from_utf8_lossy(stderr).trim().to_string(),
            _ => String::new(),
        }
    }
}

impl Runner {
    /// `program` (a path, or a name looked up on `env`'s PATH), each
    /// invocation bounded by `timeout`, run in `env`'s environment.
    pub fn new(program: impl Into<PathBuf>, timeout: Duration, env: Arc<EnvSnapshot>) -> Runner {
        Runner {
            program: program.into(),
            timeout,
            drain_grace: DRAIN_GRACE,
            env,
            contained: false,
            cap: None,
            memory: None,
        }
    }

    /// The same, under the policy of [`contained`]: no call of it runs a hook, a watcher, a filter, a converter, an external diff, a
    /// merge driver, a signing or credential program, an editor or a pager of the repository, of the person's git configuration or of
    /// the caller's environment. It is for a git that works on a folder that something else (an agent) can write into.
    pub fn contained(mut self) -> Runner {
        self.contained = true;
        self
    }

    /// The same, with `timeout` as the limit of each invocation: the runner of a step that is given more or less time than the rest.
    pub fn limited(mut self, timeout: Duration) -> Runner {
        self.timeout = timeout;
        self
    }

    /// The same, keeping at most `bytes` of each output: what a git writes that grows with the data it reads is read for its first part.
    pub fn output_capped(mut self, bytes: usize) -> Runner {
        self.cap = Some(bytes);
        self
    }

    /// The same, with every git held to `bytes` of address space (`ulimit -v`, set by the shell that every unix has, between the fork and the
    /// exec of git: `run-within` does nothing there, and nothing is added to the build). For a git that works on data that something else
    /// wrote: none of git's own settings bound what a delta expands into (measured: a bundle of a few kilobytes makes one object of
    /// hundreds of megabytes whatever `core.bigFileThreshold`, `core.deltaBaseCacheLimit` and `pack.threads` say), so the hold is what ends
    /// it, with git's own words ("out of memory") and an exit that is not success.
    ///
    /// Where the hold cannot be set (macOS does not let a shell lower it), git runs with none: the shell says so on the error output of the
    /// call and goes on, and the time limit and the caller's own checks are all that bound it.
    pub fn memory_limited(mut self, bytes: u64) -> Runner {
        self.memory = Some(bytes);
        self
    }

    /// The same, waiting `grace` for a finished git's output.
    pub fn drain_grace(mut self, grace: Duration) -> Runner {
        self.drain_grace = grace;
        self
    }

    /// Run `invocation`: what it wrote, or why it did not succeed.
    pub fn run(&self, invocation: &Invocation<'_>) -> Result<Ran, Failure> {
        if !self.contained {
            return self.exec(invocation, &[]);
        }
        // Asked first, by a call that runs nothing: which converters and drivers the repository and the configuration name.
        let named = match self.exec(
            &Invocation::new(invocation.dir, &contained::DRIVERS_ASKED),
            &contained::environment_changes(&[]),
        ) {
            Ok(ran) => ran.stdout,
            // Exit 1 is "no key matches".
            Err(Failure::Exited { status, .. }) if status.code() == Some(1) => Vec::new(),
            Err(failure) => return Err(failure),
        };
        let changes = contained::environment_changes(&contained::blanked(&named));
        let mut args = vec!["--no-pager"];
        args.extend(invocation.args);
        self.exec(
            &Invocation {
                args: &args,
                ..*invocation
            },
            &changes,
        )
    }

    /// The program and its arguments: git itself, or the shell that holds it to its memory and becomes it.
    fn spec(&self, args: &[&str]) -> Spec {
        let Some(bytes) = self
            .memory
            .filter(|_| os::host().flavor() == os::Flavor::Unix)
        else {
            return Spec::new(self.program.as_os_str()).args(args);
        };
        // The shell's `ulimit -v` counts kibibytes. A failure to set it is said on the error output and the program runs: `exec` is not
        // conditional on it, for a platform that does not have it.
        let mut words: Vec<OsString> = vec![
            "-c".into(),
            HOLD.into(),
            "sh".into(),
            (bytes / 1024).max(1).to_string().into(),
            self.program.clone().into_os_string(),
        ];
        words.extend(args.iter().map(OsString::from));
        Spec::new("/bin/sh").args(words)
    }

    /// `invocation` in the environment of this runner, with `changes` set after the scrub (and, set to nothing, taken out).
    fn exec(
        &self,
        invocation: &Invocation<'_>,
        changes: &[(OsString, Option<OsString>)],
    ) -> Result<Ran, Failure> {
        let mut spec = self
            .spec(invocation.args)
            .envs(
                environment(&self.env)
                    .into_iter()
                    .filter(|(k, _)| !changes.iter().any(|(c, v)| c == k && v.is_none())),
            )
            .envs(
                changes
                    .iter()
                    .filter_map(|(k, v)| Some((k.as_os_str(), v.as_deref()?))),
            )
            .envs(
                invocation
                    .extra_env
                    .iter()
                    .map(|(k, v)| (k.as_os_str(), v.as_os_str())),
            );
        if let Some(dir) = invocation.dir {
            spec = spec.current_dir(dir);
        }
        if let Some(bytes) = invocation.stdin {
            spec = spec.stdin(bytes);
        }
        let mut within = Within::new(self.timeout).drain_grace(self.drain_grace);
        if let Some(cap) = self.cap {
            within = within.max_bytes(cap);
        }
        let output = run_within(&spec, &within).map_err(Failure::Spawn)?;
        let Some(status) = output.status else {
            return Err(Failure::TimedOut(self.timeout));
        };
        if status.success() {
            Ok(Ran {
                stdout: output.stdout,
                stderr: output.stderr,
                truncated: output.truncated,
            })
        } else {
            Err(Failure::Exited {
                status,
                stdout: output.stdout,
                stderr: output.stderr,
            })
        }
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "fixtures.test.rs"]
mod fixtures;

#[cfg(test)]
#[path = "contained.test.rs"]
mod contained_tests;
