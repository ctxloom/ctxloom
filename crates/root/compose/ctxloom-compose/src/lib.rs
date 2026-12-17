//! ctxloom's wiring: the core's ports over their default adapters, built
//! once for the binary and the tests.
//!
//! - [`session_harp`], [`project_harp`]: a session's and a project's harp, `adjective-adjective-noun`, from
//!   taskloom's `harp-names` (its project-id shape) behind the `Names` port.
//! - [`run_id`]: a run's id, UUIDv5 of its session and incarnation (D5 Q4),
//!   so the same incarnation of the same session is the same run.
//! - [`Wiring`]: the process's home and filesystem, and the project stores
//!   opened over them.

pub mod capture;
pub mod checkout;
pub mod compose;
pub mod container_guest;
pub mod container_hosts;
pub mod container_launcher;
pub mod containers;
pub mod daemon;
pub mod devcontainer;
pub mod engine_scope;
pub mod error;
pub mod frontend;
pub mod frontend_asks;
mod frontend_asks_watch;
mod frontend_feeds;
pub mod hook_asks;
pub mod hook_input;
pub mod hook_library;
pub mod hook_messages;
pub mod host_tree;
pub mod library_build;
pub mod migrate;
pub mod mount_selection;
pub mod oneshot;
pub mod process_env;
pub mod program;
pub mod project_maps;
pub mod rebind;
pub mod root_flag;
pub mod runner;
pub mod setup;
pub mod signals;
pub mod station_process;
#[cfg(feature = "test-support")]
pub mod store_verb;
pub mod sweep_config;
pub mod temp_root;
#[cfg(feature = "test-support")]
pub mod test_error;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ::process_env::EnvSnapshot;
use config_files::{find_app_dir, AppDir, Surroundings};
use file_system::{Fs, Os};
use harp_names::HarpNames;
use library_build::PathSearch;
use os::Mode;
use ports::Names;
use project_registry::{Environment, ProjectRegistry};

use uuid::Uuid;

pub use capture::{
    daemon_sink, DaemonSink, Deadline, EdgeSink, HoldingRecording, HookReach, HookRecording,
    HookSink, RunIds, SessionIds, Unreachable,
};
pub use checkout::{checkout_file, checkout_harp, checkout_tree, mint_checkout_harp};
pub use compose::engines;
/// The container runtime's and the isolation ports' diagnostics, for the
/// binary's catalog test: the binary reaches the engine adapter through this
/// crate only.
#[cfg(any(test, feature = "test-support"))]
pub fn container_diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut samples = container_runtime::diagnostic_samples();
    samples.extend(isolation_ports::diagnostic_samples());
    samples
}
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{LibError, EN_US};
pub use process_env::ProcessEnv;
#[cfg(feature = "test-support")]
pub use store_verb::{SeedArgs, StoreTest, StoreVerb};
pub use sweep_config::SweepSettings;
#[cfg(feature = "test-support")]
pub use test_error::TestError;

/// Where ctxloom keeps a project's id marker, under the work root.
///
/// Invariant: it lives under `.ctxloom`, so a ctxloom session writes nothing
/// outside `.ctxloom` and `~/.ctxloom` (leaving is deleting them), and it is
/// COMMITTED, not private state (ruling K4): a clone, a shallow clone and a
/// linked worktree all carry it, so they are one project, and a fork shares
/// it until it is re-minted. It holds the project's harp. taskloom's registry
/// reads and writes this marker alone: a retired marker (`.project-id`,
/// `.ctxloom/project-id`) is adopted once into it, keeping its id.
pub const PROJECT_MARKER: &str = project_registry::MARKER;

/// The project registry, its marker at [`PROJECT_MARKER`].
pub fn registry<N>(fs: Arc<dyn Fs>, environment: Environment, names: N) -> ProjectRegistry<N> {
    ProjectRegistry::new(fs, environment, names)
}

/// The names a first init's project is minted with (step 10c U6): its id
/// the one the daemon named it by, every other name harp-names'.
struct Minted(String);

impl ports::Names for Minted {
    fn task_id(&mut self) -> String {
        HarpNames.task_id()
    }

    fn task_id_for(&mut self, request_id: &str, position: u64) -> String {
        HarpNames.task_id_for(request_id, position)
    }

