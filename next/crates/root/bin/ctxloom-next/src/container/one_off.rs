//! The start of a one-off request in a container, as the person's command makes it: its worktree from the last commit, its way out (a
//! closed network and the proxy), and the box that the agent runs in, with what it has of the machine and nothing else. What it is
//! given by name is the login, what the role and the companions name, and the name and e-mail that commits are made with.
//!
//! Everything is made when the box is started (so a start that cannot be made is a start that did not happen, with its words), and
//! what is made for the box alone goes when it ends: its way out at once, its worktree and home at the end of the request.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use container_app::{Containers, WaySpec};
use container_ports::{
    AgentBox, Claim, ContainerRuntime, Kind, Labelled, Mount, Sites, LABEL_OWNER,
};
use engine_ports::TurnCommand;
use file_system::Fs;
use git_cli::{Invocation, Runner};
use tree_ports::{IgnoredRule, WorkerSite, WorkerTrees};

use super::asks::{
    judge_asks, made_of, mounted_line, variable_refusal, CompanionAsk, Given, BOX_TEMPORARY,
};
use super::bring::{Bring, Limits};
use super::launcher::{BoxStart, Started};
use super::left::{self, Clearing};
use super::needs::{judge, missing_in, Needed};
use super::proxy_watch;
use super::tree::{free_site, Ended, OneOffTree};

/// The moments of a start that a test kills the command at (SIGKILL: nothing is cleaned up), each after the step it names.
pub(crate) const CLAIMED: worker_ports::Moment = worker_ports::Moment::new("box-claimed");
const TREE_MADE: worker_ports::Moment = worker_ports::Moment::new("box-tree-made");
const WAY_MADE: worker_ports::Moment = worker_ports::Moment::new("box-way-made");
const BOX_STARTED: worker_ports::Moment = worker_ports::Moment::new("box-started");

/// Whether the command's variable `name` is lent to the box. Only what ctxloom or the program's adapter set itself (what the person's
/// own environment does not hold with the same value), the plan token, what the role names and what a test lends: the person's own
/// `HOME`, `TMPDIR`, `NO_PROXY`, another credential (`ANTHROPIC_API_KEY`) that the adapter copied from the environment do not reach the
/// box. ctxloom's own names (the door above all) and the path of the machine's programs never do; the box finds them in its image.
fn lent(name: &str, value: &str, own: &Own<'_>) -> bool {
    if name == "PATH" || (name.starts_with("CTXLOOM") && !own.also.iter().any(|a| a == name)) {
        return false;
    }
    if own.login.iter().any(|l| l == name)
        || own.role.iter().any(|r| r == name)
        || own.also.iter().any(|a| a == name)
    {
        return true;
    }
    // A name that the person's environment holds with this very value was copied, not set: it is not the box's.
    !own.person.iter().any(|(n, v)| n == name && v == value)
}

/// What decides which of the command's variables the box is lent.
struct Own<'a> {
    /// The names of the login: the plan token, which the program says.
    login: &'a [String],
    /// The names that the role names: lent whatever their value.
    role: &'a [String],
    /// The person's own environment.
    person: &'a [(String, String)],
    /// The names of a test's own that are lent all the same.
    also: &'a [String],
}

