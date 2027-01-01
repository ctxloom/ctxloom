//! What the runner of a one-off request makes of a launch that says its agent runs in a container: the box's start, from what the launch
//! holds (the image, the project) and what this process has (the command's environment, the data directory, the companions that are
//! registered). Nothing is made here but the description: the worktree, the way out and the box are made when the agent is launched.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;
use words_v2::domain::Launch;
use worker_host::Places;
use worker_ports::outside::Config as _;
use worker_ports::WorkerName;

use crate::container::{BoxStart, Started};

/// Where a start in a container is made from: this process's files and places.
pub(super) struct Whereabouts {
    pub fs: Arc<dyn Fs>,
    pub places: Places,
    pub env: EnvSnapshot,
    pub at: crate::asked::Where,
    /// The name the session has among the files of workers: a one-off request has no worker, and its tree and home are named by it.
    pub worker: WorkerName,
    /// The agent's home on this machine.
    pub home: Option<PathBuf>,
    /// A test's own agent, and what it needs mounted (the test home is writable).
    pub stand_in: Option<crate::container::StandIn>,
    /// The moments of the start, which a test kills the command at.
    pub moments: Arc<dyn worker_ports::Moments>,
    /// The run's record, which the proxy's log lies beside.
    pub record: PathBuf,
}

/// A start that cannot be described: it fails when the agent is launched, with its words, so that the start does not happen.
struct Cannot(String);

impl BoxStart for Cannot {
    fn program(&self, command: &engine_ports::TurnCommand) -> String {
        command.program.clone()
    }

    fn start(&self, _: &engine_ports::TurnCommand) -> Result<Started, String> {
        Err(self.0.clone())
    }

    fn end(&self) -> Vec<String> {
        Vec::new()
    }
}

/// What each companion asked for inside a container, with who registered it, in the order of the registrations.
fn asks_of(
    registered: &[crate::companions::Registered],
    asked: &crate::companions::Asked,
) -> Vec<crate::container::asks::CompanionAsk> {
    registered
        .iter()
        .filter_map(|r| {
            let (_, container) = asked.containers.iter().find(|(name, _)| *name == r.name)?;
            Some(crate::container::asks::CompanionAsk {
                name: r.name.clone(),
                by: r.by,
                directories: container
                    .directories
                    .iter()
                    .map(|d| crate::container::asks::Asked {
                        path: d.path.clone(),
                        writable: d.writable,
                    })
                    .collect(),
                variables: container
                    .variables
                    .iter()
                    .map(|(n, v)| (n.clone(), v.clone()))
                    .collect(),
            })
        })
        .collect()
}

/// The file that `name` is, on `path` (a list of directories) as `fs` sees it.
fn found(fs: &dyn Fs, path: &str, name: &str) -> Option<PathBuf> {
    path.split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .find_map(|p| {
            fs.canonicalize(&p)
                .ok()
                .filter(|real| fs.exists(real).unwrap_or(false))
        })
}

impl Whereabouts {
    pub(super) fn start_for(&self, launch: &Launch) -> Arc<dyn BoxStart> {
        match self.describe(launch) {
            Ok(start) => start,
            Err(why) => Arc::new(Cannot(why)),
        }
    }

