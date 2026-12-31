//! The start of a one-off request in a container, as the person's command makes it: its worktree from the last commit, its way out (a
//! closed network and the proxy), and the box that the agent runs in, with what it has of the machine and nothing else. What it is
//! given by name is the login, what the role and the companions name, and the name and e-mail that commits are made with.
//!
//! Everything is made when the box is started (so a start that cannot be made is a start that did not happen, with its words), and
//! what is made for the box alone goes when it ends: its way out at once, its worktree and home at the end of the request.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use container_app::{Containers, WaySpec};
use container_ports::{AgentBox, Claim, ContainerRuntime, Mount, Sites, LABEL_OWNER};
use engine_ports::TurnCommand;
use file_system::Fs;
use git_cli::{Invocation, Runner};
use tree_ports::{IgnoredRule, WorkerSite, WorkerTrees};

use super::launcher::{BoxStart, Started};
use super::left::{self, Clearing};
use super::needs::{judge, missing_in, Needed};
use super::proxy_watch;
use super::tree::{free_site, Ended, OneOffTree};

/// The moments of a start that a test kills the command at (SIGKILL: nothing is cleaned up), each after the step it names.
pub(crate) const CLAIMED: worker_ports::Moment = worker_ports::Moment::new("box-claimed");
const TREE_MADE: worker_ports::Moment = worker_ports::Moment::new("box-tree-made");
const WAY_MADE: worker_ports::Moment = worker_ports::Moment::new("box-way-made");