/// What the start needs that is not made until the box is.
pub(crate) struct OneOffBox {
    pub containers: Arc<Containers>,
    pub runtime: Arc<dyn ContainerRuntime>,
    pub claim: Claim,
    /// The id of the agent's image.
    pub image: String,
    pub fs: Arc<dyn Fs>,
    pub trees: Arc<dyn WorkerTrees + Send + Sync>,
    pub git: Runner,
    pub site: WorkerSite,
    pub rule: IgnoredRule,
    /// The agent's home, which is made for it and goes with the request.
    pub home: PathBuf,
    /// The companions that are registered, with the program of each as this machine finds it: mounted read-only, each in the place that
    /// the box's path finds it.
    pub companions: Vec<(String, PathBuf)>,
    /// What the companions asked for at this start: directories and variables, judged when the tree is made.
    pub asks: Vec<CompanionAsk>,
    /// What the second ask of the companions (for the box) could not have, as said: a companion that failed, or said nothing.
    pub ask_notes: Vec<String>,
    /// The registered companions whose program was not found on this machine: said, and not mounted.
    pub programs_missing: Vec<String>,
    /// Where the box has a temporary directory of its own.
    pub temporary: Vec<PathBuf>,
    /// ctxloom's own directories, which no directory of a companion may be, lie in or hold.
    pub own_directories: Vec<PathBuf>,
    /// The moments of the start, which a test kills the command at; the real program has none.
    pub moments: Arc<dyn worker_ports::Moments>,
    /// The run's record, which the proxy's log lies beside; none for a test that has none.
    pub record: Option<PathBuf>,
    /// How often the proxy is looked at; the default where none.
    pub watch_pace: Option<std::time::Duration>,
    /// The role, as the first line of the start names it.
    pub role: String,
    /// The person's own home: a path under it is written with `~` in what the person is told.
    pub user_home: Option<PathBuf>,
    /// The names that the role gives variables, and the person's own environment: what the box is lent by name is decided by them.
    pub role_variables: Vec<String>,
    /// The variable of the login (the plan token), and the person's plugins folder, both as the program says them.
    pub login: Vec<String>,
    pub plugins: Option<PathBuf>,
    pub person_env: Vec<(String, String)>,
    /// The programs that the companions' hooks and servers call, which run inside.
    pub needs: Vec<Needed>,
    /// How much memory the agent's box may use, in megabytes: half of the machine's, or what the person's own settings say.
    pub memory_mb: u32,
    /// What a test mounts besides: the directories of its stand-in agent (read-only) and of its home (writable), and the stand-in's path.
    pub stand_in: Option<StandIn>,
    /// Directories that a test that runs the real program in the box has mounted read-only, at the same path (its own programs).
    pub test_read_only: Vec<PathBuf>,
    shared: Arc<Shared>,
    /// The way out, until it is taken away: when the box has ended, or at the end of the request, whichever comes first. The lock is
    /// held while it is taken away, so that the end of the request waits for a way that is going.
    way: Arc<Mutex<Option<container_app::Way>>>,
}

/// The agent of a test, which is a program of the machine.
#[derive(Clone)]
pub(crate) struct StandIn {
    pub program: PathBuf,
    pub read_only: Vec<PathBuf>,
    pub writable: Vec<PathBuf>,
    /// Names of ctxloom's own that the box is lent all the same: the test home's.
    pub lend: Vec<String>,
}

#[derive(Default)]
struct State {
    tree: Option<OneOffTree>,
    /// What the person is told at the end, and was not before.
    told: Vec<String>,
    /// A start is under way: made step by step, and the box not yet started. The end of the request waits for it to leave a step, so
    /// that a tree is never judged while a box that is being started may still write in it.
    starting: bool,
    /// The site whose tree the start meant to make, recorded before it was made: what is there of it is ended even if it was not
    /// finished.
    intended: Option<WorkerSite>,
    /// The request is broken off (Ctrl-C, a closed command): no step of the start goes on, and nothing is started after it.
    broken: bool,
}

/// What the start and the end of a request share, which is also what the box's launcher holds to say that the box is started.
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

/// How long the end of a request waits for a step of its start to be over, at most: each step is bounded, so this is longer than any.
const STEP_WAIT: Duration = Duration::from_secs(120);

/// The memory of a box where nothing says otherwise: a test's, which makes no real box. The program sets it from the machine's.
const DEFAULT_MEMORY_MB: u32 = 1024;

const BROKEN_OFF: &str = "the request was broken off before its box was started";

impl OneOffBox {
    #[allow(clippy::too_many_arguments, reason = "everything a start is made of")]
    pub(crate) fn new(
        containers: Arc<Containers>,
        runtime: Arc<dyn ContainerRuntime>,
        image: String,
        (fs, trees, git): (Arc<dyn Fs>, Arc<dyn WorkerTrees + Send + Sync>, Runner),
        (site, rule): (WorkerSite, IgnoredRule),
        home: PathBuf,
        companions: Vec<(String, PathBuf)>,
    ) -> Result<OneOffBox, String> {
        let claim = containers.owners.claim().map_err(|e| e.to_string())?;
        // The record of what this request makes, so that the next start can clear it if this one is killed.
        left::write(&fs, &site.trees_dir, &claim.id, &home, None)?;
        Ok(OneOffBox {
            containers,
            runtime,
            claim,
            image,
            fs,
            trees,
            git,
            site,
            rule,
            home,
            companions,
            asks: Vec::new(),
            own_directories: Vec::new(),
            programs_missing: Vec::new(),
            ask_notes: Vec::new(),
            temporary: BOX_TEMPORARY.iter().map(PathBuf::from).collect(),
            needs: Vec::new(),
            memory_mb: DEFAULT_MEMORY_MB,
            moments: Arc::new(worker_ports::NoMoments),
            record: None,
            watch_pace: None,
            role: String::new(),
            user_home: None,
            role_variables: Vec::new(),
            login: Vec::new(),
            plugins: None,
            person_env: Vec::new(),
            stand_in: None,
            test_read_only: Vec::new(),
            shared: Arc::new(Shared::default()),
            way: Arc::new(Mutex::new(None)),
        })
    }

