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
    pub(crate) fn find(&self, name: &str) -> Option<PathBuf> {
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