/// The names that the command's environment never lends a box: ctxloom's own (the door above all), and the path of the machine's
/// programs, which the box finds in its image.
fn lent(name: &str, also: &[String]) -> bool {
    also.iter().any(|a| a == name) || (name != "PATH" && !name.starts_with("CTXLOOM"))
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
    /// The programs that the companions' hooks and servers call, which run inside.
    pub needs: Vec<Needed>,
    /// What a test mounts besides: the directories of its stand-in agent (read-only) and of its home (writable), and the stand-in's path.
    pub stand_in: Option<StandIn>,
    state: Mutex<State>,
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
}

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
            needs: Vec::new(),
            moments: Arc::new(worker_ports::NoMoments),
            record: None,
            watch_pace: None,
            role: String::new(),
            user_home: None,
            stand_in: None,
            state: Mutex::new(State::default()),
            way: Arc::new(Mutex::new(None)),
        })
    }

    /// What comes before anything is made: the first line, what an earlier request left and whose owner is gone, and the programs that
    /// the companions' hooks and servers call. Never what a living request made. A guard's missing program refuses the start.
    fn before_making(&self) -> Result<(), String> {
        eprintln!("{}", self.header());
        // What an earlier request left, and whose owner is gone, goes first; never what a living request made.
        let clearing = Clearing {
            containers: &self.containers,
            runtime: &*self.runtime,
            fs: &self.fs,
            trees: &*self.trees,
            git: &self.git,
            rule: &self.rule,
            trees_dir: &self.site.trees_dir,
        };
        for line in clearing.clear() {
            eprintln!("{}", self.told(&line));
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
            );
            let (said, refusal) =
                judge(&self.needs, &self.companions, &missing.unwrap_or_default());
            if let Some(refusal) = refusal {
                return Err(refusal);
            }
            for line in said {
                eprintln!("{line}");
            }
        }
        Ok(())
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
        match &self.user_home {
            Some(home) => line.replace(&format!("{}/", home.display()), "~/"),
            None => line.to_owned(),
        }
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

    /// The environment of the box: what the command lends it by name, then what ctxloom gives it, which wins.
    pub(crate) fn environment(
        &self,
        command: &TurnCommand,
        way_url: &str,
        git_environment: Vec<(String, String)>,
    ) -> Vec<(String, String)> {
        let mut given: Vec<(String, String)> = Vec::new();
        for name in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
            given.push((name.to_owned(), way_url.to_owned()));
        }
        given.extend(git_environment);
        if let Some(name) = self.configured("user.name") {
            given.push(("GIT_AUTHOR_NAME".to_owned(), name.clone()));
            given.push(("GIT_COMMITTER_NAME".to_owned(), name));
        }
        if let Some(email) = self.configured("user.email") {
            given.push(("GIT_AUTHOR_EMAIL".to_owned(), email.clone()));
            given.push(("GIT_COMMITTER_EMAIL".to_owned(), email));
        }
        let also: &[String] = self.stand_in.as_ref().map_or(&[], |s| &s.lend);
        let mut env: Vec<(String, String)> = command
            .env
            .iter()
            .filter(|(name, _)| lent(name, also) && !given.iter().any(|(g, _)| g == *name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        env.extend(given);
        env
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

impl BoxStart for OneOffBox {
    fn program(&self, command: &TurnCommand) -> String {
        match &self.stand_in {
            Some(stand_in) => stand_in.program.display().to_string(),
            None => command.program.clone(),
        }
    }

    fn start(&self, command: &TurnCommand) -> Result<Started, String> {
        self.before_making()?;
        let site = free_site(&self.fs, &self.git, &self.site)?;
        let tree = OneOffTree::make(&*self.trees, &self.fs, &self.git, &site)?;
        if let Err(e) = left::write(
            &self.fs,
            &self.site.trees_dir,
            &self.claim.id,
            &self.home,
            Some(&tree),
        ) {
            self.state().tree = Some(tree);
            return Err(e);
        }
        self.moments.reached(TREE_MADE);
        for line in tree.lines() {
            eprintln!("{line}");
        }
        if !self.companions.is_empty() {
            let names: Vec<&str> = self.companions.iter().map(|(n, _)| n.as_str()).collect();
            eprintln!("mounted: {}", names.join(", "));
            // What a companion asks of the box (directories, variables) is not built yet: each runs with its program alone.
            eprintln!(
                "run without the directories that they ask for: {}",
                names.join(", ")
            );
        }
        let spec = WaySpec {
            probe_image: self.image.clone(),
            sites: Sites::Open,
            host_name: false,
        };
        let way = match self
            .containers
            .open_way(&*self.runtime, &self.claim.id, &spec)
        {
            Ok(way) => way,
            Err(e) => {
                self.state().tree = Some(tree);
                return Err(format!("the way out of the box could not be made: {e}"));
            }
        };
        self.moments.reached(WAY_MADE);
        let mut mounts = tree.mounts();
        mounts.extend(self.more_mounts());
        let agent = AgentBox {
            name: format!("ctxloom-next-{}-agent", self.claim.id),
            image: self.image.clone(),
            network: way.closed().clone(),
            labels: vec![(LABEL_OWNER.to_owned(), self.claim.id.clone())],
            mounts,
            env: self.environment(command, &way.url, tree.git_environment()),
            work_dir: tree.work_dir().to_path_buf(),
            command: std::iter::once(self.program(command))
                .chain(command.args.iter().cloned())
                .collect(),
        };
        {
            self.state().tree = Some(tree);
            *self.way.lock().unwrap_or_else(PoisonError::into_inner) = Some(way);
        }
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
        Ok(Started {
            agent,
            runtime: Arc::clone(&self.runtime),
            after: Box::new(move || close_way(&way, &containers, &*runtime, log)),
        })
    }

    fn end(&self) -> Vec<String> {
        // The box has ended by now, or the agent was ended: what is left of its way out goes before its tree is looked at.
        self.close_way();
        let mut lines = std::mem::take(&mut self.state().told);
        let tree = self.state().tree.take();
        if let Some(tree) = tree {
            match tree.end(&*self.trees, &self.fs, &self.git, &self.rule) {
                Ended::Gone => {}
                Ended::Kept { line, .. } => lines.push(self.told(&line)),
            }
        }
        // The agent's home goes with the request, its conversation with it.
        let _ = self.fs.remove_dir_all(&self.home);
        let _ = self
            .fs
            .remove_file(&left::record_path(&self.site.trees_dir, &self.claim.id));
        lines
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
    let mut held = cell.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(way) = held.take() {
        let (said, ended) = containers.end_way(runtime, &way);
        if let Some((fs, at)) = &log {
            proxy_watch::append(fs, at, &said);
        }
        if let Err(e) = ended {
            eprintln!("the way out of the box could not be taken away: {e}");
        }
    }
}

#[cfg(test)]
#[path = "one_off.test.rs"]
mod tests;