    /// What comes before anything is made: the first line, what an earlier request left and whose owner is gone, and the programs that
    /// the companions' hooks and servers call. Never what a living request made. A guard's missing program refuses the start.
    fn before_making(&self) -> Result<(), String> {
        crate::tell::line(&self.header());
        // The agent reads the project's version control settings: a password that stands in them is said, by the remote and never by value.
        for line in super::passwords::warnings(&self.git, &self.site.orchestrator_dir) {
            crate::tell::line(&self.told(&line));
        }
        // What an earlier request left, and whose owner is gone, goes first; never what a living request made.
        let clearing = Clearing {
            containers: &self.containers,
            runtime: &*self.runtime,
            fs: &self.fs,
            trees: &*self.trees,
            git: &self.git,
            rule: &self.rule,
            trees_dir: &self.site.trees_dir,
            owner: &self.claim.id,
        };
        for line in clearing.clear() {
            crate::tell::line(&self.told(&line));
        }
        // The programs that hooks and servers call run inside: what is not there is said, and a guard's refuses the start before anything
        // is made.
        if !self.needs.is_empty() {
            let missing = missing_in(
                &*self.runtime,
                &self.image,
                &self.claim.id,
                &self.needs,
                &self.companions,
            )?;
            let (said, refusal) = judge(&self.needs, &self.companions, &missing);
            if let Some(refusal) = refusal {
                return Err(refusal);
            }
            for line in said {
                crate::tell::line(&line);
            }
        }
        Ok(())
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The request is broken off: the start goes on no further than the step it is in. Nothing here waits.
    pub(crate) fn break_off(&self) {
        self.state().broken = true;
        self.shared.changed.notify_all();
    }

    /// The start may begin, or may not: a request that was broken off starts nothing.
    fn begin(&self) -> Result<(), String> {
        let mut state = self.state();
        if state.broken {
            return Err(BROKEN_OFF.to_owned());
        }
        state.starting = true;
        Ok(())
    }

    /// The start is over, with a box or without one.
    fn settle(&self) {
        self.state().starting = false;
        self.shared.changed.notify_all();
    }

    /// Whether the request was broken off, as an error to leave a step with.
    fn unbroken(&self) -> Result<(), String> {
        match self.state().broken {
            true => Err(BROKEN_OFF.to_owned()),
            false => Ok(()),
        }
    }

    /// Waits until no step of the start is under way; false if it did not end within [`STEP_WAIT`].
    fn wait_for_the_start(&self) -> bool {
        let state = self.state();
        let (state, timeout) = self
            .shared
            .changed
            .wait_timeout_while(state, STEP_WAIT, |s| s.starting)
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        !timeout.timed_out()
    }

    /// Takes the way out away, once.
    fn close_way(&self) {
        close_way(&self.way, &self.containers, &*self.runtime, self.log());
    }

    /// Where the proxy's log is kept: beside the run's record.
    fn log(&self) -> Option<(Arc<dyn Fs>, PathBuf)> {
        self.record
            .as_deref()
            .map(|record| (Arc::clone(&self.fs), proxy_watch::log_path(record)))
    }

    /// The first line of a start: the role, the runtime, the login and how far the way out reaches. A list of sites is not in this layer:
    /// the way out is the whole internet.
    pub(crate) fn header(&self) -> String {
        format!(
            "{}: {}, plan token, whole internet",
            self.role,
            self.runtime.runtime().name()
        )
    }

    /// `line` with the person's home written `~`, where it names a path under it.
    pub(crate) fn told(&self, line: &str) -> String {
        let line = match &self.user_home {
            Some(home) => line.replace(&format!("{}/", home.display()), "~/"),
            None => line.to_owned(),
        };
        // Whatever the line names of the box's own is shown with its control characters made visible and cut to a length.
        crate::tell::visible(&line, 2000)
    }

    /// `git config KEY` of the project, or nothing.
    fn configured(&self, key: &str) -> Option<String> {
        self.git
            .run(&Invocation::new(
                Some(&self.site.orchestrator_dir),
                &["config", "--get", key],
            ))
            .ok()
            .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
            .filter(|v| !v.is_empty())
    }

    /// The environment of the box: what the command lends it by name, then what ctxloom gives it, which wins, then what the companions
    /// name and nothing has set already.
    #[cfg(test)]
    pub(crate) fn environment(
        &self,
        command: &TurnCommand,
        way_url: &str,
    ) -> Vec<(String, String)> {
        self.environment_and_notes(command, way_url).0
    }

    /// The environment, and a line for each variable of a companion that is not set because something has set it already (ctxloom, the
    /// role, or a companion before it): its name, never its value.
    fn environment_and_notes(
        &self,
        command: &TurnCommand,
        way_url: &str,
    ) -> (Vec<(String, String)>, Vec<String>) {
        let mut given: Vec<(String, String)> = Vec::new();
        for name in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
            given.push((name.to_owned(), way_url.to_owned()));
        }
        if let Some(name) = self.configured("user.name") {
            given.push(("GIT_AUTHOR_NAME".to_owned(), name.clone()));
            given.push(("GIT_COMMITTER_NAME".to_owned(), name));
        }
        if let Some(email) = self.configured("user.email") {
            given.push(("GIT_AUTHOR_EMAIL".to_owned(), email.clone()));
            given.push(("GIT_COMMITTER_EMAIL".to_owned(), email));
        }
        let own = Own {
            login: &self.login,
            role: &self.role_variables,
            person: &self.person_env,
            also: self.stand_in.as_ref().map_or(&[], |s| &s.lend),
        };
        let mut env: Vec<(String, String)> = command
            .env
            .iter()
            .filter(|(name, value)| {
                lent(name, value, &own) && !given.iter().any(|(g, _)| g == *name)
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        env.extend(given);
        let mut not_set = Vec::new();
        for ask in &self.asks {
            for (name, value) in &ask.variables {
                if ask.by == crate::companions::By::Project {
                    not_set.push(format!(
                        "not set: {name} for {}, because only the project registers {}: register it in your own settings to have its variables",
                        ask.name, ask.name
                    ));
                } else if let Some(why) = variable_refusal(name, value) {
                    not_set.push(format!("not set: {name} for {}, because {why}", ask.name));
                } else if env.iter().any(|(n, _)| n == name) {
                    not_set.push(format!(
                        "not set: {name} for {}, because it is set already",
                        ask.name
                    ));
                } else {
                    // Said by name, never by value.
                    not_set.push(format!("set: {name} for {}", ask.name));
                    env.push((name.clone(), value.clone()));
                }
            }
        }
        (env, not_set)
    }

    /// What the start says of the companions that are mounted, of each that is not, and of each directory that is not.
    fn mounted_lines(&self, given: &Given) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.companions.is_empty() {
            // The person knows a companion by the name it is registered under, not by the program that the box runs.
            let names: Vec<&str> = self
                .companions
                .iter()
                .map(|(n, _)| n.strip_prefix("ctxloom-companion-").unwrap_or(n))
                .collect();
            lines.push(mounted_line(&names, given));
        }
        lines.extend(self.programs_missing.iter().map(|name| {
            format!("not mounted: the program of {name} was not found, so the agent has none of it")
        }));
        lines.extend(self.ask_notes.iter().cloned());
        lines.extend(given.not_mounted.iter().cloned());
        lines.into_iter().map(|l| self.told(&l)).collect()
    }

    /// Says them: once the box's way and tree are made and its mounts are what they will be, and of those mounts alone.
    fn say_mounted(&self, given: &Given) {
        for line in self.mounted_lines(given) {
            crate::tell::line(&line);
        }
    }

    /// The directories that the companions asked for, judged against what the box is made of.
    fn judge_asks(&self, tree_mounts: &[Mount]) -> Given {
        let made_of = made_of(
            &[tree_mounts, &self.more_mounts(), &self.plugin_mounts()],
            &self.persons_checkout(),
        );
        judge_asks(
            &*self.fs,
            &self.asks,
            (&self.own_directories, &made_of, &self.temporary),
        )
    }

    /// The person's own checkout, which the box has only through its worktree and the version control's directory read-only: the project
    /// directory where she works, whole (so what holds it or lies in it), and every worktree of its version control. Whatever of it is
    /// mounted writable lets the agent write where she works.
    fn persons_checkout(&self) -> Vec<PathBuf> {
        let project = self.site.orchestrator_dir.clone();
        let listed = self
            .git
            .run(&Invocation::new(
                Some(&project),
                &["worktree", "list", "--porcelain"],
            ))
            .map(|ran| String::from_utf8_lossy(&ran.stdout).into_owned())
            .unwrap_or_default();
        std::iter::once(project)
            .chain(
                listed
                    .lines()
                    .filter_map(|l| l.strip_prefix("worktree "))
                    .map(PathBuf::from),
            )
            .collect()
    }

    /// The person's plugins of the program, read-only, at the same path inside: the program's records of them name install paths. None
    /// where there is no folder now.
    pub(crate) fn plugin_mounts(&self) -> Vec<Mount> {
        let Some(dir) = self
            .plugins
            .clone()
            .filter(|dir| dir.is_absolute() && self.fs.symlink_metadata(dir).is_ok())
        else {
            return Vec::new();
        };
        vec![Mount {
            outside: dir.clone(),
            inside: dir,
            write: false,
        }]
    }

    /// What the box has besides its worktree: the agent's home (writable), the companions' programs (read-only), and a test's own.
    pub(crate) fn more_mounts(&self) -> Vec<Mount> {
        let at = |p: &Path, write: bool, inside: &Path| Mount {
            outside: p.to_path_buf(),
            inside: inside.to_path_buf(),
            write,
        };
        let mut mounts = vec![at(&self.home, true, &self.home)];
        for (name, program) in &self.companions {
            mounts.push(at(program, false, &Path::new("/usr/local/bin").join(name)));
        }
        for p in &self.test_read_only {
            mounts.push(at(p, false, p));
        }
        if let Some(stand_in) = &self.stand_in {
            for p in &stand_in.read_only {
                mounts.push(at(p, false, p));
            }
            for p in &stand_in.writable {
                mounts.push(at(p, true, p));
            }
        }
        mounts
    }
}

impl OneOffBox {
    /// The steps of the start. The tree is in the state as soon as it is made and the way as soon as it is open, so that the end of a
    /// request that was broken off at any step finds all that was made; each step looks first whether the request was broken off.
    fn start_in_steps(&self, command: &TurnCommand) -> Result<Started, String> {
        self.before_making()?;
        self.unbroken()?;
        let site = free_site(&self.fs, &self.git, &self.site)?;
        // The record names the intent before the tree is made: a kill between the making and the record leaves a tree that the next
        // start finds by the name.
        left::write_intent(
            &self.fs,
            &self.site.trees_dir,
            &self.claim.id,
            &self.home,
            &site,
        )?;
        self.state().intended = Some(site.clone());
        let tree = OneOffTree::make(&*self.trees, &self.fs, &self.git, &site)?;
        // What a later start needs to bring the repository in if this command is killed: who owns it and the image of its second box.
        let recorded = tree
            .repository()
            .write_record(&self.fs, &tree.record(&self.claim.id, &self.image));
        let written = left::write(
            &self.fs,
            &self.site.trees_dir,
            &self.claim.id,
            &self.home,
            Some(&tree),
        );
        let lines = tree.lines();
        let tree_made_of = tree.mounts();
        self.state().tree = Some(tree);
        recorded?;
        written?;
        self.moments.reached(TREE_MADE);
        self.unbroken()?;
        for line in lines {
            crate::tell::line(&line);
        }
        let given = self.judge_asks(&tree_made_of);
        let spec = WaySpec {
            probe_image: self.image.clone(),
            sites: Sites::Open,
            host_name: false,
        };
        let way = self
            .containers
            .open_way(&*self.runtime, &self.claim.id, &spec)
            .map_err(|e| format!("the way out of the box could not be made: {e}"))?;
        let (url, closed) = (way.url.clone(), way.closed().clone());
        *self.way.lock().unwrap_or_else(PoisonError::into_inner) = Some(way);
        self.moments.reached(WAY_MADE);
        self.unbroken()?;
        let (mut mounts, work_dir) = {
            let state = self.state();
            let tree = state.tree.as_ref().ok_or("the tree is gone")?;
            (tree.mounts(), tree.work_dir().to_path_buf())
        };
        mounts.extend(self.more_mounts());
        mounts.extend(self.plugin_mounts());
        mounts.extend(given.mounts.clone());
        // Said of what the box is made with, and only then: the way out and the tree are there, and what was judged is what is mounted.
        self.say_mounted(&given);
        let memory_mb = self.memory_for_the_box();
        let (env, not_set) = self.environment_and_notes(command, &url);
        for line in not_set {
            crate::tell::line(&self.told(&line));
        }
        let agent = AgentBox {
            name: self.box_name(),
            image: self.image.clone(),
            network: closed,
            labels: vec![(LABEL_OWNER.to_owned(), self.claim.id.clone())],
            mounts,
            env,
            work_dir,
            command: std::iter::once(self.program(command))
                .chain(command.args.iter().cloned())
                .collect(),
            memory_mb,
        };
        // The proxy is kept up for as long as the way is there.
        proxy_watch::spawn(
            Arc::clone(&self.containers),
            Arc::clone(&self.runtime),
            Arc::clone(&self.fs),
            Arc::clone(&self.way),
            spec,
            self.log().map(|(_, at)| at),
            self.watch_pace,
        );
        let (way, containers, runtime, log) = (
            Arc::clone(&self.way),
            Arc::clone(&self.containers),
            Arc::clone(&self.runtime),
            self.log(),
        );
        let shared = Arc::clone(&self.shared);
        Ok(Started {
            agent,
            runtime: Arc::clone(&self.runtime),
            after: Box::new(move || close_way(&way, &containers, &*runtime, log)),
            launched: Box::new(move || {
                let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.starting = false;
                shared.changed.notify_all();
                state.broken
            }),
        })
    }
}

impl OneOffBox {
    /// The memory that the box is given, in megabytes: where the runtime cannot hold a limit on it the start goes on without one (0), and says
    /// so.
    fn memory_for_the_box(&self) -> u32 {
        if self.runtime.can_limit_memory() {
            return self.memory_mb;
        }
        crate::tell::line(
            "warning: the container runtime cannot limit the memory of a container here (its user has no memory controller); this one has no limit",
        );
        0
    }
}

impl BoxStart for OneOffBox {
    fn program(&self, command: &TurnCommand) -> String {
        match &self.stand_in {
            Some(stand_in) => stand_in.program.display().to_string(),
            None => command.program.clone(),
        }
    }

