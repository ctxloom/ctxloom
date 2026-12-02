//! The isolation commands wired (S11): the worktree commands over the
//! sessions' locks and git, and `container` over the machine's runtimes, the
//! engines, the registered companions and the project's files.

use cli_support::Exit;
use std::rc::Rc;
use std::sync::Arc;

use cli_support::ExitClass;
use container_cli::{CheckReport, ContainerUse, Declaration, ScaffoldReport, ToolingReport};
use content_fs::UserFilesFs;
use ctxloom_cli::{Call, Failure};
use ctxloom_compose::container_admin::{ContainerError, Containers};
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

/// The use cases of `container_admin`, as the `container` frontend calls them:
/// the reports are copied across, and an error ends the command with its own
/// exit.
struct Admin<R, B, C, U>(Containers<R, B, C, U>);

fn refusal(error: ContainerError) -> Failure {
    let exit = error.exit();
    Failure::boxed(Box::new(error), exit)
}

impl<R, B, C, U> ContainerUse for Admin<R, B, C, U>
where
    R: isolation_ports::ContainerRuntimes,
    B: Backends,
    C: Companions,
    U: ctxloom_ports::UserFiles,
{
    fn check(&self, backend: Option<&str>) -> Result<CheckReport, Failure> {
        let report = self.0.check(backend).map_err(refusal)?;
        Ok(CheckReport {
            backend: report.backend,
            in_container: report.in_container,
            markers: report.markers,
            runtime: report.runtime,
            reachable: report.reachable,
            image: report.image,
            image_present: report.image_present,
            shared_fs: report.shared_fs,
            guidance: report.guidance,
        })
    }

    fn build(&self, backend: Option<&str>, runtime: Option<&str>) -> Result<(), Failure> {
        self.0.build(backend, runtime).map_err(refusal)
    }

    fn prune(&self, runtime: Option<&str>, yes: bool) -> Failure {
        refusal(self.0.prune(runtime, yes))
    }

    fn scaffold(&self) -> Result<ScaffoldReport, Failure> {
        let report = self.0.scaffold().map_err(refusal)?;
        Ok(ScaffoldReport { dir: report.dir })
    }

    fn tooling(&self) -> Result<ToolingReport, Failure> {
        let report = self.0.tooling().map_err(refusal)?;
        Ok(ToolingReport {
            instructions: report.instructions,
            declarations: report
                .declarations
                .into_iter()
                .map(|d| Declaration {
                    source: d.source,
                    content: d.content,
                })
                .collect(),
        })
    }
}

/// Run `ctxloom container ...`.
pub fn container(
    env: &Arc<EnvSnapshot>,
    call: &Call<'_>,
    _catalog: &Catalog,
    out: &mut dyn std::io::Write,
) -> Result<Exit, Failure> {
    let wired = |e: LibError| Failure::boxed(Box::new(e), Exit::FAILED);
    let wiring = Wiring::new(Arc::clone(env)).map_err(wired)?;
    let library = Rc::new(crate::library::build(&wiring).map_err(wired)?);
    let flags = call.globals.clone();
    let containers = Containers::on_host(
        wiring.fs(),
        Arc::clone(env),
        Engines {
            names: crate::compose::engines().names(),
            library: Rc::clone(&library),
            flags: flags.clone(),
        },
        Registered {
            library: Rc::clone(&library),
            flags,
        },
        UserFilesFs::new(wiring.fs()),
    );
    container_cli::run(&Admin(containers), call, out)
}

#[cfg(test)]
#[path = "isolation.test.rs"]
mod tests;
