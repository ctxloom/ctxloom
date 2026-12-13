//! The selection of one run's mounts: the one place that hands the planner
//! its data. The private-state patterns come from `library`, the sensitive
//! set of the ctxloom home from its owners' names (the store file the caller
//! names, the config file, the keys directory the caller names, the daemon
//! directory), and the layer list is built here and nowhere else. The
//! planner and the spec builder below this name no owner and no layer.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use config_files::{CONFIG_FILE_NAME, HOME_LIBRARY_DIR, SECRETS_DIR};
use isolation_ports::{
    ensure_and_replan, plan, Chosen, Failure, GitLayer, GuestBinaryLayer, HostTree, ImplicitMount,
    LayerAt, LayerMounts, MountLayer, MountPlan, PlanInput, PlanRefusal, ProjectMaps, Protected,
    RunShape, SecretFilesLayer, SensitiveSet, SessionHomeLayer,
};
use library::write::scaffold::PRIVATE_STATE_PATTERNS;
use run_ports::DAEMON_DIR;

/// The names the sensitive set needs that this crate may not depend on the
/// owner of: the store adapter's file name and the seal keys' directory.
#[derive(Clone, Copy, Debug)]
pub struct SensitiveNames<'a> {
    pub store_file: &'a str,
    pub keys_dir: &'a str,
}

/// What a run's mounts are: the plan, the choices it was made from and what
/// it protects, for `ContainerSpec::validate`.
#[derive(Clone, Debug)]
pub struct Planned {
    pub plan: MountPlan,
    pub chosen: Chosen,
    pub protected: Protected,
}

/// Plans and prepares the mounts of runs under one ctxloom home.
pub struct MountSelection {
    home: PathBuf,
    sensitive: SensitiveSet,
    tree: Arc<dyn HostTree>,
    layers: Vec<Box<dyn MountLayer>>,
    /// The static ctxloom each run is given, when the selection has one.
    guest: Option<GuestBinaryLayer>,
}

/// SQLite's write-ahead log and shared memory beside the database file.
const STORE_SIDE_FILES: [&str; 2] = ["-wal", "-shm"];

impl MountSelection {
    /// A selection under `home` (canonical), reading `tree`.
    pub fn new(home: &Path, names: SensitiveNames, tree: Arc<dyn HostTree>) -> MountSelection {
        let at = |name: &str| home.join(name).display().to_string();
        let files = std::iter::once(at(names.store_file))
            .chain(
                STORE_SIDE_FILES
                    .iter()
                    .map(|suffix| at(&format!("{}{suffix}", names.store_file))),
            )
            .chain(std::iter::once(at(&format!(
                "{HOME_LIBRARY_DIR}/{CONFIG_FILE_NAME}"
            ))))
            .collect();
        MountSelection {
            home: home.to_path_buf(),
            sensitive: SensitiveSet {
                files,
                // The home library's secrets overlay (D-secrets) is withheld
                // from every run: a run that reads MCP servers is given it
                // only by its own footprint.
                dirs: vec![
                    at(names.keys_dir),
                    at(DAEMON_DIR),
                    at(&format!("{HOME_LIBRARY_DIR}/{SECRETS_DIR}")),
                    // The migration's backup holds every inline secret whole.
                    at(crate::migrate::BACKUP_DIR),
                ],
            },
            tree,
            // The layer list: a new layer is one entry here and its tests.
            layers: vec![Box::new(GitLayer)],
            guest: None,
        }
    }

    /// This selection, mounting the guest binary at `host` into every run.
    #[must_use]
    pub fn with_guest(mut self, host: &Path) -> MountSelection {
        self.guest = Some(GuestBinaryLayer::of(&host.display().to_string()));
        self
    }

    fn plan_once(
        &self,
        run: RunShape,
        maps: ProjectMaps,
        session_home: Option<&SessionHomeLayer>,
        secrets: &SecretFilesLayer,
    ) -> Result<Planned, PlanRefusal> {
        let implicit = implicit_of(run);
        let layers: Vec<&dyn MountLayer> = self
            .layers
            .iter()
            .map(Box::as_ref)
            .chain(self.guest.as_ref().map(|layer| layer as &dyn MountLayer))
            .chain(session_home.map(|layer| layer as &dyn MountLayer))
            .chain(std::iter::once(secrets as &dyn MountLayer))
            .collect();
        let layers = LayerMounts::ask(
            &layers,
            &LayerAt {
                implicit: &implicit,
            },
            &*self.tree,
        )?;
        let chosen = Chosen { maps, layers };
        let home = self.home.display().to_string();
        let mounts = plan(
            &PlanInput {
                run,
                chosen: &chosen,
                private_state: &PRIVATE_STATE_PATTERNS,
                sensitive: &self.sensitive,
                home: &home,
            },
            &*self.tree,
        )?;
        let protected = Protected::of_plan(&mounts, &home);
        Ok(Planned {
            plan: mounts,
            chosen,
            protected,
        })
    }

    /// The plan for `run`, reading and writing nothing: a dry run, `container
    /// check` and the plan-time refusal all call this. `session_home` is the
    /// one directory of the ctxloom home a contained child's engine runs in,
    /// when it has one, and `secret_files` the files of its environment's
    /// `${file:}` entries.
    pub fn check(
        &self,
        run: RunShape,
        maps: ProjectMaps,
        session_home: Option<&Path>,
        secret_files: &[run_ports::SecretFile],
    ) -> Result<Planned, Failure> {
        let layer = session_home.map(|dir| SessionHomeLayer::of(&dir.display().to_string()));
        self.plan_once(run, maps, layer.as_ref(), &secrets_layer(secret_files))
            .map_err(boxed)
    }

    /// What the launcher validates and mounts: the plan, the leaves it lists
    /// made, and the plan made again from a fresh read with nothing left to
    /// make.
    pub fn prepare(
        &self,
        run: RunShape,
        maps: ProjectMaps,
        session_home: Option<&Path>,
        secret_files: &[run_ports::SecretFile],
    ) -> Result<Planned, Failure> {
        let layer = session_home.map(|dir| SessionHomeLayer::of(&dir.display().to_string()));
        let secrets = secrets_layer(secret_files);
        let first = self
            .plan_once(run, maps.clone(), layer.as_ref(), &secrets)
            .map_err(boxed)?;
        let mut again: Option<Planned> = None;
        ensure_and_replan(&*self.tree, &first.plan, &mut || {
            let planned = self.plan_once(run, maps.clone(), layer.as_ref(), &secrets)?;
            let plan = planned.plan.clone();
            again = Some(planned);
            Ok(plan)
        })
        .map_err(boxed)?;
        Ok(again.expect("the second plan was made when ensure_and_replan returned Ok"))
    }
}

fn secrets_layer(files: &[run_ports::SecretFile]) -> SecretFilesLayer {
    SecretFilesLayer::of(
        files
            .iter()
            .map(|file| (file.variable.clone(), file.path.clone()))
            .collect(),
    )
}

fn implicit_of(run: RunShape) -> Vec<ImplicitMount> {
    let mount = |host: &str, access| ImplicitMount {
        host: host.to_string(),
        access,
    };
    match run {
        RunShape::Project { project } => vec![mount(project, isolation_ports::Access::Rw)],
        RunShape::Worktree { checkout, live } => vec![
            mount(live, isolation_ports::Access::Ro),
            mount(checkout, isolation_ports::Access::Rw),
        ],
    }
}

fn boxed<E: coded_diagnostic::Diagnostic + 'static>(refusal: E) -> Failure {
    Box::new(refusal)
}