    fn start(&self, command: &TurnCommand) -> Result<Started, String> {
        self.begin()?;
        match self.start_in_steps(command) {
            Ok(started) => Ok(started),
            Err(e) => {
                self.settle();
                Err(e)
            }
        }
    }

    fn box_started(&self) {
        self.moments.reached(BOX_STARTED);
    }

    fn box_name(&self) -> Option<String> {
        Some(OneOffBox::box_name(self))
    }

    fn end(&self) -> Vec<String> {
        // Nothing of the start goes on past the step it is in, and the tree is judged only when no step is under way: a box that is
        // being started may still write in it.
        self.break_off();
        let over = self.wait_for_the_start();
        let mut lines = std::mem::take(&mut self.state().told);
        // The box goes first, and is removed: a box that is left, running or not, holds the network that the way out is taken away with.
        let gone = self.box_is_gone();
        // What is left of its way out goes before its tree is looked at.
        self.close_way();
        if !over {
            lines.push(
                "the start of the box was still under way: its worktree, its home and its record stay for the next start".to_owned(),
            );
            return lines;
        }
        // A tree and a home go only when the box is shown to be gone: a box that lives writes in them.
        if let Err(why) = gone {
            lines.push(self.told(&format!(
                "the box could not be shown to be gone ({}): its worktree, its home and its record stay for the next start",
                crate::tell::visible(&why, 500)
            )));
            return lines;
        }
        let (tree, intended) = {
            let mut state = self.state();
            (state.tree.take(), state.intended.take())
        };
        let tree =
            tree.or_else(|| intended.and_then(|site| OneOffTree::from_site(&self.fs, &site)));
        if let Some(tree) = tree {
            // What the box committed comes into the project before the tree is judged; what cannot be brought in keeps the repository
            // and the tree, and is said. The command's own end is not changed by it.
            let brought = Bring {
                fs: &self.fs,
                git: &self.git,
                runtime: &*self.runtime,
                image: &self.image,
                owner: &self.claim.id,
                site: tree.site(),
                repository: tree.repository(),
                folder: tree.folder(),
                branch: tree.branch(),
                base: tree.base(),
                limits: Limits::default(),
            }
            .bring_and_settle();
            lines.extend(brought.lines.iter().map(|l| self.told(l)));
            match tree.end(&*self.trees, &self.fs, &self.git, &self.rule, &brought) {
                Ended::Gone => {}
                Ended::Kept { line, .. } => lines.push(self.told(&line)),
            }
        }
        // The agent's home goes with the request, its conversation with it.
        let _ = self.fs.remove_dir_all(&self.home);
        let _ = self
            .fs
            .remove_file(&left::record_path(&self.site.trees_dir, &self.claim.id));
        // All that the request made is settled: what it kept of itself goes too.
        self.containers.way.files.drop_owned(&self.claim.id);
        self.containers.owners.forget(&self.claim.id);
        lines
    }
}

impl OneOffBox {
    /// The name of the agent's box.
    fn box_name(&self) -> String {
        format!("ctxloom-next-{}-agent", self.claim.id)
    }

