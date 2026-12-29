//! The `CompanionProbe` port as a process (Go's `companions.Verify` and
//! `Prober.ProbeCompanionLoadouts`): a companion's program found on the
//! `PATH` of the site it is asked at, and run there as `<program> loadout
//! --format yaml` with a time limit (Go's is three seconds), its output read,
//! a program that outlives the limit killed with everything it started
//! (`run-within`).
//!
//! The one probe every caller uses (OD-8): it holds no environment and no
//! directory of its own. Each call names its site (D1): the environment the
//! program runs in, exactly, whose `PATH` is searched, and the directory it
//! runs in, the caller's project root.
//!
//! The outcomes are Go's: a program not on the `PATH` is absent; one that ran
//! and exited with a status offers no loadout; one that succeeded and printed
//! nothing is silent; one that was killed, timed out or could not be started
//! failed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ctxloom_ports::{CompanionLoadout, CompanionProbe, ProbeSite};
use file_system::{Fs, Kind};
use os::Flavor;
use process_env::EnvSnapshot;
use run_within::{run_piped, run_within, Spec, Within};

/// How long, once the companion is over, its output is waited for: a helper
/// it started that outlives it can hold the pipe open.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// Go's bound on a companion's answer.
pub const STANDARD_LIMIT: Duration = Duration::from_secs(3);

/// Probes a companion's program by running it.
pub struct ProcessProbe {
    limit: Duration,
    drain_grace: Duration,
    /// Where a program is looked for: the filesystem seam.
    fs: Arc<dyn Fs>,
    /// How the host spells a `PATH` and a program's file names.
    flavor: Flavor,
    /// The most a program may answer, and a program that is ended with everything it started whether it ended itself or not; none:
    /// as Go's probe does it (a program that exits is not asked to take its helpers with it, and the answer is read up to 64 MiB).
    strict: Option<usize>,
}

impl ProcessProbe {
    /// A probe that gives a program `limit` to answer, finding it through
    /// `fs` as a `flavor` host spells it.
    pub fn new(limit: Duration, fs: Arc<dyn Fs>, flavor: Flavor) -> ProcessProbe {
        ProcessProbe {
            limit,
            drain_grace: DRAIN_GRACE,
            fs,
            flavor,
            strict: None,
        }
    }

    /// The same, ending the program with everything it started when it is over, whether it ended itself or not, and refusing an
    /// answer of more than `max_answer` bytes (a failed probe, not a loadout cut short). For the caller that runs a companion once for
    /// each run of an agent and leaves nothing of it behind.
    #[must_use]
    pub fn strict(mut self, max_answer: usize) -> ProcessProbe {
        self.strict = Some(max_answer);
        self
    }

    /// The same, waiting `grace` for a finished program's output (two
    /// seconds by default).
    pub fn drain_grace(mut self, grace: Duration) -> ProcessProbe {
        self.drain_grace = grace;
        self
    }

    /// Go's three seconds.
    pub fn standard(fs: Arc<dyn Fs>, flavor: Flavor) -> ProcessProbe {
        ProcessProbe::new(STANDARD_LIMIT, fs, flavor)
    }

    fn runnable(&self, candidate: &Path) -> Option<String> {
        let meta = self.fs.metadata(candidate).ok()?;
        (meta.kind == Kind::File && meta.executable).then(|| candidate.display().to_string())
    }

    /// The site's environment as a snapshot, for its `PATH` and `PATHEXT`.
    fn snapshot(&self, site: &ProbeSite) -> EnvSnapshot {
        EnvSnapshot::from_parts(
            self.flavor,
            Ok(PathBuf::from(&site.cwd)),
            PathBuf::from(&site.cwd),
            site.env.iter().map(|(k, v)| (k.into(), v.into())),
        )
    }
}

/// What a reader of one pipe found: what it kept (up to `max`), and whether more was written than that.
struct Read {
    kept: Vec<u8>,
    cut: bool,
}

/// Reads `pipe` to its end, keeping `max` bytes at most and discarding the rest as it comes, so that a program that writes for ever
/// neither fills the memory nor blocks on a full pipe.
fn read_capped(mut pipe: impl std::io::Read, max: usize) -> Read {
    let mut found = Read {
        kept: Vec::new(),
        cut: false,
    };
    let mut chunk = [0u8; 8192];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) | Err(_) => return found,
            Ok(n) => {
                let room = max.saturating_sub(found.kept.len()).min(n);
                found.kept.extend_from_slice(&chunk[..room]);
                found.cut |= room < n;
            }
        }
    }
}

