//! The `container` use cases (`container-application`) composed over this
//! machine's runtimes.

use std::sync::Arc;

use container_application::Containers;
pub use container_application::ImageSettings;
use container_runtime::{HostImages, HostRuntimes, ImageLayers, ProbeSite};
use ctxloom_ports::UserFiles;
use isolation_ports::{Backends, Companions};
use process_env::EnvSnapshot;

/// The use cases over this machine's runtimes, found on `env`'s `PATH`, with
/// the project's image `settings`, probing the shared filesystem under the
/// ctxloom `home`. `mock` runs on the base alone.
pub fn on_host<B: Backends, C: Companions, U: UserFiles>(
    fs: Arc<dyn file_system::Fs>,
    env: Arc<EnvSnapshot>,
    backends: B,
    companions: C,
    files: U,
    settings: ImageSettings,
    home: &std::path::Path,
) -> Containers<HostRuntimes, B, C, U, HostImages> {
    let images = host_images(&fs, &env);
    let mut runtimes = HostRuntimes::from_env(Arc::clone(&fs), env);
    if let Some(site) = ProbeSite::detect(&*fs, home.to_path_buf()) {
        runtimes = runtimes.probing(site);
    }
    Containers::new(runtimes, backends, companions, files, images, settings)
}

/// The agent images of this machine's runtimes, found on `env`'s `PATH`.
pub fn host_images(fs: &Arc<dyn file_system::Fs>, env: &Arc<EnvSnapshot>) -> HostImages {
    HostImages::new(
        HostRuntimes::from_env(Arc::clone(fs), Arc::clone(env)),
        Arc::clone(fs),
        ImageLayers::new(
            container_application::BASE,
            [
                ("claude-code", container_application::CLAUDE_CODE_LAYER),
                ("opencode", container_application::OPENCODE_LAYER),
                ("mock", ""),
            ],
        ),
        env.temp_dir().to_path_buf(),
    )
}