    /// Whether the agent's box is shown to be gone: it is not running, or it was ended by its name and is not running now. A runtime that
    /// cannot say is no answer.
    fn box_is_gone(&self) -> Result<(), String> {
        let name = self.box_name();
        let running = |what: &str| {
            self.runtime
                .is_running(&name)
                .map_err(|e| format!("{what}: {e}"))
        };
        let gone = if running("asking whether it runs")? {
            // A box that ended by itself between the look and the kill is refused the kill: what counts is that it does not run. One that
            // the kill could not end is removed by force all the same, which ends it; only if it still runs then is it not gone.
            let killed = self.runtime.kill(&name);
            if killed.is_err() && running("asking again").unwrap_or(true) {
                let _ = self.remove_box(&name);
            }
            let still = running("asking again");
            if let (Err(e), Ok(true)) = (&killed, &still) {
                return Err(format!("ending it: {e}"));
            }
            match still? {
                false => Ok(()),
                true => Err("it still runs".to_owned()),
            }
        } else {
            Ok(())
        };
        // Removed too, when it is not running: an ended box that stays still holds its network. One that is not there is no failure.
        if gone.is_ok() {
            let _ = self.remove_box(&name);
        }
        gone
    }

    /// Removes the agent's box by force: what ends it if it runs.
    fn remove_box(&self, name: &str) -> Result<(), container_ports::RuntimeError> {
        self.runtime.remove(&Labelled {
            kind: Kind::Container,
            id: name.to_owned(),
            name: name.to_owned(),
            owner: self.claim.id.clone(),
        })
    }
}

/// Takes the way out away, if it is still there: the proxy is stopped, and what it said, as it wrote it, is kept in the file beside the
/// run's record, which goes with the record.
fn close_way(
    cell: &Mutex<Option<container_app::Way>>,
    containers: &Containers,
    runtime: &dyn ContainerRuntime,
    log: Option<(Arc<dyn Fs>, PathBuf)>,
) {
    let ended = keep_until_gone(cell, |way| {
        let (said, ended) = containers.end_way(runtime, way);
        if let Some((fs, at)) = &log {
            proxy_watch::append(fs, at, &said);
        }
        ended
    });
    if let Err(e) = ended {
        crate::tell::line(&format!(
            "the way out of the box could not be taken away, and stays until it is: {e}"
        ));
    }
}

/// Ends what `cell` holds with `end`; what could not be ended is put back, so that the next end tries it again and the way is kept until
/// it is gone.
fn keep_until_gone<T, E>(
    cell: &Mutex<Option<T>>,
    end: impl FnOnce(&T) -> Result<(), E>,
) -> Result<(), E> {
    let mut held = cell.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(way) = held.take() else {
        return Ok(());
    };
    let ended = end(&way);
    if ended.is_err() {
        *held = Some(way);
    }
    ended
}

#[cfg(test)]
#[path = "one_off.test.rs"]
mod tests;
