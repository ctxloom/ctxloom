//! What the daemon's parts are on this machine: the settings and roles from the files of the data directory, the places, the
//! runner as a process, the worktrees by git, and the ending of processes. Each fills a port of `daemon-app`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::Diagnostic;
use file_system::Fs;
use process_env::EnvSnapshot;
use scope_systemd::settings::Settings as ScopeSettings;
use tree_ports::WorkerTrees;
use worker_config::{read_settings, ConfigError};
use worker_host::{Places, RunnerSpawner};
use worker_ports::outside::{Admitted, Config, Layout, Outside, Times};
use worker_ports::{Refusal, Setting, WorkerName};

use crate::companions::Asked;
use crate::library::{Found, Libraries, Standing};
use crate::scope::SystemdScope;
use crate::seams::Seams;

/// How long a git command may take.
const GIT_LIMIT: Duration = Duration::from_secs(30);

/// ctxloom's own first wait before a new start; the longest is the setting's.
const FIRST_WAIT: Duration = Duration::from_secs(5);

/// The settings, as `config.json` of the data directory says them, and the roles, as the `agents:` of the library say them.
pub struct FileConfig {
    fs: Arc<dyn Fs>,
    data: PathBuf,
    libraries: Option<Libraries>,
    /// What the companions of this run brought, asked once by its runner; nothing in the daemon, which asks none.
    asked: Arc<Asked>,
}

fn refused(e: &ConfigError) -> Refusal {
    let (file, key, allowed) = e.parts();
    Refusal::ConfigInvalid {
        file: file.to_owned(),
        key: key.to_owned(),
        allowed,
        problem: e.code().to_owned(),
    }
}

impl FileConfig {
    pub fn new(fs: Arc<dyn Fs>, data: PathBuf) -> FileConfig {
        FileConfig {
            fs,
            data,
            libraries: None,
            asked: Arc::new(Asked::default()),
        }
    }

    /// The settings of the data directory, as the program reads them.
    pub(crate) fn settings_read(&self) -> Result<worker_config::Settings, Refusal> {
        self.settings()
    }

    /// This, also reading the roles of a folder's library (`agents:` of today's program).
    #[must_use]
    pub fn with_libraries(mut self, libraries: Libraries) -> FileConfig {
        self.libraries = Some(libraries);
        self
    }

    fn settings(&self) -> Result<worker_config::Settings, Refusal> {
        read_settings(self.fs.as_ref(), &self.data).map_err(|e| refused(&e))
    }

    /// What the role gives as guidance now, each fragment in a block with its name, read afresh from the library of the folder, and which
    /// of the names that the run `held` are out of it: see [`Libraries::guidance_reading`]. `None` where the role or the library cannot be
    /// read now.
    pub fn guidance_reading(
        &self,
        role: &str,
        folder: &std::path::Path,
        held: &std::collections::BTreeSet<String>,
    ) -> Option<crate::library::GuidanceReading> {
        let settings = self.settings().ok()?;
        self.libraries.as_ref()?.guidance_reading(
            role,
            folder,
            held,
            (&self.asked, settings.leave_out_for(role)),
        )
    }
}

impl Config for FileConfig {
    fn times(&self) -> Result<Times, Refusal> {
        let settings = self.settings()?;
        Ok(Times {
            first_wait: FIRST_WAIT.min(settings.child_longest_wait),
            longest_wait: settings.child_longest_wait,
            give_up_after: settings.child_give_up_after,
            stop_wait: settings.stop_wait,
            ask_wait: settings.ask_wait,
            runner_wait: settings.runner_connect_wait,
            allow_prompts_off_on_host: settings.allow_prompts_off_on_host,
        })
    }

    fn prompts_off(&self, settings: Option<&str>) -> bool {
        crate::programs::chosen().prompts_off(settings)
    }

    fn listing(&self) -> Result<Vec<Setting>, Refusal> {
        self.settings().map(|s| s.listing())
    }

