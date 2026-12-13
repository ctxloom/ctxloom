//! Transient systemd user scopes: the one place a process is put in a
//! cgroup of its own.
//!
//! Why: children share their launcher's cgroup, so when one of them runs
//! away with memory the kernel's OOM kill is followed by systemd stopping the
//! WHOLE scope (`OOMPolicy=stop`, the default): the terminal, the daemon and
//! every session in it. An engine in a scope of its own, with `MemoryMax`,
//! `MemorySwapMax` and `OOMPolicy=continue`, meets its own cap and dies
//! alone; the daemon in a scope of its own, with `OOMPolicy=continue`, is
//! no longer taken down with its launcher.
//!
//! `systemd-run --scope` execs the command in the new scope, so the pid, the
//! process tree and the stdio the caller holds are the command's own.
//! Where no systemd user manager is reachable (no `systemd-run`, no bus: a
//! container, macOS) [`Reach::probe`] says why in a typed [`Uncapped`], and
//! the caller runs the command as it was, uncapped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use coded_diagnostic::{code, Arg, Diagnostic};
use file_system::Fs;
use process_env::EnvSnapshot;

/// How much memory an engine's scope may hold (`MemoryMax`).
pub const ENGINE_MEMORY_MAX: &str = "8G";
/// How much swap an engine's scope may hold (`MemorySwapMax`).
pub const ENGINE_SWAP_MAX: &str = "1G";

/// The name `systemd-run` goes by.
const SYSTEMD_RUN: &str = "systemd-run";
/// The variable naming the user's runtime directory, where the user bus is.
pub const RUNTIME_DIR_VARIABLE: &str = "XDG_RUNTIME_DIR";

/// Why a command runs uncapped: no systemd user manager is reachable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Uncapped {
    /// `systemd-run` is not on the PATH.
    NoSystemdRun,
    /// The user's runtime directory holds no bus to reach a user manager by.
    NoUserBus { runtime_dir: PathBuf },
}

impl std::fmt::Display for Uncapped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Uncapped {
    fn code(&self) -> &str {
        match self {
            Uncapped::NoSystemdRun => code!("no-systemd-run"),
            Uncapped::NoUserBus { .. } => code!("no-user-bus"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Uncapped::NoSystemdRun => Vec::new(),
            Uncapped::NoUserBus { runtime_dir } => {
                vec![("runtime_dir", runtime_dir.display().to_string().into())]
            }
        }
    }
}

/// A systemd user manager that can be asked for a scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reach {
    systemd_run: PathBuf,
    runtime_dir: PathBuf,
}

/// A command as it is run once placed: what to run, with what arguments.
pub type Argv = (String, Vec<String>);

impl Reach {
    /// The manager `path` (a PATH value) and `runtime_dir` lead to, or why
    /// there is none. `exists` says whether a path is there.
    pub fn probe(
        path: &str,
        runtime_dir: &Path,
        exists: impl Fn(&Path) -> bool,
    ) -> Result<Reach, Uncapped> {
        // `:` separates a unix PATH; `systemd-run` exists on no other.
        let systemd_run = path
            .split(':')
            .map(|dir| Path::new(dir).join(SYSTEMD_RUN))
            .find(|candidate| exists(candidate))
            .ok_or(Uncapped::NoSystemdRun)?;
        match exists(&runtime_dir.join("bus")) {
            true => Ok(Reach {
                systemd_run,
                runtime_dir: runtime_dir.to_path_buf(),
            }),
            false => Err(Uncapped::NoUserBus {
                runtime_dir: runtime_dir.to_path_buf(),
            }),
        }
    }