    fn project_id(&mut self) -> String {
        self.0.clone()
    }
}

/// How many fresh harps a project's naming tries before it gives up (S54).
const PROJECT_HARP_TRIES: usize = 3;

/// Fresh harps a project may be named with, tried in order.
pub fn fresh_project_harps() -> Vec<String> {
    (0..PROJECT_HARP_TRIES).map(|_| project_harp()).collect()
}

/// A newly minted project's harp: two adjectives and a noun.
pub fn project_harp() -> String {
    HarpNames.project_id()
}

/// A newly minted session's harp: two adjectives and a noun.
pub fn session_harp() -> String {
    HarpNames.project_id()
}

/// The session harps a run names a new session with: [`session_harp`], as the
/// run's port.
#[derive(Clone, Copy, Debug, Default)]
pub struct SessionHarpMint;

impl run_ports::SessionHarps for SessionHarpMint {
    fn session_harp(&mut self) -> String {
        session_harp()
    }
}

/// The run id of `incarnation` of `session`: UUIDv5, in the session's
/// namespace, of the incarnation's decimal digits.
pub fn run_id(session: &str, incarnation: u64) -> Result<Uuid, LibError> {
    let namespace = Uuid::parse_str(session).map_err(|e| LibError::BadSession {
        session: session.to_string(),
        detail: e.to_string(),
    })?;
    Ok(Uuid::new_v5(&namespace, incarnation.to_string().as_bytes()))
}

/// Every catalog the binary's diagnostics are rendered from, beside its
/// frontends' own: angzarr's (the kernel's reasons, the store's), the
/// platform's, taskloom's project registry's, and this program's adapters and
/// use cases'.
pub fn catalog_sources() -> Vec<presentation::Source> {
    let mut sources = vec![
        EN_US,
        angzarr_embedded::angzarr_proto::REASONS_EN_US,
        angzarr_embedded::EN_US,
        angzarr_embedded::angzarr_ports::EN_US,
        angzarr_embedded::angzarr_store_sqlite::EN_US,
        file_lock::EN_US,
        file_system::EN_US,
        project_registry::EN_US,
        project_dir::EN_US,
        duration_text::EN_US,
        daemon_api_contract::EN_US,
        daemon_api_client::EN_US,
        daemon_ports::EN_US,
        session_files::EN_US,
    ];
    sources.extend(sessions_application::CATALOGS);
    sources.extend(isolation_application::CATALOGS);
    sources.push(container_application::EN_US);
    sources.push(worktree_git::EN_US);
    sources.extend([
        library_tree::EN_US,
        library_api::EN_US,
        library_station::EN_US,
    ]);
    sources.push(tasks_ports::EN_US);
    sources.extend([scheduler::EN_US, scheduler_loop::EN_US]);
    sources.extend([
        runs::EN_US,
        runs_application::EN_US,
        run_ports::EN_US,
        bearer_token::EN_US,
        agent_feed_port::EN_US,
        station::EN_US,
        site_station::EN_US,
        trust::EN_US,
        run_application::EN_US,
        run_control::EN_US,
        run_launcher::EN_US,
    ]);
    sources.push(container_runtime::EN_US);
    sources.push(isolation_ports::EN_US);
    sources.extend([
        local_serve::EN_US,
        local_tls::EN_US,
        local_record::EN_US,
        local_dial::EN_US,
        local_instance::EN_US,
    ]);
    sources.push(engine_claude::EN_US);
    sources.push(engine_opencode::EN_US);
    sources.extend(library::FAMILY_EN_US);
    sources.extend([
        angzarr_yaml::EN_US,
        library::EN_US,
        library_application::EN_US,
        deps::EN_US,
        deps_application::EN_US,
        deps_files::EN_US,
        auth_application::EN_US,
        forge_github::EN_US,
        remote_git::EN_US,
        content_fs::EN_US,
        config_files::EN_US,
        editor_process::EN_US,
        surface_ports::EN_US,
        setup_application::EN_US,
        cache_files::EN_US,
        reclaim_application::EN_US,
        scope_systemd::EN_US,
        held_projection::EN_US,
        projection_ports::EN_US,
        ctxloom_policies::EN_US,
    ]);
    sources
}