impl ProcessProbe {
    /// [`CompanionProbe::loadout`] for a strict probe: the program runs as a tree of its own, which is killed when the program has
    /// exited as well as at the limit, so that nothing it started outlives the asking.
    fn loadout_strictly(&self, spec: &Spec, max: usize) -> CompanionLoadout {
        let (program, pipes) = match run_piped(spec, |_| {}) {
            Ok(started) => started,
            Err(e) => return CompanionLoadout::ProbeFailed(e.io().to_string()),
        };
        // The program is given no input.
        drop(pipes.stdin);
        let (told, heard) = std::sync::mpsc::channel();
        for (pipe, own) in [
            (
                Box::new(pipes.stdout) as Box<dyn std::io::Read + Send>,
                true,
            ),
            (Box::new(pipes.stderr), false),
        ] {
            let told = told.clone();
            std::thread::spawn(move || {
                let _ = told.send((own, read_capped(pipe, max)));
            });
        }
        drop(told);
        let until = std::time::Instant::now() + self.limit;
        let status = loop {
            match program.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if std::time::Instant::now() >= until => break None,
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => {
                    let _ = program.kill_tree();
                    return CompanionLoadout::ProbeFailed(e.io().to_string());
                }
            }
        };
        // Over, or out of time: either way everything it started goes with it, and that closes the pipes the readers wait on.
        let ended = program.kill_tree();
        let mut answer = None;
        let drain_until = std::time::Instant::now() + self.drain_grace;
        for _ in 0..2 {
            let left = drain_until.saturating_duration_since(std::time::Instant::now());
            match heard.recv_timeout(left) {
                Ok((true, read)) => answer = Some(read),
                Ok((false, _)) => {}
                // A process that left the program's group still holds a pipe: what was read so far is all there is.
                Err(_) => break,
            }
        }
        if let Err(e) = ended {
            return CompanionLoadout::ProbeFailed(e.io().to_string());
        }
        let Some(status) = status else {
            return CompanionLoadout::ProbeFailed(format!(
                "did not answer within {}ms",
                self.limit.as_millis()
            ));
        };
        if !status.success() {
            return if status.code().is_some() {
                CompanionLoadout::NoLoadout(status.to_string())
            } else {
                CompanionLoadout::ProbeFailed(status.to_string())
            };
        }
        match answer {
            Some(read) if read.cut => {
                CompanionLoadout::ProbeFailed(format!("answered more than {max} bytes"))
            }
            Some(read) if !read.kept.is_empty() => {
                CompanionLoadout::Loaded(String::from_utf8_lossy(&read.kept).into_owned())
            }
            _ => CompanionLoadout::Silent,
        }
    }
}

impl CompanionProbe for ProcessProbe {
    fn find(&self, program: &str, site: &ProbeSite) -> Option<String> {
        // A name, never a path (OD-10): one with a separator is no program
        // of a companion's.
        if program.is_empty() || program.contains(['/', '\\']) {
            return None;
        }
        let env = self.snapshot(site);
        let names = self.flavor.candidates(program, env.utf8("PATHEXT"));
        env.search_path()
            .iter()
            .find_map(|dir| names.iter().find_map(|file| self.runnable(&dir.join(file))))
    }

    fn loadout(&self, program: &str, site: &ProbeSite) -> CompanionLoadout {
        let Some(path) = self.find(program, site) else {
            return CompanionLoadout::Absent;
        };
        let mut spec = Spec::new(&path)
            .args(["loadout", "--format", "yaml"])
            .envs(site.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        if !site.cwd.is_empty() {
            spec = spec.current_dir(&site.cwd);
        }
        if let Some(max) = self.strict {
            return self.loadout_strictly(&spec, max);
        }
        let outcome = match run_within(
            &spec,
            &Within::new(self.limit).drain_grace(self.drain_grace),
        ) {
            Ok(outcome) => outcome,
            Err(e) => return CompanionLoadout::ProbeFailed(e.io().to_string()),
        };
        let Some(status) = outcome.status else {
            return CompanionLoadout::ProbeFailed(format!(
                "did not answer within {}ms",
                self.limit.as_millis()
            ));
        };
        if !status.success() {
            // An exit with a status answered; a signal did not.
            return if status.code().is_some() {
                CompanionLoadout::NoLoadout(status.to_string())
            } else {
                CompanionLoadout::ProbeFailed(status.to_string())
            };
        }
        if outcome.stdout.is_empty() {
            return CompanionLoadout::Silent;
        }
        CompanionLoadout::Loaded(String::from_utf8_lossy(&outcome.stdout).into_owned())
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
