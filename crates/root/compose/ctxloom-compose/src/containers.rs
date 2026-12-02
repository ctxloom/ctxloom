//! The `container` use cases (`container-application`) composed over this
//! machine's runtimes.

use std::sync::Arc;

use container_application::Containers;
use container_runtime::HostRuntimes;
use ctxloom_ports::UserFiles;
use isolation_ports::{Backends, Companions};
use process_env::EnvSnapshot;

/// The use cases over this machine's runtimes, found on `env`'s `PATH`.
pub fn on_host<B: Backends, C: Companions, U: UserFiles>(
    fs: Arc<dyn file_system::Fs>,
    env: Arc<EnvSnapshot>,
    backends: B,
    companions: C,
    files: U,
) -> Containers<HostRuntimes, B, C, U> {
    Containers::new(HostRuntimes::from_env(fs, env), backends, companions, files)
}