/// A project bound at its root by [`Wiring::bind_project`].
pub struct Bound {
    pub project: ports::Project,
    /// Why the root's stale binding was not released, where taskloom was
    /// absent to release it; the bind happened all the same.
    pub unreleased: Option<coded_diagnostic::Report>,
}

/// The process's home and filesystem, and the environment it was read from.
pub struct Wiring {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    env: Arc<EnvSnapshot>,
    /// The user's own home ([`Wiring::user_home`]).
    user_home: Option<PathBuf>,
    /// The most a client waits for the daemon ([`daemon::WAIT_VARIABLE`]).
    wait: Duration,
}

/// Mode of ctxloom's home: it holds the store, the keys and every session, and
/// is the user's alone.
const HOME_MODE: u32 = 0o700;

/// `home`, where it already is, held to [`HOME_MODE`] whoever made it (a
/// command that only wrote a file in it made it with the umask's mode, and an
/// older install's may be wider), as the daemon holds its own directory.
/// Opening a wiring is a read and makes nothing: a home that is not there is
/// made by the process that writes it (the daemon's spawn makes it 0700), so
/// a read-only command, or a process started with a HOME that is not its own,
/// leaves nothing behind. Best-effort: a home that cannot be changed fails
/// where it is used, with its own error. Windows has no modes.
fn hold_private(fs: &dyn Fs, home: &std::path::Path) {
    if fs.exists(home).unwrap_or(false) {
        let _ = fs.set_permissions(home, Mode::from_bits(HOME_MODE));
    }
}

/// Whether a command that names its project may mint the project's id
/// (owner ruling 2026-11-14): at its resolved root, or never (a dry run's:
/// "dry run should *not* mint"), so a dry run cannot reach the minting
/// branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Minting {
    AtRoot,
    Never,
}

impl Wiring {
    /// The wiring over the environment the process was launched in, read
    /// once by the composition root: its home (CTXLOOM_DATA_DIR, the variable a
    /// run names ctxloom's home by for its engine, whose own HOME is the
    /// session home (owner ruling 112); failing that HOME, or USERPROFILE on
    /// Windows), and the real filesystem over its working directory (with
    /// none when it cannot be read: only what needs it fails).
    pub fn new(env: Arc<EnvSnapshot>) -> Result<Wiring, LibError> {
        let wiring = Wiring::unguarded(env)?;
        wiring.refuse_temp_root_on_real_store()?;
        Ok(wiring)
    }

    /// [`Wiring::new`] without the client's guard against a temporary project
    /// on the real store ([`temp_root`]): for the daemon's own reads on a
    /// client's behalf, which must answer for the project the client was let
    /// to name, never fail silently because the guard fired on the daemon's
    /// side.
    pub fn unguarded(env: Arc<EnvSnapshot>) -> Result<Wiring, LibError> {
        let home = env
            .non_empty(run_ports::DATA_DIR_VARIABLE)
            .map(PathBuf::from)
            .or_else(|| {
                env.home()
                    .map(|home| PathBuf::from(home).join(config_files::APP_DIR_NAME))
            })
            .ok_or_else(|| LibError::NoHome {
                variable: env.flavor().home_var().to_string(),
            })?;
        daemon::refuse_real_home(&env, &home)?;
        let wait = daemon::wait_of(&env)?;
        let wiring = Wiring {
            wait,
            ..Wiring::at(env, home)
        };
        daemon::refuse_ended_test(&wiring.env, &*wiring.fs)?;
        Ok(wiring)
    }

    /// Refused where the project this process acts on is in a temporary
    /// location and the home is the account's real store
    /// ([`temp_root::refuse`]). Only a client's wiring is held to it: the
    /// daemon serves the account and has no project root of its own.
    fn refuse_temp_root_on_real_store(&self) -> Result<(), LibError> {
        let Ok(cwd) = self.env.cwd() else {
            return Ok(());
        };
        let root = self.environment().root.unwrap_or(cwd);
        temp_root::refuse(
            &self.env,
            self.fs.as_ref(),
            os::host().user_home().ok().as_deref(),
            &self.home,
            &root,
        )
    }