    fn describe(&self, launch: &Launch) -> Result<Arc<dyn BoxStart>, String> {
        let project = PathBuf::from(&launch.opening.project);
        let containers =
            crate::container::containers_of((&self.fs, &self.places, &self.env), project.clone())
                .map_err(|e| crate::messages::say(&*e))?;
        let chosen =
            container_rules::choose(&containers.runtimes.installed()).map_err(|e| e.to_string())?;
        if chosen != container_ports::Runtime::Podman {
            return Err(format!(
                "an agent in a container runs on podman, and the runtime here is {}",
                chosen.name()
            ));
        }
        let runtime = containers.runtimes.open(chosen);
        let (git, trees) = crate::real::git_and_trees(&self.fs, &self.env);
        let rule =
            crate::real::FileConfig::new(Arc::clone(&self.fs), self.places.root().to_owned())
                .ignored_rule();
        let site = tree_ports::WorkerSite {
            worker: self.worker.to_string(),
            orchestrator_dir: project.clone(),
            trees_dir: self.places.trees_dir(),
        };
        let home = match &self.home {
            Some(home) => home.clone(),
            None => self
                .places
                .worker_home(&self.worker)
                .map_err(|e| e.to_string())?,
        };
        // Her own settings, and nobody else's: what the memory of the box is and what companions she leaves out.
        let settings =
            crate::real::FileConfig::new(Arc::clone(&self.fs), self.places.root().to_owned())
                .settings_read()
                .map_err(|_| "her settings cannot be read now".to_owned())?;
        let registered = {
            let libraries = self.at.libraries(&launch.library_home);
            let left_out = settings.companions_left_out_for(&launch.opening.role);
            libraries
                .registered_companions(&project, &libraries.home_for(""), launch.trusted, left_out)
                .0
        };
        // Asked anew at each start: what a companion needs inside is worked out by itself, for this project.
        let asked = crate::companions::ask(
            &crate::companions::probe(settings.companions_within, Arc::clone(&self.fs)),
            &registered,
            &self.at.path,
            &launch.opening.project,
            &self.at.passed,
        );
        let asks = asks_of(&registered, &asked);
        let (companions, programs_missing) = self.programs_of(registered);
        let needs = self.needs_of(launch, &project)?;
        let mut start = crate::container::OneOffBox::new(
            Arc::new(containers),
            runtime,
            launch.place.image.clone(),
            (Arc::clone(&self.fs), trees, git),
            (site, rule),
            home,
            companions,
        )?;
        start.memory_mb = self.memory_mb(settings.container_memory);
        start.stand_in = self.stand_in.clone();
        start.test_read_only = test_read_only(&self.env);
        start.moments = Arc::clone(&self.moments);
        start.moments.reached(crate::container::CLAIMED);
        start.needs = needs;
        start.asks = asks;
        start.programs_missing = programs_missing;
        start.engine_reserved = crate::programs::chosen().reserved_variables().to_vec();
        start.own_directories = self.own_directories(launch);
        let person: Vec<(String, String)> = self
            .env
            .vars()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.to_string_lossy().into_owned(),
                )
            })
            .collect();
        // What the role names comes in by name; a role that cannot be read now names nothing, which the start of the program says.
        start.role_variables = match self.at.libraries(&launch.library_home).launch_env(
            &launch.opening.role,
            &project,
            launch.trusted,
            person.clone(),
        ) {
            Ok(made) => made.names(),
            Err(_) => Vec::new(),
        };
        start.person_env = person;
        start.login = vec![crate::programs::chosen().plan_token().to_owned()];
        start.plugins = crate::programs::chosen().persons_plugins(&self.env, &*self.fs);
        start.role = launch.opening.role.clone();
        start.record = Some(self.record.clone());
        start.user_home = self.env.home().map(PathBuf::from);
        Ok(Arc::new(start))
    }

    /// The programs of the registered companions as this machine finds them, each under the name the box runs it by, and the companions
    /// whose program is not found.
    fn programs_of(
        &self,
        registered: Vec<crate::companions::Registered>,
    ) -> (Vec<(String, PathBuf)>, Vec<String>) {
        let mut missing = Vec::new();
        let found = registered
            .into_iter()
            .filter_map(|r| {
                // A companion that ships with ctxloom by its own name, any other as `ctxloom-companion-NAME`.
                let name = library::companion::program(&r.name);
                let program = found(&*self.fs, &self.at.path, &name);
                if program.is_none() {
                    missing.push(r.name);
                }
                program.map(|program| (name, program))
            })
            .collect();
        (found, missing)
    }

    /// ctxloom's own directories: this program's data directory and today's, wherever the settings, the variables and the launch put them.
    fn own_directories(&self, launch: &Launch) -> Vec<PathBuf> {
        let home = self.env.home().map(PathBuf::from);
        let mut own = vec![self.places.root().to_owned()];
        own.push(match launch.library_home.is_empty() {
            false => PathBuf::from(&launch.library_home),
            true => home
                .clone()
                .unwrap_or_else(|| PathBuf::from("/nonexistent"))
                .join(".ctxloom"),
        });
        own.extend(home.map(|h| h.join(".ctxloom-next")));
        for variable in ["CTXLOOM_DATA_DIR", worker_host::DATA_DIR_VARIABLE] {
            own.extend(
                self.env
                    .var(variable)
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from),
            );
        }
        own.retain(|p| p.is_absolute());
        own.sort();
        own.dedup();
        own
    }

    /// How much memory the box of the agent may use: what her own settings say, else half of the machine's.
    fn memory_mb(&self, set: Option<u64>) -> u32 {
        let total = self
            .fs
            .read_to_string(Path::new("/proc/meminfo"))
            .ok()
            .and_then(|text| container_rules::wall::machine_memory_kb(&text));
        // A machine that does not say how much it has is given what the box had before a limit was named: the person's setting, or a
        // size that nothing can quarrel with.
        container_rules::wall::agent_memory_mb(total.unwrap_or(2 * 1024 * 1024), set)
    }

    /// The programs that the hooks and the servers of the companions call, which run inside the box. ctxloom's own callbacks are not
    /// among them (they are not part of a container). A hook that cannot be read cannot be told from a guard (`on_failure: deny`), so it refuses the start by its name; so does a server whose entries cannot be read.
    fn needs_of(
        &self,
        launch: &Launch,
        project: &Path,
    ) -> Result<Vec<crate::container::Needed>, String> {
        let mut needs = Vec::new();
        for piece in &launch.hooks {
            let authored = crate::start_pieces::to_hook(piece).map_err(|why| {
                format!(
                    "the hook {} cannot be read, so whether it is a guard cannot be judged: {why}",
                    piece.name
                )
            })?;
            let hook = authored.hook;
            if hook.command.is_empty() || hook.is_callback() {
                continue;
            }
            needs.push(crate::container::Needed {
                by: format!("hook {}", piece.name),
                program: crate::container::program_of(&hook.command),
                // `on_failure: deny`, by its name: this crate does not depend on the crate that defines it. [inferred]
                guard: hook.on_failure.is_some_and(|f| format!("{f:?}") == "Deny"),
            });
        }
        if !launch.servers.is_empty() {
            let libraries = self.at.libraries(&launch.library_home);
            let asked = crate::asked::Held::default();
            let servers = libraries
                .launch_servers(
                    &launch.opening.role,
                    project,
                    launch.trusted,
                    (&asked.asked, &launch.leave_out),
                )
                .ok_or_else(|| {
                    "the servers of the role cannot be read, so the programs they call cannot be judged".to_owned()
                })?;
            for server in servers {
                if launch.servers.iter().any(|s| s.name == server.item.name)
                    && !server.item.command.is_empty()
                {
                    needs.push(crate::container::Needed {
                        by: format!("server {}", server.item.name),
                        program: crate::container::program_of(&server.item.command),
                        guard: false,
                    });
                }
            }
        }
        Ok(needs)
    }
}

