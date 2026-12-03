//! The runtimes on the machine.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Kind};
use isolation_ports::{ContainerRuntimes, RuntimeFacts};
use process_env::EnvSnapshot;

use crate::probe::ProbeSite;

/// How long, once a runtime has answered, its output is waited for: a helper
/// it started that outlives it can hold the pipes open.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// Runtimes found on a `PATH`.
pub struct HostRuntimes {
    pub(crate) fs: Arc<dyn Fs>,
    pub(crate) site: Option<ProbeSite>,
    pub(crate) env: Arc<EnvSnapshot>,
    pub(crate) dirs: Vec<PathBuf>,
    pub(crate) answer_within: Duration,
    pub(crate) drain_grace: Duration,
}

impl HostRuntimes {
    /// The runtimes on `dirs`, each given `answer_within` to answer `info`;
    /// `env` is where the in-container markers are read.
    pub fn new(
        fs: Arc<dyn Fs>,
        env: Arc<EnvSnapshot>,
        dirs: Vec<PathBuf>,
        answer_within: Duration,
    ) -> HostRuntimes {
        HostRuntimes {
            fs,
            site: None,
            env,
            dirs,
            answer_within,
            drain_grace: DRAIN_GRACE,
        }
    }

    /// The same, waiting `grace` for an answered runtime's output (two
    /// seconds by default).
    pub fn drain_grace(mut self, grace: Duration) -> HostRuntimes {
        self.drain_grace = grace;
        self
    }

    /// Where, and as whom, the shared-filesystem probe runs. Without one the
    /// probe is unprobed.
    pub fn probing(mut self, site: ProbeSite) -> HostRuntimes {
        self.site = Some(site);
        self
    }

    /// `env`'s `PATH`, with ten seconds to answer.
    pub fn from_env(fs: Arc<dyn Fs>, env: Arc<EnvSnapshot>) -> HostRuntimes {
        let dirs = env.search_path();
        HostRuntimes::new(fs, env, dirs, Duration::from_secs(10))
    }
}

impl HostRuntimes {
    /// Whether `runtime` has `image` locally.
    pub(crate) fn image_present_by_name(&self, runtime: &str, image: &str) -> bool {
        RUNTIMES.contains(&runtime)
            && self
                .find(runtime)
                .is_some_and(|bin| self.answers(&bin, &["image", "inspect", image]))
    }

    /// The executable `name` on the searched directories, by the file names
    /// the host looks a command up by (`docker`; on Windows `docker.exe` and
    /// the rest of `PATHEXT`'s).
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        let names = self
            .fs
            .os()
            .flavor()
            .candidates(name, self.env.utf8("PATHEXT"));
        let found = self
            .dirs
            .iter()
            .flat_map(|dir| names.iter().map(move |file| dir.join(file)))
            .find(|path| {
                self.fs
                    .metadata(path)
                    .is_ok_and(|meta| meta.kind == Kind::File && meta.executable)
            })?;
        // The command runs on the host's own path, not the caller's.
        self.fs.real_path(&found).ok()
    }

    /// Run `bin args` in the runtimes' environment, bounded: whether it
    /// exited 0 in time.
    fn answers(&self, bin: &Path, args: &[&str]) -> bool {
        crate::exec::answers(bin, args, &self.env, self.answer_within, self.drain_grace)
    }
}

/// The container engine a contained child starts under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    /// The runtime's name, as [`Images::present`] takes it.
    pub runtime: String,
    pub cli: crate::Cli,
    pub ownership: crate::Ownership,
    /// The CLI's absolute path.
    pub program: PathBuf,
}

/// Why no engine can run a contained child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    NoneInstalled,
    NoneAnswers,
    /// The first engine that answers is not rootless; rootful is never
    /// swapped in for rootless.
    NotRootless,
}

/// The variables the engine CLI is given of the host's environment: where a
/// rootless engine finds its socket and its own state.
pub const ENGINE_ENV: [&str; 4] = ["PATH", "HOME", "XDG_RUNTIME_DIR", "DOCKER_HOST"];

impl HostRuntimes {
    /// The rootless engine: podman, when it is installed and answers,
    /// whatever answers before it in the list of runtimes. An answering
    /// docker alone is no rootless engine and is never taken for one.
    pub fn rootless_engine(&self) -> Result<Engine, Unavailable> {
        let installed = self.installed();
        if installed.is_empty() {
            return Err(Unavailable::NoneInstalled);
        }
        let answering: Vec<_> = installed.iter().filter(|facts| facts.reachable).collect();
        if answering.is_empty() {
            return Err(Unavailable::NoneAnswers);
        }
        let podman = answering
            .iter()
            .find(|facts| facts.name == PODMAN)
            .ok_or(Unavailable::NotRootless)?;
        let program = self.find(&podman.name).ok_or(Unavailable::NoneInstalled)?;
        Ok(Engine {
            runtime: podman.name.clone(),
            cli: crate::Cli::Podman,
            ownership: crate::Ownership::Rootless,
            program,
        })
    }
}

/// The one runtime that is rootless.
const PODMAN: &str = "podman";

/// The names ctxloom knows container runtimes by, in preference order.
pub(crate) const RUNTIMES: [&str; 2] = ["docker", "podman"];

impl ContainerRuntimes for HostRuntimes {
    fn known(&self) -> Vec<String> {
        RUNTIMES.iter().map(ToString::to_string).collect()
    }

    // The real machine's markers: what they are depends on where the tests run
    // (a clean host has none), so no hermetic test can pin the result.
    #[cfg_attr(test, mutants::skip)]
    fn in_container(&self) -> Vec<String> {
        crate::markers_from(&crate::Real::new(
            Arc::clone(&self.fs),
            Arc::clone(&self.env),
        ))
    }

    fn rootless_runtime(&self) -> Option<String> {
        self.rootless_engine().ok().map(|engine| engine.runtime)
    }

    fn shared_fs(&self, runtime: &str, image: &str) -> String {
        self.probe_shared_fs(runtime, image)
    }

    fn installed(&self) -> Vec<RuntimeFacts> {
        RUNTIMES
            .iter()
            .filter_map(|name| {
                let bin = self.find(name)?;
                Some(RuntimeFacts {
                    name: (*name).to_string(),
                    reachable: self.answers(&bin, &["info"]),
                })
            })
            .collect()
    }
}