    /// The wiring over `env` with ctxloom's home `home`, resolved by the
    /// caller (the user daemon's is the account's, never its HOME).
    pub fn at(env: Arc<EnvSnapshot>, home: PathBuf) -> Wiring {
        let host = os::host();
        let fs = match env.cwd().and_then(|cwd| Os::new(host.clone(), &cwd)) {
            Ok(fs) => fs,
            Err(why) => Os::without_cwd(host, why),
        };
        hold_private(&fs, &home);
        Wiring {
            fs: Arc::new(fs),
            home,
            user_home: env.home().map(PathBuf::from),
            wait: daemon_api_client::backoff::DEFAULT_WAIT,
            env,
        }
    }

    /// The wiring, the user's own home `user_home` in place of the one its
    /// environment names (the user daemon's is the account's: it has no
    /// HOME of its own, M4).
    pub fn with_user_home(self, user_home: Option<PathBuf>) -> Wiring {
        Wiring { user_home, ..self }
    }

    /// The most a client waits for the daemon: what [`daemon::WAIT_VARIABLE`]
    /// says where this wiring was opened by [`Wiring::new`], else five
    /// minutes (the daemon's own wiring, which waits for nothing).
    pub fn daemon_wait(&self) -> Duration {
        self.wait
    }

    pub fn fs(&self) -> Arc<dyn Fs> {
        Arc::clone(&self.fs)
    }

    pub fn home(&self) -> &std::path::Path {
        &self.home
    }

    /// The user's own home: the platform's home variable (`HOME`, and
    /// `USERPROFILE` on Windows, Go's `os.UserHomeDir`), as [`Wiring::new`]
    /// falls back to it; none when unset or empty; the user daemon's is the
    /// account's ([`Wiring::with_user_home`]). The one place her home is
    /// resolved: her login, her claude and opencode settings, and the home a
    /// `session_home: host` engine is given are found under it.
    pub fn user_home(&self) -> Option<PathBuf> {
        self.user_home.clone()
    }