    /// `program` and `args` as an engine's, in a scope named `unit` that
    /// holds at most `memory_max` of memory and `swap_max` of swap, and
    /// whose OOM kills the runaway alone. `env` is the command's whole
    /// environment; `systemd-run` needs the runtime directory in it, which
    /// is added when absent and taken out again before the program runs.
    pub fn engine(
        &self,
        unit: &str,
        (memory_max, swap_max): (&str, &str),
        program: &str,
        args: &[String],
        env: &mut BTreeMap<String, String>,
    ) -> Argv {
        let mut run = self.scope(unit);
        run.extend([
            "-p".to_string(),
            format!("MemoryMax={memory_max}"),
            "-p".to_string(),
            format!("MemorySwapMax={swap_max}"),
            "--".to_string(),
        ]);
        if !env.contains_key(RUNTIME_DIR_VARIABLE) {
            env.insert(
                RUNTIME_DIR_VARIABLE.to_string(),
                self.runtime_dir.display().to_string(),
            );
            run.extend(["/usr/bin/env", "-u", RUNTIME_DIR_VARIABLE].map(String::from));
        }
        run.push(program.to_string());
        run.extend(args.iter().cloned());
        (self.systemd_run.display().to_string(), run)
    }

    /// `program` and `args` as the daemon's: a scope named `unit` of its own,
    /// whose OOM never stops the rest of it.
    pub fn daemon(&self, unit: &str, program: &str, args: &[String]) -> Argv {
        let mut run = self.scope(unit);
        run.push("--".to_string());
        run.push(program.to_string());
        run.extend(args.iter().cloned());
        (self.systemd_run.display().to_string(), run)
    }

    /// The manager this host answers with: `PATH` (the process's) searched
    /// for `systemd-run`, the runtime directory (`XDG_RUNTIME_DIR`, else
    /// `/run/user/<uid>` of the process's own user) holding the user bus.
    pub fn on_host(fs: &dyn Fs, env: &EnvSnapshot) -> Result<Reach, Uncapped> {
        let path = env.utf8("PATH").unwrap_or_default();
        let from_variable = env.utf8(RUNTIME_DIR_VARIABLE);
        let status = fs
            .read_to_string(Path::new("/proc/self/status"))
            .unwrap_or_default();
        let runtime_dir = runtime_dir_of(from_variable, &status);
        Reach::probe(path, &runtime_dir, |at| fs.exists(at).unwrap_or(false))
    }

    /// The runtime directory the manager is reached through.
    pub fn runtime_dir(&self) -> &Path {
        &self.runtime_dir
    }

    fn scope(&self, unit: &str) -> Vec<String> {
        // --collect: a scope that ended failed (an OOM kill) is let go, so
        // its name is free again.
        [
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "-p",
            "OOMPolicy=continue",
            "--unit",
        ]
        .map(String::from)
        .into_iter()
        .chain([unit.to_string()])
        .collect()
    }
}

/// The runtime directory: the variable when it is set, else
/// `/run/user/<uid>` of the real user `status` (a `/proc/<pid>/status`) names;
/// with neither, a path nothing is at.
fn runtime_dir_of(variable: Option<&str>, status: &str) -> PathBuf {
    if let Some(dir) = variable.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().next());
    match uid {
        Some(uid) => PathBuf::from("/run/user").join(uid),
        None => PathBuf::from("/nonexistent"),
    }
}

/// A scope name no other of this process's is: `<kind>-<pid>-<n>`.
pub fn unit_name(kind: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "ctxloom-{kind}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// `uncapped` in words, with its remedy, from this crate's catalog.
pub fn said(uncapped: &Uncapped) -> String {
    match presentation::Catalog::en_us(&[EN_US]) {
        Ok(catalog) => match catalog.fix(uncapped) {
            Some(fix) => format!("{}: {fix}", catalog.message(uncapped)),
            None => catalog.message(uncapped),
        },
        Err(_) => uncapped.to_string(),
    }
}

/// What a foreground command says a notice with: its own stderr.
pub fn on_stderr() -> std::sync::Arc<dyn Fn(&str) + Send + Sync> {
    use std::io::Write as _;
    std::sync::Arc::new(|line: &str| {
        let _ = writeln!(std::io::stderr(), "ctxloom: {line}");
    })
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every notice this crate defines, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(Uncapped::NoSystemdRun),
        Box::new(Uncapped::NoUserBus {
            runtime_dir: PathBuf::from("/run/user/1000"),
        }),
    ]
}

#[cfg(test)]
#[path = "scope.test.rs"]
mod tests;