    /// The settings that cannot be read leave ctxloom's own choice, and a close then keeps anything that is ignored: her setting may
    /// have kept more than the default does, and a close does not fail for it.
    fn ignored_rule(&self) -> tree_ports::IgnoredRule {
        self.settings().map_or_else(
            |_| tree_ports::IgnoredRule {
                settings_unreadable: true,
                ..tree_ports::IgnoredRule::default()
            },
            |s| s.ignored_rule(),
        )
    }

    fn admit(&self, role: &str, folder: &std::path::Path) -> Result<Admitted, Refusal> {
        self.admit_in(role, folder, None, false)
    }

    fn admit_degraded(
        &self,
        role: &str,
        folder: &std::path::Path,
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        self.admit_in(role, folder, None, degraded)
    }

    fn admit_working(
        &self,
        role: &str,
        folder: &std::path::Path,
        working: &std::path::Path,
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        self.admit_in(role, folder, Some(working), degraded)
    }
}

impl FileConfig {
    /// A role of the library as a start admits it, with what only refuses a start put aside (a role with its prompts off that the setting
    /// does not allow, a profile that cannot be put together as it is written): what a command that shows a role a start would refuse
    /// shows of it. `None` where the library does not have the role, or cannot be read.
    pub fn admit_lenient(&self, role: &str, folder: &std::path::Path) -> Option<Admitted> {
        let settings = self.settings().ok()?;
        let standing = Standing {
            allow_prompts_off: true,
            home: &settings.library_dir,
            trusted: &settings.trusted,
            allowed_guards: &settings.allow_lost_guards_for,
            working: None,
            leave_out: settings.leave_out_for(role),
        };
        match self
            .libraries
            .as_ref()?
            .admit(role, folder, &standing, true)
        {
            Ok(Found::Yes(admitted)) => Some(*admitted),
            _ => None,
        }
    }

    fn admit_in(
        &self,
        role: &str,
        folder: &std::path::Path,
        working: Option<&std::path::Path>,
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        let settings = self.settings()?;
        // A role is an entry of `agents:` of the library of the folder, or of the person's own library. Nothing else is a role.
        let Some(libraries) = &self.libraries else {
            return Err(Refusal::NoSuchRole {
                role: role.to_owned(),
                roles: Vec::new(),
            });
        };
        match libraries.admit(
            role,
            folder,
            &Standing {
                allow_prompts_off: settings.allow_prompts_off_on_host,
                home: &settings.library_dir,
                trusted: &settings.trusted,
                allowed_guards: &settings.allow_lost_guards_for,
                working,
                leave_out: settings.leave_out_for(role),
            },
            degraded,
        )? {
            Found::Yes(admitted) => Ok(*admitted),
            Found::No { roles } => Err(Refusal::NoSuchRole {
                role: role.to_owned(),
                roles,
            }),
        }
    }
}

/// Where things lie.
pub struct RealLayout(pub Places, pub Arc<dyn Fs>);

impl Layout for RealLayout {
    fn trees_dir(&self) -> PathBuf {
        self.0.trees_dir()
    }

    fn worker_home(&self, worker: &WorkerName) -> PathBuf {
        self.0
            .worker_home(worker)
            .unwrap_or_else(|_| self.0.workers_dir().join("unnamed"))
    }