/// The agent of a test home, which is a program of this machine and is put into the box by what it needs: its own directory and the
/// stand-in program that it starts (read-only), and the test home, which it writes its events in. None in the program that people use.
#[cfg(feature = "test-support")]
pub(super) fn stand_in_of(host: &super::Host<'_>) -> Option<crate::container::StandIn> {
    let home = host
        .agent_env
        .get(worker_test_support::TEST_HOME_VARIABLE)?;
    // A test that runs the real program in the box says so: the image's own is then the agent.
    if host.env.var("CTXLOOM_NEXT_TEST_REAL_AGENT").is_some() {
        return None;
    }
    let path = host.env.utf8("PATH").unwrap_or_default();
    let program = found_unresolved(&*host.fs, path, crate::programs::chosen().command())?;
    let script = host.fs.read_to_string(&program).ok()?;
    let target = script
        .lines()
        .find_map(|l| l.strip_prefix("exec '"))
        .and_then(|l| l.split('\'').next())
        .map(PathBuf::from);
    let mut read_only = vec![program.parent()?.to_path_buf()];
    read_only.extend(target);
    Some(crate::container::StandIn {
        program,
        read_only,
        writable: vec![PathBuf::from(home)],
        lend: host.agent_env.keys().cloned().collect(),
    })
}

/// The directories that a test that runs the real program in the box has mounted read-only: `CTXLOOM_NEXT_TEST_BOX_READ_ONLY`, a list
/// of paths.
#[cfg(feature = "test-support")]
fn test_read_only(env: &EnvSnapshot) -> Vec<PathBuf> {
    env.var("CTXLOOM_NEXT_TEST_BOX_READ_ONLY")
        .map(|list| {
            list.to_string_lossy()
                .split(':')
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(not(feature = "test-support"))]
fn test_read_only(_: &EnvSnapshot) -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(not(feature = "test-support"))]
pub(super) fn stand_in_of(_: &super::Host<'_>) -> Option<crate::container::StandIn> {
    None
}

#[cfg(feature = "test-support")]
fn found_unresolved(fs: &dyn Fs, path: &str, name: &str) -> Option<PathBuf> {
    path.split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .find(|p| fs.exists(p).unwrap_or(false))
}

#[cfg(test)]
#[path = "boxed.test.rs"]
mod tests;
