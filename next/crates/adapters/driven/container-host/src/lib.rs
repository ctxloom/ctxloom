//! The container-ports over this machine: podman and docker by their command lines, the owners of what a command makes by lock
//! files, the machine's addresses, and the check's own service.

mod addresses;
mod args;
#[cfg(any(test, feature = "test-support"))]
mod beacon;
mod exec;
mod owners;
mod parse;
mod proxy_images;
mod records;
mod releases;
mod routes;
mod run_files;
mod runtime_cli;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use container_ports::{ContainerRuntime, Runtime, RuntimeFacts, Runtimes};
use file_system::{Fs, Kind};
use process_env::EnvSnapshot;

pub use addresses::HostAddresses;
#[cfg(any(test, feature = "test-support"))]
pub use beacon::HostBeacons;
use exec::Program;
pub use exec::KEPT as RUNTIME_ENVIRONMENT;
pub use owners::FileOwners;
pub use proxy_images::FileRecordedImages;
pub use records::FileRecords;
pub use releases::HostReleases;
pub use run_files::FileRunFiles;
use runtime_cli::CliRuntime;

/// How long a runtime has to answer a question about itself.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// The runtimes that are on the directories of a `PATH`.
pub struct HostRuntimes {
    fs: Arc<dyn Fs>,
    env: Arc<EnvSnapshot>,
    dirs: Vec<PathBuf>,
    /// Where the folders of builds are made.
    scratch: PathBuf,
}

impl HostRuntimes {
    /// The runtimes on `dirs`, as `env` has them; builds of text are made in folders under `scratch`.
    pub fn new(
        fs: Arc<dyn Fs>,
        env: Arc<EnvSnapshot>,
        dirs: Vec<PathBuf>,
        scratch: PathBuf,
    ) -> HostRuntimes {
        HostRuntimes {
            fs,
            env,
            dirs,
            scratch,
        }
    }

    /// The runtimes on `env`'s own `PATH`.
    pub fn from_env(fs: Arc<dyn Fs>, env: Arc<EnvSnapshot>, scratch: PathBuf) -> HostRuntimes {
        let dirs = env.search_path();
        HostRuntimes::new(fs, env, dirs, scratch)
    }

    /// The executable `runtime` on the searched directories.
    fn find(&self, runtime: Runtime) -> Option<PathBuf> {
        self.dirs
            .iter()
            .map(|dir| dir.join(runtime.name()))
            .find(|path| {
                self.fs
                    .metadata(path)
                    .is_ok_and(|meta| meta.kind == Kind::File && meta.executable)
            })
            .and_then(|path| self.fs.real_path(&path).ok())
    }

    fn program(&self, runtime: Runtime) -> Option<Program> {
        self.find(runtime)
            .map(|bin| Program::new(runtime, bin, &self.env))
    }
}

impl Runtimes for HostRuntimes {
    fn installed(&self) -> Vec<RuntimeFacts> {
        Runtime::PREFERENCE
            .iter()
            .filter_map(|runtime| {
                let program = self.program(*runtime)?;
                let said = program
                    .run(
                        &args::info(*runtime),
                        ANSWER_WITHIN,
                        "say whether it runs without rights",
                    )
                    .ok()
                    .filter(|ran| ran.code == Some(0));
                Some(RuntimeFacts {
                    runtime: *runtime,
                    answers: said.is_some(),
                    rootless: said.is_some_and(|ran| args::rootless(*runtime, &ran.stdout)),
                })
            })
            .collect()
    }

    fn open(&self, runtime: Runtime) -> Arc<dyn ContainerRuntime> {
        let bin = self
            .find(runtime)
            .unwrap_or_else(|| PathBuf::from(runtime.name()));
        Arc::new(CliRuntime::new(
            Program::new(runtime, bin, &self.env),
            Arc::clone(&self.fs),
            self.scratch.clone(),
        ))
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "real.test.rs"]
mod real;
