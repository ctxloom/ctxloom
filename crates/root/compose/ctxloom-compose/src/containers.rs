//! The `container` use cases (`container-application`) composed over this
//! machine's runtimes.

use std::rc::Rc;
use std::sync::Arc;

use client_args::Flags;
use container_application::Containers;
pub use container_application::ImageSettings;
use container_runtime::{HostImages, HostRuntimes, ImageLayers, ProbeSite};
use content_fs::UserFilesFs;
use ctxloom_ports::UserFiles;
use isolation_ports::{Backends, Companions, Failure as PortFailure, Tooling};
use library_application::Library;
use process_env::EnvSnapshot;

use crate::{LibError, Wiring};

/// The engines the `container` verbs may be asked about, and the one a bare
/// verb means: the configured default when it is an engine, else the first.
pub struct ConfiguredEngines {
    names: Vec<String>,
    library: Rc<Library>,
    flags: Flags,
}

impl Backends for ConfiguredEngines {
    fn names(&self) -> Vec<String> {
        self.names.clone()
    }

    fn default_backend(&self) -> Option<String> {
        let configured = self
            .library
            .default_engine(&self.flags)
            .result
            .ok()
            .filter(|engine| self.names.contains(engine));
        configured.or_else(|| self.names.first().cloned())
    }
}

/// The registered companions' declarations: only a REGISTERED, enabled
/// companion is ever run, through the library's one probe (OD-8); one on the
/// PATH nobody registered declares nothing.
pub struct RegisteredCompanions {
    library: Rc<Library>,
    flags: Flags,
}

impl Companions for RegisteredCompanions {
    fn tooling(&self) -> Result<Vec<Tooling>, PortFailure> {
        let Ok(inits) = self.library.companion_inits(&self.flags).result else {
            return Ok(Vec::new());
        };
        Ok(inits
            .into_iter()
            .filter(|c| !c.init.tooling.is_empty())
            .map(|c| Tooling {
                source: c.name,
                content: c.init.tooling,
            })
            .collect())
    }
}

/// The `container` use cases as the daemon runs them, over `Wiring`'s
/// filesystem (the project, its configuration and its home read where the
/// caller stands) and `runtime_env`, the environment the container engine
/// runs under: the daemon's own, the one a container child is started
/// under, so the image a build makes and a check finds is the one a launch
/// starts from.
pub type ProjectContainers =
    Containers<HostRuntimes, ConfiguredEngines, RegisteredCompanions, UserFilesFs, HostImages>;

/// See [`ProjectContainers`]. `with_devcontainer`: whether the project's
/// devcontainer is looked for (a refusal where it is ambiguous or
/// unreadable, of use only to a verb that chooses an image).
pub fn for_project(
    wiring: &Wiring,
    runtime_env: &Arc<EnvSnapshot>,
    flags: &Flags,
    with_devcontainer: bool,
) -> Result<ProjectContainers, LibError> {
    let library = Rc::new(crate::library_build::build(wiring)?);
    let project = wiring.ctxloom_project().filter(|_| with_devcontainer);
    let settings = image_settings(&*wiring.fs(), &library, flags, project.as_deref())?;
    Ok(on_host(
        wiring.fs(),
        Arc::clone(runtime_env),
        ConfiguredEngines {
            names: crate::compose::engines().names(),
            library: Rc::clone(&library),
            flags: flags.clone(),
        },
        RegisteredCompanions {
            library,
            flags: flags.clone(),
        },
        UserFilesFs::new(wiring.fs()),
        settings,
        wiring.home(),
    ))
}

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

/// What a project says about its agent image: its configured `isolation.base`
/// and the devcontainer under `project`. The ONE resolution: `ctxloom
/// container build` and the daemon's start of a container child both choose
/// their image from it, so what one builds the other finds. With no `project`
/// no devcontainer is looked for.
pub fn image_settings(
    fs: &dyn file_system::Fs,
    library: &library_application::Library,
    flags: &client_args::Flags,
    project: Option<&std::path::Path>,
) -> Result<ImageSettings, crate::LibError> {
    let base = library.image_base(flags).result.ok().flatten();
    let devcontainer = match project {
        Some(project) => crate::devcontainer::detect(fs, project)?,
        None => None,
    };
    Ok(ImageSettings { base, devcontainer })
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

#[cfg(test)]
#[path = "containers.test.rs"]
mod tests;