    fn tree_folders(&self) -> Vec<String> {
        self.1
            .read_dir(&self.0.trees_dir())
            .map(|entries| {
                entries
                    .into_iter()
                    .filter(|e| e.kind == file_system::Kind::Dir)
                    .filter_map(|e| e.name.to_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// The names of the variables a runner is given besides what finds a program and a home.
pub fn credential_names() -> &'static [&'static str] {
    crate::programs::chosen().credential_names()
}

/// What starts `ctxloom-next` as a runner beside the daemon: in a scope of its own where one answers, with the login by the names that
/// the program's adapter allows (in the runner's environment and nowhere else).
pub fn runner_spawner(
    places: Places,
    fs: Arc<dyn Fs>,
    program: PathBuf,
    env: EnvSnapshot,
) -> RunnerSpawner {
    let placement = SystemdScope::new(Arc::clone(&fs), copy_of(&env), ScopeSettings::default());
    let mut spawner = RunnerSpawner::new(places, fs, program, Arc::new(placement), env);
    for name in credential_names() {
        spawner = spawner.pass(name);
    }
    // A runner of a test home runs on the home's clock and moments, as the daemon does: the variable that names the home is passed.
    #[cfg(feature = "test-support")]
    {
        spawner = spawner.pass(worker_test_support::TEST_HOME_VARIABLE);
    }
    spawner
}

/// The same snapshot again: the daemon's parts each keep one, and the type has no clone.
pub fn copy_of(env: &EnvSnapshot) -> EnvSnapshot {
    EnvSnapshot::from_parts(
        env.flavor(),
        env.cwd(),
        env.temp_dir().to_owned(),
        env.vars().map(|(k, v)| (k.to_owned(), v.to_owned())),
    )
}

/// Git, and the worktrees over it. Git runs with a cleaned environment: the process's own may hold logins, and the repository's
/// configuration can name programs.
pub fn git_and_trees(
    fs: &Arc<dyn Fs>,
    env: &EnvSnapshot,
) -> (git_cli::Runner, Arc<dyn WorkerTrees + Send + Sync>) {
    let git = git_cli::Runner::new(
        "git",
        GIT_LIMIT,
        Arc::new(worker_tree::clean_environment(env)),
    );
    let trees: Arc<dyn WorkerTrees + Send + Sync> = Arc::new(worker_tree::GitWorkerTrees::new(
        git.clone(),
        Arc::clone(fs),
    ));
    (git, trees)
}

/// Everything the daemon acts on outside, on this machine.
pub fn outside(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    env: &EnvSnapshot,
) -> Result<Outside, crate::error::Failure> {
    let (_, trees) = git_and_trees(fs, env);
    Ok(Outside {
        clock: Arc::clone(&seams.clock),
        moments: Arc::clone(&seams.moments),
        trees,
        config: Arc::new(
            FileConfig::new(Arc::clone(fs), places.root().to_owned())
                .with_libraries(libraries_of(fs, env, "")),
        ),
        layout: Arc::new(RealLayout(places.clone(), Arc::clone(fs))),
        names: seams.names(),
    })
}

#[cfg(test)]
#[path = "real.test.rs"]
mod tests;

/// Where today's libraries are: the home layer is the directory of today's program. The daemon reads it from the setting
/// `library.dir`, else `~/.ctxloom` of the account it runs as, and records the place on the opening of every worker; a runner is
/// given that place as `handed` and reads the same one, whatever its own home is (a worker's own home, a cleaned environment).
/// `handed` empty (a worker opened before it was recorded): the home of this process. `CTXLOOM_DATA_DIR` is today's ctxloom's and is read by
/// no part of this program. [inferred]
pub fn libraries_of(fs: &Arc<dyn Fs>, env: &EnvSnapshot, handed: &str) -> Libraries {
    let (home, user_home, temp) = library_places(env, handed);
    Libraries::new(Arc::clone(fs), home, user_home, temp)
}

/// Where [`libraries_of`] looks: the user's home layer, the user's home, and the temporary directory. Plain paths, which a part that
/// makes its libraries again and again (a launch) can keep without keeping the environment.
pub fn library_places(env: &EnvSnapshot, handed: &str) -> (PathBuf, Option<PathBuf>, PathBuf) {
    library_places_of(env.var("HOME").map(PathBuf::from), env.temp_dir(), handed)
}

/// As [`library_places`], from the two things of the environment that it reads.
pub fn library_places_of(
    user_home: Option<PathBuf>,
    temp: &std::path::Path,
    handed: &str,
) -> (PathBuf, Option<PathBuf>, PathBuf) {
    let home = match handed.is_empty() {
        false => PathBuf::from(handed),
        true => user_home
            .clone()
            .unwrap_or_else(|| PathBuf::from("/nonexistent"))
            .join(".ctxloom"),
    };
    (home, user_home, temp.to_path_buf())
}
