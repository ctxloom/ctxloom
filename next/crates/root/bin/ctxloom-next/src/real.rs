//! What the daemon's parts are on this machine: the settings and roles from the files of the data directory, the places, the
//! runner as a process, the worktrees by git, and the ending of processes. Each fills a port of `daemon-app`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::Diagnostic;
use daemon_app::ports::{Admitted, Config, CouldNotStart, Exited, Layout, Outside, Runners, Times};
use engine_claude::{Processes, CHILD_CREDENTIAL_ENV};
use file_system::Fs;
use process_env::EnvSnapshot;
use scope_systemd::settings::Settings as ScopeSettings;
use tree_ports::WorkerTrees;
use worker_config::{admit_role, read_settings, ConfigError};
use worker_host::{FileLocks, HostEnding, Places, RunnerSpawner};
use worker_ports::{Refusal, RunId, Setting, WorkerName};

use crate::claude_mode::claude_mode;
use crate::library::{Found, Libraries, Standing};
use crate::scope::SystemdScope;
use crate::seams::Seams;

/// How long a git command may take.
const GIT_LIMIT: Duration = Duration::from_secs(30);

/// ctxloom's own first wait before a new start; the longest is the setting's.
const FIRST_WAIT: Duration = Duration::from_secs(5);

/// The settings and the roles, as `config.json` and `roles/` of the data directory say them.
pub struct FileConfig {
    fs: Arc<dyn Fs>,
    data: PathBuf,
    libraries: Option<Libraries>,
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
        }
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

    /// The text of the role's guidance files, in the order the role gives them; a path that is not absolute is the data directory's.
    fn guidance(&self, role: &str, files: &[PathBuf]) -> Result<String, Refusal> {
        Ok(self.guidance_parts(role, files)?.join("\n\n"))
    }

    /// What each of the role's guidance files says, one item for each, as the role names them now. [inferred] An item is a file.
    /// For a role of the library (`agents:`), one item for each fragment, each in a block with its name, read afresh: see
    /// [`Libraries::items`]; `kept` is what the agent was given before.
    pub fn guidance_items(
        &self,
        role: &str,
        folder: &std::path::Path,
        kept: &std::collections::BTreeMap<String, String>,
    ) -> Option<Vec<loadout::Block>> {
        let settings = self.settings().ok()?;
        match admit_role(self.fs.as_ref(), &self.data, role, &settings, claude_mode) {
            Ok(admitted) => Some(
                self.guidance_parts(role, &admitted.file.guidance)
                    .ok()?
                    .into_iter()
                    .map(|text| loadout::Block {
                        name: String::new(),
                        reference: String::new(),
                        block: text,
                    })
                    .collect(),
            ),
            Err(Refusal::NoSuchRole { .. }) => self.libraries.as_ref()?.items(role, folder, kept),
            Err(_) => None,
        }
    }

    fn guidance_parts(&self, role: &str, files: &[PathBuf]) -> Result<Vec<String>, Refusal> {
        let mut parts = Vec::new();
        for file in files {
            let path = self.data.join(file);
            let text = self
                .fs
                .read_to_string(&path)
                .map_err(|e| Refusal::RoleInvalid {
                    role: role.to_owned(),
                    file: path.display().to_string(),
                    key: "guidance".to_owned(),
                    allowed: vec!["a file that can be read".to_owned()],
                    problem: format!("worker-config-unreadable: {e}"),
                })?;
            parts.push(text);
        }
        Ok(parts)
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
            turn_wait: settings.upgrade_turn_wait,
            allow_prompts_off_on_host: settings.allow_prompts_off_on_host,
        })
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
        self.admit_in(role, folder, false)
    }

    fn admit_degraded(
        &self,
        role: &str,
        folder: &std::path::Path,
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        self.admit_in(role, folder, degraded)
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
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        let settings = self.settings()?;
        // A role file of the data directory counts before a role of the library, as it did before the library was read.
        match admit_role(self.fs.as_ref(), &self.data, role, &settings, claude_mode) {
            Ok(admitted) => Ok(Admitted {
                guidance: self.guidance(role, &admitted.file.guidance)?,
                role: admitted.file.role,
                prompts_off: admitted.prompts_off,
                fragments: Vec::new(),
                items: Vec::new(),
                library_home: String::new(),
                trusted: false,
                notes: Vec::new(),
            }),
            Err(Refusal::NoSuchRole { role, mut roles }) => {
                let Some(libraries) = &self.libraries else {
                    return Err(Refusal::NoSuchRole { role, roles });
                };
                match libraries.admit(
                    &role,
                    folder,
                    &Standing {
                        allow_prompts_off: settings.allow_prompts_off_on_host,
                        home: &settings.library_dir,
                        trusted: &settings.trusted,
                        allowed_guards: &settings.allow_lost_guards_for,
                    },
                    degraded,
                )? {
                    Found::Yes(admitted) => Ok(*admitted),
                    Found::No { roles: library } => {
                        // Both kinds are named, so that the person sees where the role could have been.
                        roles.extend(library);
                        roles.sort();
                        roles.dedup();
                        Err(Refusal::NoSuchRole { role, roles })
                    }
                }
            }
            Err(other) => Err(other),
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

/// A runner is `ctxloom-next runner WORKER RUN` in a process of its own. The login of a child comes from the daemon's own environment,
/// by the names that Claude's adapter allows (`CHILD_CREDENTIAL_ENV`), and goes into the runner's environment and nowhere else:
/// no event, no message on the bus, no log line and no argument holds one.
pub struct RealRunners {
    spawner: RunnerSpawner,
}

/// The names of the variables a runner is given besides what finds a program and a home.
pub fn credential_names() -> &'static [&'static str] {
    CHILD_CREDENTIAL_ENV
}

impl RealRunners {
    pub fn new(places: Places, fs: Arc<dyn Fs>, program: PathBuf, env: EnvSnapshot) -> RealRunners {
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
        RealRunners { spawner }
    }
}

impl Runners for RealRunners {
    fn start(&self, worker: &WorkerName, run: &RunId) -> Result<Exited, CouldNotStart> {
        let spawned = self
            .spawner
            .spawn(worker, run)
            .map_err(|e| CouldNotStart { why: e.to_string() })?;
        // The process is this one's child until it exits: a thread of the host waits for it, and this task waits for the thread.
        let waiting = tokio::task::spawn_blocking(move || {
            let _ = spawned.wait();
        });
        Ok(Box::pin(async move {
            let _ = waiting.await;
        }))
    }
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

/// The daemon's log: its own standard error, which the supervisor keeps in a file. One line for a failure, with its code and never
/// the contents of a message.
pub struct StderrLog;

impl daemon_app::ports::Log for StderrLog {
    fn line(&self, text: &str) {
        eprintln!("daemon: {text}");
    }
}

/// Everything the daemon acts on outside, on this machine.
pub fn outside(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    env: &EnvSnapshot,
) -> Result<Outside, crate::error::Failure> {
    let program = std::env::current_exe().map_err(|e| {
        crate::error::boxed(crate::error::NextError::ThisProgram {
            ext_err_txt: e.to_string(),
        })
    })?;
    // Git runs with a cleaned environment: the daemon's own may hold logins, and the repository's configuration can name programs.
    let git = git_cli::Runner::new(
        "git",
        GIT_LIMIT,
        Arc::new(worker_tree::clean_environment(env)),
    );
    let trees: Arc<dyn WorkerTrees + Send + Sync> =
        Arc::new(worker_tree::GitWorkerTrees::new(git, Arc::clone(fs)));
    Ok(Outside {
        clock: Arc::clone(&seams.clock),
        moments: Arc::clone(&seams.moments),
        locks: Arc::new(
            FileLocks::new(places.clone(), Arc::clone(fs)).with_moments(Arc::clone(&seams.moments)),
        ),
        runners: Arc::new(RealRunners::new(
            places.clone(),
            Arc::clone(fs),
            program,
            copy_of(env),
        )),
        trees,
        config: Arc::new(
            FileConfig::new(Arc::clone(fs), places.root().to_owned())
                .with_libraries(libraries_of(fs, env, "")),
        ),
        layout: Arc::new(RealLayout(places.clone(), Arc::clone(fs))),
        log: Arc::new(StderrLog),
        names: seams.names(),
        ending: seams.ending(Arc::new(HostEnding::with_moments(
            Arc::clone(fs),
            Arc::clone(&seams.moments),
        ))),
        running: Arc::new(Processes::new(Arc::clone(fs))),
        model: Arc::new(crate::claude_model::ClaudeModel::new(
            Arc::clone(fs),
            copy_of(env),
        )),
        records: {
            let places = places.clone();
            Arc::new(run_records::FileRunRecords::new(Box::new(
                move |worker, run| places.run_store(worker, run).ok(),
            )))
        },
    })
}

#[cfg(test)]
#[path = "real.test.rs"]
mod tests;

/// Where today's libraries are: the home layer is the directory of today's program. The daemon reads it from the setting
/// `library.dir`, else `~/.ctxloom` of the account it runs as, and records the place on the opening of every worker; a runner is
/// given that place as `handed` and reads the same one, whatever its own home is (a worker's own home, a cleaned environment).
/// `handed` empty (a worker opened before it was recorded): the home of this process. `CTXLOOM_DATA_DIR` is not read, for the two
/// programs mean two directories by it. [inferred]
pub fn libraries_of(fs: &Arc<dyn Fs>, env: &EnvSnapshot, handed: &str) -> Libraries {
    let user_home = env.var("HOME").map(PathBuf::from);
    let home = match handed.is_empty() {
        false => PathBuf::from(handed),
        true => user_home
            .clone()
            .unwrap_or_else(|| PathBuf::from("/nonexistent"))
            .join(".ctxloom"),
    };
    Libraries::new(
        Arc::clone(fs),
        home,
        user_home,
        env.temp_dir().to_path_buf(),
    )
}
