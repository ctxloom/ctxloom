//! The daemon's container side: the one place the names only the daemon may
//! hold reach the mount planner. The store file's name is private to the
//! store adapter and the seal keys' directory is the sealing adapter's;
//! `ctxloom-compose` may depend on neither, so the daemon, which may, hands
//! them over.

use std::path::Path;
use std::sync::Arc;

use ctxloom_compose::container_hosts::ProbedHosts;
use ctxloom_compose::container_launcher::ContainerLauncher;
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
    home: &Path,
    fs: &Arc<dyn Fs>,
    env: &Arc<EnvSnapshot>,
) -> Arc<ContainerLauncher> {
    Arc::new(ContainerLauncher::new(
        Arc::new(host_launcher::HostLauncher::default()),
        mount_selection(home, Arc::new(FsHostTree::over(Arc::clone(fs)))),
        ProbedHosts::over(Arc::clone(fs), Arc::clone(env)),
        home,
    ))
}

#[cfg(test)]
#[path = "containers.test.rs"]
mod tests;
