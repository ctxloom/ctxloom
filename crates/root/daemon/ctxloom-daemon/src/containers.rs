//! The daemon's container side: the one place the names only the daemon may
//! hold reach the mount planner. The store file's name is private to the
//! store adapter and the seal keys' directory is the sealing adapter's;
//! `ctxloom-compose` may depend on neither, so the daemon, which may, hands
//! them over.

use std::path::Path;
use std::sync::Arc;

use ctxloom_compose::container_hosts::{ProbedHosts, ProjectImages};
use ctxloom_compose::container_launcher::ContainerLauncher;
use ctxloom_compose::containers::ImageSettings;
use ctxloom_compose::host_tree::FsHostTree;
use ctxloom_compose::mount_selection::{MountSelection, SensitiveNames};
use file_system::Fs;
use isolation_ports::HostTree;
use process_env::EnvSnapshot;

/// The mount selection of the runs under `home`: the sensitive set of the
/// ctxloom home is the store's file, the seal keys' directory, the config
/// and the daemon's directory.
pub fn mount_selection(home: &Path, tree: Arc<dyn HostTree>) -> MountSelection {
    MountSelection::new(
        home,
        SensitiveNames {
            store_file: ctxloom_store_sqlite::FILE_NAME,
            keys_dir: ctxloom_sealing::KEYS_DIR,
        },
        tree,
    )
}

/// What starts the children of container sessions: the engine and its image
/// are probed at each start, and a machine without them refuses the start
/// with its typed finding. A contained child never falls back to the host.
pub fn container_launcher(
    (home, temp): (&Path, &Path),
    fs: &Arc<dyn Fs>,
    env: &Arc<EnvSnapshot>,
    daemon_port: u16,
) -> Arc<ContainerLauncher> {
    let launcher = ContainerLauncher::new(
        Arc::new(host_launcher::HostLauncher::default()),
        mount_selection(home, Arc::new(FsHostTree::over(Arc::clone(fs)))),
        ProbedHosts::over(
            Arc::clone(fs),
            Arc::clone(env),
            Arc::new(ChildProjectImages {
                fs: Arc::clone(fs),
                home: home.to_path_buf(),
                temp: temp.to_path_buf(),
            }),
        ),
        home,
    )
    .with_daemon_ports(vec![daemon_port]);
    // The static ctxloom `just install` put beside this daemon's own program
    // is what every child runs; a test harness has none and starts children
    // without one.
    Arc::new(
        match ctxloom_compose::daemon::own_executable()
            .and_then(|exe| ctxloom_compose::container_guest::guest_beside(&exe))
        {
            Some(guest) => launcher.with_guest(Arc::clone(fs), &guest),
            None => launcher,
        },
    )
}

/// The image settings of the project a child works in, read as a ctxloom
/// process in that project reads its configuration (`child_library`) and
/// resolved as `ctxloom container build` resolves them.
struct ChildProjectImages {
    fs: Arc<dyn Fs>,
    home: std::path::PathBuf,
    temp: std::path::PathBuf,
}

impl ProjectImages for ChildProjectImages {
    fn settings(&self, project: &Path) -> Result<ImageSettings, String> {
        let library = crate::child_library(
            &self.home,
            &self.temp,
            &project.display().to_string(),
            &std::collections::BTreeMap::new(),
        )?;
        ctxloom_compose::containers::image_settings(
            &*self.fs,
            &library,
            &client_args::Flags::default(),
            Some(project),
        )
        .map_err(|e| e.to_string())
    }
}

/// What the sweep removes a lost run's containers with: those labelled with
/// this home and the run, by the engine this machine has.
pub fn container_releases(
    home: &Path,
    fs: &Arc<dyn Fs>,
    env: &Arc<EnvSnapshot>,
) -> Arc<dyn isolation_ports::ContainerReleases> {
    ctxloom_compose::container_hosts::container_releases(home, fs, env)
}

#[cfg(test)]
#[path = "containers.test.rs"]
mod tests;
