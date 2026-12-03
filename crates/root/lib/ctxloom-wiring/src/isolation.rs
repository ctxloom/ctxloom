//! The isolation commands wired (S11): the worktree commands over the
//! sessions' locks and git, and `container` over the machine's runtimes, the
//! engines, the registered companions and the project's files.

use cli_support::Exit;
use std::rc::Rc;
use std::sync::Arc;

use content_fs::UserFilesFs;
use ctxloom_cli::{Call, Failure};
use ctxloom_compose::containers::{self, ImageSettings};
use isolation_ports::{Backends, Companions, Failure as PortFailure, Tooling};
use library_application::{Flags, Library};
use presentation::Catalog;
use process_env::EnvSnapshot;

use crate::{LibError, Wiring};

/// The engines `container` may be asked about, and the one a bare command
/// means: the configured default when it is an engine, else the first.
struct Engines {
    names: Vec<String>,
    library: Rc<Library>,
    flags: Flags,
}

impl Backends for Engines {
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
struct Registered {
    library: Rc<Library>,
    flags: Flags,
}

impl Companions for Registered {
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

/// What `containers::on_host` composes over besides the machine: the
/// library's engines, the registered companions and the project's files.
/// The use cases themselves are built only by `on_host`, at each caller.
struct HostInputs {
    fs: Arc<dyn file_system::Fs>,
    engines: Engines,
    registered: Registered,
    files: UserFilesFs,
    settings: ImageSettings,
    home: std::path::PathBuf,
}

/// `with_devcontainer`: whether the project's devcontainer is looked for. It
/// is a refusal where it is ambiguous or unreadable, and only a `container`
/// command that chooses an image has any use for it.
fn host_inputs(
    env: &Arc<EnvSnapshot>,
    flags: &Flags,
    with_devcontainer: bool,
) -> Result<HostInputs, LibError> {
    let wiring = Wiring::new(Arc::clone(env))?;
    let library = Rc::new(crate::library::build(&wiring)?);
    let base = library.image_base(flags).result.ok().flatten();
    let devcontainer = match wiring.ctxloom_project() {
        Some(project) if with_devcontainer => {
            ctxloom_compose::devcontainer::detect(&*wiring.fs(), &project)?
        }
        _ => None,
    };
    Ok(HostInputs {
        fs: wiring.fs(),
        engines: Engines {
            names: crate::compose::engines().names(),
            library: Rc::clone(&library),
            flags: flags.clone(),
        },
        registered: Registered {
            library: Rc::clone(&library),
            flags: flags.clone(),
        },
        files: UserFilesFs::new(wiring.fs()),
        settings: ImageSettings { base, devcontainer },
        home: wiring.home().to_path_buf(),
    })
}

/// Run `ctxloom container ...`.
pub fn container(
    env: &Arc<EnvSnapshot>,
    call: &Call<'_>,
    _catalog: &Catalog,
    out: &mut dyn std::io::Write,
) -> Result<Exit, Failure> {
    let host = host_inputs(env, &call.globals, true)
        .map_err(|e| Failure::boxed(Box::new(e), Exit::FAILED))?;
    let containers = containers::on_host(
        host.fs,
        Arc::clone(env),
        host.engines,
        host.registered,
        host.files,
        host.settings,
        &host.home,
    );
    container_cli::run(&containers, call, out)
}

/// `container check`'s verdict for `init`: a container runtime is offered
/// only where its report says one answers.
pub struct ContainerCheck<'a> {
    pub env: &'a Arc<EnvSnapshot>,
    pub flags: &'a Flags,
}

impl setup_cli::ContainerReach for ContainerCheck<'_> {
    fn unavailable(&self) -> Option<String> {
        let report = match host_inputs(self.env, self.flags, false)
            .map_err(|e| e.to_string())
            .and_then(|host| {
                containers::on_host(
                    host.fs,
                    Arc::clone(self.env),
                    host.engines,
                    host.registered,
                    host.files,
                    host.settings,
                    &host.home,
                )
                .check(None)
                .map_err(|e| e.to_string())
            }) {
            Ok(report) => report,
            Err(unreadable) => return Some(unreadable),
        };
        if report.reachable {
            return None;
        }
        Some(report.guidance.join("; "))
    }
}

#[cfg(test)]
#[path = "isolation.test.rs"]
mod tests;
