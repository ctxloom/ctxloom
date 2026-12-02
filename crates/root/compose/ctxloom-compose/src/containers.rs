//! The `container` use cases (`container-application`) composed over this
//! machine's runtimes.

use std::sync::Arc;

use container_application::Containers;
pub use container_application::ImageSettings;
use container_runtime::{HostImages, HostRuntimes, ImageLayers};
use ctxloom_ports::UserFiles;
use isolation_ports::{Backends, Companions};
use process_env::EnvSnapshot;

/// The use cases over this machine's runtimes, found on `env`'s `PATH`, with
/// the project's image `settings`. `mock` runs on the base alone.
pub fn on_host<B: Backends, C: Companions, U: UserFiles>(
    fs: Arc<dyn file_system::Fs>,
    env: Arc<EnvSnapshot>,
    backends: B,
    companions: C,
    files: U,
    settings: ImageSettings,
) -> Containers<HostRuntimes, B, C, U, HostImages> {
    let scratch = env.temp_dir().to_path_buf();
    let images = HostImages::new(
        HostRuntimes::from_env(Arc::clone(&fs), Arc::clone(&env)),
        Arc::clone(&fs),
        ImageLayers::new(
            container_application::BASE,
            [
                ("claude-code", container_application::CLAUDE_CODE_LAYER),
                ("opencode", container_application::OPENCODE_LAYER),
                ("mock", ""),
            ],
        ),
        scratch,
    );
    Containers::new(
        HostRuntimes::from_env(fs, env),
        backends,
        companions,
        files,
        images,
        settings,
    )
}