    /// The operating system's name the run's platform rules are keyed by
    /// (`std::env::consts::OS`), as the environment's flavor says: `windows`
    /// for a Windows flavor (so a test can give one on any host), the host's
    /// own name otherwise.
    pub fn os_name(&self) -> &'static str {
        match self.env.flavor() {
            os::Flavor::Windows => run_ports::WINDOWS,
            os::Flavor::Unix => std::env::consts::OS,
        }
    }

    /// The environment the process was launched in.
    pub fn env(&self) -> &Arc<EnvSnapshot> {
        &self.env
    }

    /// Where the process is: the root variable, the working directory, the
    /// home and the temporary root.
    pub fn surroundings(&self) -> Surroundings {
        Surroundings {
            root_env: self.env.utf8(run_ports::ROOT_VARIABLE).map(String::from),
            cwd: self.env.cwd().unwrap_or_else(|_| PathBuf::from(".")),
            home: self.home.clone(),
            user_home: self.user_home.clone(),
            root_pinned: self.env.non_empty(root_flag::PINNED).is_some(),
            temp_root: self.env.temp_dir().to_path_buf(),
        }
    }

    /// The project directory: the one holding the app dir found (the home
    /// where there is no project). A session's directory is not in it:
    /// it is `<home>/projects/<project id>/sessions/<harp>`.
    pub fn project_dir(&self) -> PathBuf {
        let app = self.locate().1;
        // The home library is `<data dir>/library`: the directory that holds
        // the home's app dir is the data directory's own parent, as it was
        // when the app dir was the data directory.
        let held = match app.source {
            ctxloom_ports::Source::Home => self.home.as_path(),
            ctxloom_ports::Source::Project => app.path.as_path(),
        };
        held.parent()
            .map_or_else(|| self.home.clone(), std::path::Path::to_path_buf)
    }

    /// Where `CTXLOOM_ROOT` gave way to the working directory, which is in
    /// another repository (owner ruling 2026-11-29); the command says it on
    /// stderr.
    pub fn root_overridden(&self) -> Option<config_files::RootOverride> {
        config_files::root_overridden(self.fs.as_ref(), &self.surroundings())
    }

    /// The surroundings, and the app dir found in them.
    pub fn locate(&self) -> (Surroundings, AppDir) {
        let around = self.surroundings();
        let app = find_app_dir(self.fs.as_ref(), &around);
        (around, app)
    }

    /// The programs on the process's `PATH`, found through the filesystem.
    pub fn path_search(&self) -> PathSearch {
        PathSearch {
            fs: Arc::clone(&self.fs),
            dirs: self.env.search_path(),
            flavor: self.env.flavor(),
            pathext: self.env.utf8("PATHEXT").map(String::from),
        }
    }

    /// The ctxloom project this process is in (owner ruling 2026-11-13, one
    /// project resolver): the directory holding the nearest `.ctxloom` above
    /// the working directory, or the one `CTXLOOM_ROOT` names, as every
    /// library read finds it ([`Wiring::locate`]). None where there is none
    /// but ctxloom's own home's.
    pub fn ctxloom_project(&self) -> Option<PathBuf> {
        let (_, app) = self.locate();
        if !matches!(app.source, ctxloom_ports::Source::Project) {
            return None;
        }
        let at = app.path.parent()?.to_path_buf();
        (at != self.home).then_some(at)
    }

    /// [`Wiring::ctxloom_project`], where its `.ctxloom` directory is on disk.
    /// A `--root` or `CTXLOOM_ROOT` that names a directory with none is a
    /// project to be made, and only `init` makes it: a read or a failed run
    /// names, registers and writes nothing there.
    pub fn made_project(&self) -> Option<PathBuf> {
        let root = self.ctxloom_project()?;
        self.fs
            .metadata(&root.join(config_files::APP_DIR_NAME))
            .is_ok_and(|meta| meta.kind == file_system::Kind::Dir)
            .then_some(root)
    }

    /// Refused where there is no project root to work in (a run's need):
    /// no `CTXLOOM_ROOT` or `--root`, no `.ctxloom` of a project found by
    /// the walk, and no git root above the working directory. The user's
    /// home, and the daemon root, are never taken for one.
    pub fn require_project_root(&self) -> Result<(), LibError> {
        let cwd = self.env.cwd().unwrap_or_else(|_| PathBuf::from("."));
        let named = self.env.non_empty(run_ports::ROOT_VARIABLE).is_some();
        if named
            || self.ctxloom_project().is_some()
            || config_files::git_root_above(self.fs.as_ref(), &cwd)
        {
            return Ok(());
        }
        Err(LibError::ProjectRootNeeded {
            cwd: cwd.display().to_string(),
        })
    }

    /// The registry's environment, the ONE project resolution every command
    /// shares (owner ruling 2026-11-13): runs, sessions and library reads
    /// belong to the project `CTXLOOM_ROOT` names, else to the nearest
    /// `.ctxloom` up ([`Wiring::ctxloom_project`]); only where there is
    /// neither is the root the registry's own (the git top, else the working
    /// directory). The home, and the project id the process was given.
    pub fn environment(&self) -> Environment {
        // An inherited `CTXLOOM_ROOT` that gave way to the working
        // directory's repository ([`Wiring::root_overridden`]) names no
        // project here: the one the command acts on is the one the notice
        // names.
        let given_way = self.root_overridden().is_some();
        Environment {
            home: self.user_home.clone(),
            data_dir: Some(self.home.clone()),
            root: self
                .env
                .non_empty(run_ports::ROOT_VARIABLE)
                .filter(|_| !given_way)
                .map(PathBuf::from)
                .or_else(|| self.ctxloom_project()),
            project_id: self
                .env
                .non_empty("CTXLOOM_PROJECT_ID")
                .and_then(|v| v.to_str().map(String::from)),
        }
    }

    /// The project this process is in, its identity READ, never minted. None
    /// where no project is bound and none is there to name (no `.ctxloom` but
    /// the home's, no `CTXLOOM_ROOT`); `ctxloom-compose-project-unnamed` where
    /// a ctxloom project is there and nothing has named it yet, which the
    /// session clients read as a project where nothing is recorded and a dry
    /// run's names refuse (a dry run never mints, owner 2026-11-14). A
    /// command that must name its project mints instead
    /// ([`Wiring::naming_registration`]).
    pub fn project(&self) -> Result<Option<ports::Project>, LibError> {
        use ports::ProjectIdentity as _;
        let mut identity = registry(Arc::clone(&self.fs), self.environment(), HarpNames);
        match identity.for_read(None).map_err(LibError::Project)? {
            Some(project) => Ok(Some(project)),
            None => match self.ctxloom_project() {
                Some(root) => Err(LibError::ProjectUnnamed {
                    root: root.display().to_string(),
                }),
                None => Ok(None),
            },
        }
    }

    /// The project this process is in, its identity minted at its resolved
    /// root (the nearest `.ctxloom`'s, never a subfolder) when none is bound
    /// yet: a run's, a bare `init`'s, and a command's that must name its
    /// project (owner ruling 2026-11-14).
    /// The project the daemon named `project_id` for a first init (step 10c
    /// U6) bound at its root: taskloom's registry mints it as that id (its
    /// index and its marker), as a first naming would have minted one.
    ///
    /// A root the home's index binds to ANOTHER project (a repository deleted
    /// and made again at its place: its `.ctxloom` is gone, so nothing else
    /// names the old project) is re-bound to `project_id`: the old binding
    /// is taken out first (owner ruling 2026-11-19, `rebind`), by taskloom;
    /// where taskloom is absent the bind still happens and the binding it
    /// could not release is [`Bound::unreleased`].
    pub fn bind_project(&self, project_id: &str) -> Result<Bound, LibError> {
        use ports::ProjectIdentity as _;
        let mut unreleased = None;
        if !project_id.is_empty() {
            let identity = registry(Arc::clone(&self.fs), self.environment(), HarpNames);
            let root = identity
                .identity_root()
                .map_err(|e| LibError::Project(coded_diagnostic::Report::of(&e)))?;
            let taskloom = taskloom_cli_client::TaskloomCli::new(Arc::clone(&self.env), project_id);
            unreleased =
                rebind::release_stale(&taskloom, &root, project_id).map_err(LibError::Project)?;
        }
        let project = registry(
            Arc::clone(&self.fs),
            self.environment(),
            Minted(project_id.to_string()),
        )
        .for_write(None)
        .map_err(LibError::Project)?;
        Ok(Bound {
            project,
            unreleased,
        })
    }

    /// The project of this checkout re-minted (ruling K4): a new harp is
    /// minted and written into the committed marker for the user to commit,
    /// the registry's binding of the old one is released, and the checkout is
    /// a new project that starts empty. The old project's history stays under
    /// the old harp, and every other checkout carrying the old marker keeps
    /// it: this is how a fork stops sharing its origin's project.
    pub fn remint_project(&self) -> Result<ports::Project, LibError> {
        use ports::{Change, ProjectAdmin as _, ProjectIdentity as _};
        let mut admin = registry(Arc::clone(&self.fs), self.environment(), HarpNames);
        let seen = admin.survey(None).map_err(LibError::Project)?;
        let mut names = HarpNames;
        let held = |id: &str| {
            seen.databases.iter().any(|db| db == id) || seen.entries_of(id).next().is_some()
        };
        let id = (0..project_registry::MINT_ATTEMPTS)
            .map(|_| names.project_id())
            .find(|id| !held(id))
            .ok_or_else(|| {
                LibError::Project(coded_diagnostic::Report::of(
                    &project_registry::RegistryError::Exhausted {
                        attempts: project_registry::MINT_ATTEMPTS,
                    },
                ))
            })?;
        let mut changes = Vec::new();
        if let Some((old, _)) = &seen.resolved {
            changes.push(Change::Unregister {
                id: old.clone(),
                path: seen.root.clone(),
            });
        }
        changes.push(Change::Register {
            id: id.clone(),
            path: seen.work_root.clone(),
        });
        changes.push(Change::WriteMarker {
            root: seen.work_root.clone(),
            id,
        });
        admin.apply(&seen, &changes).map_err(LibError::Project)?;
        registry(Arc::clone(&self.fs), self.environment(), HarpNames)
            .for_write(None)
            .map_err(LibError::Project)
    }

    pub fn mint_project(&self) -> Result<ports::Project, LibError> {
        use ports::ProjectIdentity as _;
        registry(Arc::clone(&self.fs), self.environment(), HarpNames)
            .for_write(None)
            .map_err(LibError::Project)
    }

    /// What this process registers with the daemon (owner, 2026-11-12,
    /// project registration): its project's id (taskloom's identity, so a
    /// worktree is its primary checkout's), its root, the repository's
    /// common dir and root commit (worktree-git's, empty outside git), and
    /// its working directory. The project is [`Wiring::project`]'s: read,
    /// never minted, so `None` where none is bound and there is no ctxloom
    /// project, and `ctxloom-compose-project-unnamed` where a ctxloom project
    /// is there that nothing has named.
    pub fn registration(
        &self,
    ) -> Result<Option<daemon_proto::v1::ResolveProjectRequest>, LibError> {
        Ok(self.project()?.map(|project| self.registering(project)))
    }

    /// The registration of a command that must NAME its project (owner
    /// ruling 2026-11-14, revised by ruling K4: the marker is committed, so a
    /// clone has it and only a project never named has none):
    /// [`Wiring::registration`]'s, but a ctxloom project nothing has named
    /// has its id minted at its resolved root first, written for the user to
    /// commit ([`Wiring::mint_project`]).
    pub fn naming_registration(
        &self,
    ) -> Result<Option<daemon_proto::v1::ResolveProjectRequest>, LibError> {
        match self.registration() {
            Err(LibError::ProjectUnnamed { .. }) => {
                Ok(Some(self.registering(self.mint_project()?)))
            }
            read => read,
        }
    }

    /// What a library or deps json answer registers, to name its resources
    /// (OD-40), only inside a ctxloom project: where there is none but the
    /// home's the parent is `users/me`, no daemon is asked and nothing is
    /// written (OQ-3). A subdirectory names the project its root names
    /// (OQ-2). `minting` says whether a project nothing has named gets its
    /// id (at its root, [`Wiring::naming_registration`]) or is refused
    /// (`Minting::Never`, a dry run's: owner, "dry run should *not* mint").
    pub fn library_registration(
        &self,
        minting: Minting,
    ) -> Result<Option<daemon_proto::v1::ResolveProjectRequest>, LibError> {
        if self.ctxloom_project().is_none() {
            return Ok(None);
        }
        match minting {
            Minting::AtRoot => self.naming_registration(),
            Minting::Never => self.registration(),
        }
    }

    /// [`Wiring::library_registration`] for a read: where a root is named and
    /// holds no `.ctxloom` ([`Wiring::made_project`]) there is no project to
    /// name, so none is registered or marked and the read is asked outside
    /// one. A write that needs the project names it
    /// ([`Wiring::library_registration`]); a read never makes one.
    pub fn read_registration(
        &self,
    ) -> Result<Option<daemon_proto::v1::ResolveProjectRequest>, LibError> {
        match self.made_project() {
            Some(_) => self.library_registration(Minting::AtRoot),
            None => Ok(None),
        }
    }

    /// The registration of `project`, found from this process.
    fn registering(&self, project: ports::Project) -> daemon_proto::v1::ResolveProjectRequest {
        let root = project
            .root
            .unwrap_or_else(|| self.project_dir().display().to_string());
        let vcs = oneshot::identity_git(self).vcs_identity(std::path::Path::new(&root));
        daemon_proto::v1::ResolveProjectRequest {
            name: String::new(),
            project_id: project.id,
            root,
            git_common_dir: vcs.git_common_dir,
            root_commit: vcs.root_commit,
            // Its client's, filled as every request's is.
            caller: None,
        }
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "fixtures.test.rs"]
pub mod fixtures;

/// What the readers of the home library ask first, where the library they read is the home's (no
/// project): that the home is migrated. A project's library has no layout to be refused.
#[must_use]
pub fn home_layout_guard(wiring: &Wiring) -> Option<ctxloom_ports::LayoutGuard> {
    let (_, app) = wiring.locate();
    if app.source != ctxloom_ports::Source::Home {
        return None;
    }
    let (fs, home) = (wiring.fs(), wiring.home().to_path_buf());
    Some(Arc::new(move || {
        config_files::refuse_old_layout(fs.as_ref(), &home)
    }))
}

/// [`home_layout_guard`] for the files of the dependency use cases, whose failures are reports.
#[must_use]
pub fn home_deps_guard(wiring: &Wiring) -> Option<deps_files::LayoutGuard> {
    let guard = home_layout_guard(wiring)?;
    Some(Arc::new(move || {
        guard().map_err(|refused| coded_diagnostic::Report::of(refused.as_ref()))
    }))
}
