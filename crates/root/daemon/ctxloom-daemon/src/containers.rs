//! The daemon's container side: the one place the names only the daemon may
//! hold reach the mount planner. The store file's name is private to the
//! store adapter and the seal keys' directory is the sealing adapter's;
//! `ctxloom-compose` may depend on neither, so the daemon, which may, hands
//! them over.

use std::path::Path;
use std::sync::Arc;

use ctxloom_compose::mount_selection::{MountSelection, SensitiveNames};
use isolation_ports::HostTree;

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

#[cfg(test)]
#[path = "containers.test.rs"]
mod tests;
