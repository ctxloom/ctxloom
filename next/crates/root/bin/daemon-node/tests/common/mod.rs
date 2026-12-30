//! A daemon on the real `nats-server`, with a scripted runner on the other side: its own App on its own file, the real `run`
//! aggregate, and the facts that a real runner would send the worker. Each race is forced by a named moment or a scripted process
//! (a lock that a test holds and lets go, a runner that exits when told), never waited for. A daemon is killed by dropping its
//! runtime, which is what a crash of a process does to everything in it; its file is as it was.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    dead_code,
    reason = "a test is files, a runtime, a bus and a clock"
)]

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::SignedDuration;
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use angzarr_bus_nats::CommandReceiver;
use angzarr_embedded::angzarr_bus::{stop, StopHandle};
use angzarr_embedded::angzarr_router::page_event;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, Registry, Remote};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use daemon_app::ports::{Admitted, Config, CouldNotStart, Exited, Layout, Outside, Runners, Times};
use daemon_node::{Daemon, Settings};
use engine_ports::{CannotTell, Leftover, RunningAgents};
use file_system::{Fs, Os};
use futures::future::BoxFuture;
use nats_test_support::NatsServer;
use run::domain::{RunClient, RunEvent, RunRoot};
use runner_wire::wire::{OpenChild, WhatToStart};
use runner_wire::RunnerAsks as _;
use test_dir::TestDir;
use tree_ports::{
    Closed, KeptBecause, Placement, TreeAnswer, TreeError, WorkerSite, WorkerTree, WorkerTrees,
};
use worker::domain::{WorkerClient, WorkerEvent};
use worker_host::{FileLocks, Places};
use worker_ports::{
    CannotEnd, CannotIdentify, Ended, Ending, Held, Process, Refusal, Role, RunnerLock, Setting,
    WorkerName,
};
use worker_rules::{run_root, worker_root};
use worker_test_support::{SharedClock, TestMoments};

pub const LIMIT: Duration = Duration::from_secs(10);
pub const FIRST_WAIT: Duration = Duration::from_secs(5);
pub const STOP_WAIT: Duration = Duration::from_secs(10);

/// Names in a given order, passing over those in use.
pub struct ScriptedNames(pub Vec<&'static str>);

impl daemon_app::ports::WorkerNames for ScriptedNames {
    fn make(&self, _: &[u8], taken: &dyn Fn(&str) -> bool) -> Option<String> {
        self.0.iter().find(|n| !taken(n)).map(|n| (*n).to_owned())
    }
}

// --- the outside world, scripted ------------------------------------------------------------------------------------------

/// Runners that were started, and the means to let one of them exit.
#[derive(Default)]
pub struct FakeRunners {
    pub started: Mutex<Vec<(String, String)>>,
    pub fail: AtomicBool,
    exits: Mutex<BTreeMap<String, tokio::sync::oneshot::Sender<()>>>,
}

impl FakeRunners {
    pub fn started(&self) -> Vec<(String, String)> {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn count(&self, run: &str) -> usize {
        self.started().iter().filter(|(_, r)| r == run).count()
    }

    /// The process of this run's runner exits.
    pub fn exit(&self, run: &str) {
        let sender = self
            .exits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(run);
        if let Some(sender) = sender {
            let _ = sender.send(());
        }
    }
}

impl Runners for FakeRunners {
    fn start(
        &self,
        worker: &WorkerName,
        run: &worker_ports::RunId,
    ) -> Result<Exited, CouldNotStart> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(CouldNotStart {
                why: "no such program".to_owned(),
            });
        }
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((worker.to_string(), run.to_string()));
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.exits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run.to_string(), tx);
        Ok(Box::pin(async move {
            let _ = rx.await;
        }))
    }
}

/// Worktrees that are made and given back in memory: what was asked, and what the folder holds.
#[derive(Default)]
pub struct FakeTrees {
    pub made: Mutex<Vec<String>>,
    pub closed: Mutex<Vec<String>>,
    pub left_out: Mutex<Vec<String>>,
    pub unsaved: AtomicBool,
    /// A close that git could not do: the tree cannot be removed (`Err`), or git refuses and keeps it (`Kept`).
    pub close_fails: AtomicBool,
    /// The first `close` that git cannot do, after it git can (a removal that failed half way, and a second try that finds nothing wrong).
    pub close_fails_once: AtomicBool,
    pub close_refused: AtomicBool,
    pub make_calls: AtomicU32,
    /// The first `close` never returns: a daemon that is killed in the middle of giving a tree back.
    pub hang_first_close: AtomicBool,
    pub parked_close: (Mutex<bool>, std::sync::Condvar),
}

impl FakeTrees {
    /// Blocks until the first `close` has begun, and so will never end.
    pub fn wait_parked(&self) {
        let mut parked = self
            .parked_close
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !*parked {
            parked = self
                .parked_close
                .1
                .wait(parked)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn made(&self) -> Vec<String> {
        self.made
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn closed(&self) -> Vec<String> {
        self.closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl WorkerTrees for FakeTrees {
    fn make(&self, site: &WorkerSite, placement: Placement) -> Result<TreeAnswer, TreeError> {
        self.make_calls.fetch_add(1, Ordering::SeqCst);
        if placement == Placement::SameFolder {
            return Ok(TreeAnswer::NoTree(tree_ports::NoTree::RoleSaysSameFolder));
        }
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if !made.contains(&site.worker) {
            made.push(site.worker.clone());
        }
        Ok(TreeAnswer::Tree(WorkerTree {
            folder: site.folder(),
            work_dir: site.folder(),
            branch: site.branch(),
            base: "0123abc".to_owned(),
            left_out: self
                .left_out
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        }))
    }

    fn close(&self, site: &WorkerSite) -> Result<Closed, TreeError> {
        if self.hang_first_close.swap(false, Ordering::SeqCst) {
            *self
                .parked_close
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = true;
            self.parked_close.1.notify_all();
            loop {
                std::thread::park();
            }
        }
        self.closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(site.worker.clone());
        let (folder, branch) = (site.folder(), site.branch());
        if self.close_fails_once.swap(false, Ordering::SeqCst)
            || self.close_fails.load(Ordering::SeqCst)
        {
            return Err(TreeError::Git {
                operation: "remove the worktree".to_owned(),
                why: "no right to remove it".to_owned(),
            });
        }
        if self.close_refused.load(Ordering::SeqCst) {
            return Ok(Closed::Kept {
                folder,
                branch,
                because: KeptBecause::GitRefused {
                    why: "a lock holds it".to_owned(),
                },
            });
        }
        Ok(match self.unsaved.load(Ordering::SeqCst) {
            true => Closed::Kept {
                folder,
                branch,
                because: KeptBecause::Unsaved {
                    files: vec!["notes.md".to_owned()],
                },
            },
            false => Closed::Removed { folder, branch },
        })
    }
}

/// Settings and roles that a test writes: the role "dev" and the role "bold", whose prompts are off.
pub struct FakeConfig {
    pub allow_prompts_off: AtomicBool,
    /// What a role that has its prompts off is told to be, whatever the setting: for a refusal that comes after the tree.
    pub claim_prompts_on: AtomicBool,
    /// Whether the person has agreed to the project: what the roles of a library are admitted as, and which state their server has.
    pub trusted: AtomicBool,
    /// What the library says now of what the roles give: the fragment `testing` is gone from it, or a guard cannot be carried.
    pub testing_gone: AtomicBool,
    pub guard_lost: AtomicBool,
    /// The role's prompts-off refusal, as the library gives it where the person's setting does not allow a role with its prompts off.
    pub refuse_prompts_off: AtomicBool,
    /// The project that the role "dev" is in says its prompts off (a document of permissions): it counts where the project is trusted, and
    /// the role has the person's own, which says nothing, where it is not.
    pub project_permissions: AtomicBool,
    /// How many of the next asks for a role find its library unreadable (a file half written): each answers an error, then it reads.
    pub unreadable: std::sync::atomic::AtomicUsize,
    /// How many times a role was asked for.
    pub admits: std::sync::atomic::AtomicUsize,
    /// The model that makes titles: none unless a test names one, so that the other tests see no call.
    pub title_model: Mutex<String>,
    /// The folders that roles were asked for in, in order: where the daemon looked for each library.
    pub asked_in: Mutex<Vec<PathBuf>>,
}

impl FakeConfig {
    fn role(name: &str) -> Role {
        Role {
            name: name.to_owned(),
            program: "claude".to_owned(),
            model: String::new(),
            effort: String::new(),
            settings: None,
            same_folder: name == "shared",
            place: worker_ports::Place::Host,
        }
    }
}

impl FakeConfig {
    /// What an ask for a role is refused for, when a test says so: its library cannot be read for a moment, or the setting says no.
    fn refusing(&self, role: &str) -> Option<Refusal> {
        self.admits.fetch_add(1, Ordering::SeqCst);
        if self
            .unreadable
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Some(Refusal::RoleInvalid {
                role: role.to_owned(),
                file: "config.yaml".to_owned(),
                key: "library".to_owned(),
                allowed: Vec::new(),
                problem: "library-unreadable: the file is half written".to_owned(),
            });
        }
        self.refuse_prompts_off
            .load(Ordering::SeqCst)
            .then(|| Refusal::PromptsOff {
                role: role.to_owned(),
            })
    }
}

impl FakeConfig {
    /// What the project says of the permissions of the role "dev", where a test says that it does and the person has agreed to it.
    fn projects_permissions(&self, role: &str) -> Option<String> {
        (role == "dev"
            && self.project_permissions.load(Ordering::SeqCst)
            && self.trusted.load(Ordering::SeqCst))
        .then(|| r#"{"defaultMode":"bypassPermissions"}"#.to_owned())
    }
}

impl Config for FakeConfig {
    fn times(&self) -> Result<Times, Refusal> {
        Ok(Times {
            first_wait: FIRST_WAIT,
            longest_wait: Duration::from_secs(60),
            give_up_after: Duration::from_secs(3600),
            stop_wait: STOP_WAIT,
            ask_wait: Duration::from_secs(300),
            turn_wait: Duration::from_secs(600),
            runner_wait: Duration::from_secs(30),
            allow_prompts_off_on_host: self.allow_prompts_off.load(Ordering::SeqCst),
        })
    }

    fn prompts_off(&self, settings: Option<&str>) -> bool {
        settings.is_some_and(|s| s.contains("bypassPermissions"))
    }

    fn listing(&self) -> Result<Vec<Setting>, Refusal> {
        Ok(vec![Setting {
            name: "title.model".to_owned(),
            value: worker_ports::SettingValue::Text(self.title_model.lock().unwrap().clone()),
            file: None,
        }])
    }

    fn admit_working(
        &self,
        role: &str,
        folder: &std::path::Path,
        working: &std::path::Path,
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        let mut admitted = self.admit_degraded(role, folder, degraded)?;
        // The role "worktreed": the folder where it works holds more program files than are read, which only a library that is
        // asked about that folder can see.
        if role == "worktreed" && working != folder {
            admitted.trusted = false;
            admitted.notes.push(format!(
                "claude reads more program files in {} than are read, so the project is not trusted for this start",
                working.display()
            ));
        }
        Ok(admitted)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "a table of the roles of the tests, one arm for each"
    )]
    fn admit(&self, role: &str, folder: &std::path::Path) -> Result<Admitted, Refusal> {
        self.asked_in.lock().unwrap().push(folder.to_path_buf());
        if self.guard_lost.load(Ordering::SeqCst) && role != "bold" {
            return Err(Refusal::RoleInvalid {
                role: role.to_owned(),
                file: "config.yaml".to_owned(),
                key: format!("agents.{role}.hooks"),
                allowed: Vec::new(),
                problem: format!(
                    "{}: the hook no-push cannot be carried",
                    worker_ports::GUARD_LOST
                ),
            });
        }
        if let Some(refusal) = self.refusing(role) {
            return Err(refusal);
        }
        match role {
            "dev" | "planner" | "shared" | "worktreed" => Ok(Admitted {
                role: Role {
                    settings: self.projects_permissions(role),
                    ..Self::role(role)
                },
                guidance: format!("be the {role}"),
                prompts_off: self.projects_permissions(role).is_some(),
                fragments: Vec::new(),
                // A server of the project: given where the person has agreed to the project, held back where she has not.
                items: vec![
                    loadout::Item {
                        kind: loadout::Kind::Fragment,
                        name: "testing".to_owned(),
                        bundle: "ctxloom+local:project".to_owned(),
                        source: "project".to_owned(),
                        id: "id-of-testing".to_owned(),
                        state: match self.testing_gone.load(Ordering::SeqCst) {
                            true => loadout::State::Missing,
                            false => loadout::State::Given,
                        },
                        reason: loadout::Reason::None,
                    },
                    loadout::Item {
                        kind: loadout::Kind::Server,
                        name: "search".to_owned(),
                        bundle: "ctxloom+local:project".to_owned(),
                        source: "project".to_owned(),
                        id: "id-of-search".to_owned(),
                        state: match self.trusted.load(Ordering::SeqCst) {
                            true => loadout::State::Given,
                            false => loadout::State::HeldBack,
                        },
                        reason: loadout::Reason::None,
                    },
                ],
                library_home: "/the/daemons/home/.ctxloom".to_owned(),
                trusted: self.trusted.load(Ordering::SeqCst),
                notes: Vec::new(),
                denied: Vec::new(),
                whole: Vec::new(),
            }),
            // A role whose guidance is one byte more than a text may be.
            // A role whose start has something to say: what was held back, what is not given.
            "noted" => Ok(Admitted {
                role: Self::role(role),
                guidance: "be noted".to_owned(),
                prompts_off: false,
                fragments: Vec::new(),
                items: Vec::new(),
                library_home: String::new(),
                trusted: false,
                notes: vec!["the project is not trusted".to_owned()],

                denied: Vec::new(),
                whole: Vec::new(),
            }),
            "windy" => Ok(Admitted {
                role: Self::role(role),
                guidance: "g".repeat(runner_wire::limits::TEXT_LIMIT + 1),
                prompts_off: false,
                fragments: Vec::new(),
                items: Vec::new(),
                library_home: String::new(),
                trusted: false,
                notes: Vec::new(),

                denied: Vec::new(),
                whole: Vec::new(),
            }),
            "bold" => Ok(Admitted {
                role: Role {
                    settings: (!self.claim_prompts_on.load(Ordering::SeqCst))
                        .then(|| r#"{"defaultMode":"bypassPermissions"}"#.to_owned()),
                    ..Self::role(role)
                },
                guidance: "be bold".to_owned(),
                prompts_off: !self.claim_prompts_on.load(Ordering::SeqCst),
                fragments: Vec::new(),
                items: Vec::new(),
                library_home: String::new(),
                trusted: false,
                notes: Vec::new(),
                denied: Vec::new(),
                whole: Vec::new(),
            }),
            other => Err(Refusal::NoSuchRole {
                role: other.to_owned(),
                roles: vec!["dev".to_owned(), "planner".to_owned()],
            }),
        }
    }
}

pub struct FakeLayout(pub PathBuf, pub Arc<FakeTrees>);

impl Layout for FakeLayout {
    fn trees_dir(&self) -> PathBuf {
        self.0.join("trees")
    }

    fn worker_home(&self, worker: &WorkerName) -> PathBuf {
        self.0.join("workers").join(worker.as_str()).join("home")
    }

    fn tree_folders(&self) -> Vec<String> {
        self.1.made()
    }
}

/// Ends processes that a test holds: ending a runner lets its lock go, as a process that is ended does.
#[derive(Default)]
pub struct FakeEnding {
    /// The first `identify` never returns: a daemon that is killed in the middle of ending a runner.
    pub hang_first_identify: AtomicBool,
    /// `end` fails: a process that cannot be ended.
    pub fail_end: AtomicBool,
    pub parked_identify: (Mutex<bool>, std::sync::Condvar),
    pub ended: Mutex<Vec<u32>>,
    held: Mutex<BTreeMap<u32, Held>>,
}

impl FakeEnding {
    /// Blocks until the first `identify` has begun, and so will never end.
    pub fn wait_parked(&self) {
        let mut parked = self
            .parked_identify
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !*parked {
            parked = self
                .parked_identify
                .1
                .wait(parked)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn ended(&self) -> Vec<u32> {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The process with this number holds this lock until it is ended.
    pub fn holds(&self, pid: u32, held: Held) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(pid, held);
    }
}

impl Ending for FakeEnding {
    fn identify(&self, pid: u32) -> Result<Process, CannotIdentify> {
        if self.hang_first_identify.swap(false, Ordering::SeqCst) {
            *self
                .parked_identify
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = true;
            self.parked_identify.1.notify_all();
            loop {
                std::thread::park();
            }
        }
        Ok(Process {
            pid,
            started: "then".to_owned(),
            place: String::new(),
        })
    }

    fn end(&self, left: &Process, _: Duration) -> Result<Ended, CannotEnd> {
        if self.fail_end.load(Ordering::SeqCst) {
            return Err(CannotEnd {
                pid: left.pid,
                ext_err_txt: "refused".to_owned(),
            });
        }
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(left.pid);
        // The lock of the process is let go: the system does it when a process ends.
        drop(
            self.held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&left.pid),
        );
        Ok(Ended::Ended)
    }
}

/// The daemon's log, kept: what it said, for a test to read, and a bell that rings at each line.
#[derive(Default)]
pub struct FakeLog(pub Mutex<Vec<String>>, pub tokio::sync::Notify);

impl daemon_app::ports::Log for FakeLog {
    fn line(&self, text: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(text.to_owned());
        self.1.notify_waiters();
    }
}

impl FakeLog {
    /// How many lines hold `what`.
    pub fn count(&self, what: &str) -> usize {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|line| line.contains(what))
            .count()
    }

    /// Until `times` lines hold `what`: the log's own bell, no looking on a timer.
    pub async fn until(&self, what: &str, times: usize) {
        loop {
            let rung = self.1.notified();
            tokio::pin!(rung);
            rung.as_mut().enable();
            if self.count(what) >= times {
                return;
            }
            rung.await;
        }
    }
}

/// What the daemon's log says of an event that waits for a runner that is away (the alerts' line: `alerts-held`).
pub const HOLDS: &str = "holds an event";

/// The agents that a worker's files claim.
#[derive(Default)]
pub struct FakeRunning(pub Mutex<Vec<Leftover>>);

impl RunningAgents for FakeRunning {
    fn running(&self, _: &Path) -> Result<Vec<Leftover>, CannotTell> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }
}

/// The model that makes titles, scripted: what it is asked, in order, and what it answers; a question can be held until a test lets it go.
#[derive(Default)]
pub struct FakeModel {
    pub asked: Mutex<Vec<(String, String)>>,
    pub answers: Mutex<std::collections::VecDeque<Result<String, worker_ports::ModelFailure>>>,
    /// While set, a question waits: a daemon that is killed in the middle of one.
    pub hold: Mutex<bool>,
    pub held: std::sync::Condvar,
}

impl FakeModel {
    pub fn answers(&self, answer: Result<String, worker_ports::ModelFailure>) {
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(answer);
    }

    pub fn asked(&self) -> Vec<(String, String)> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn hold(&self, on: bool) {
        *self.hold.lock().unwrap_or_else(PoisonError::into_inner) = on;
        self.held.notify_all();
    }
}

impl worker_ports::Model for FakeModel {
    fn ask(&self, model: &str, request: &str) -> Result<String, worker_ports::ModelFailure> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((model.to_owned(), request.to_owned()));
        let mut hold = self.hold.lock().unwrap_or_else(PoisonError::into_inner);
        while *hold {
            hold = self.held.wait(hold).unwrap_or_else(PoisonError::into_inner);
        }
        drop(hold);
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or(Err(worker_ports::ModelFailure::Failed {
                why: "no answer was scripted".to_owned(),
            }))
    }
}

/// The kept record of a run, as a runner's file would hold it: the events it holds now, which a test sets and changes.
#[derive(Default)]
pub struct FakeRecords(
    pub Mutex<Vec<RunEvent>>,
    pub Mutex<bool>,
    pub Mutex<bool>,
    /// Every read, with how its runner was taken.
    pub Mutex<Vec<(String, worker_ports::Runner)>>,
);

impl FakeRecords {
    /// The record is in an older form than the build reads without bringing it forward: a runner that lives is not asked, and the
    /// answer says so.
    pub fn behind(&self, behind: bool) {
        *self.1.lock().unwrap_or_else(PoisonError::into_inner) = behind;
    }

    /// The record cannot be read at all: a file that is damaged, or a read that fails.
    pub fn unreadable(&self, unreadable: bool) {
        *self.2.lock().unwrap_or_else(PoisonError::into_inner) = unreadable;
    }

    /// How the records of each run were asked for, in order.
    pub fn asked(&self) -> Vec<(String, worker_ports::Runner)> {
        self.3
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn hold(&self, events: Vec<RunEvent>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = events;
    }
}

impl worker_ports::RunRecords for FakeRecords {
    fn pages(
        &self,
        _: &WorkerName,
        run: &str,
        runner: worker_ports::Runner,
    ) -> BoxFuture<'_, Result<worker_ports::Record, worker_ports::ReadFailure>> {
        use prost::Message as _;
        self.3
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((run.to_owned(), runner));
        if *self.2.lock().unwrap_or_else(PoisonError::into_inner) {
            return Box::pin(async {
                Err(worker_ports::ReadFailure::new("the file cannot be read"))
            });
        }
        let behind = *self.1.lock().unwrap_or_else(PoisonError::into_inner);
        if behind && runner == worker_ports::Runner::Lives {
            return Box::pin(async { Ok(worker_ports::Record::Behind) });
        }
        let events = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let pages = events
            .into_iter()
            .map(|event| {
                angzarr_embedded::v1::EventPage {
                    body: Some(angzarr_embedded::v1::event_page::Body::Event(
                        event.into_any(),
                    )),
                    ..Default::default()
                }
                .encode_to_vec()
            })
            .collect::<Vec<_>>();
        Box::pin(async move {
            Ok(match pages.is_empty() {
                true => worker_ports::Record::Absent,
                false => worker_ports::Record::Pages(pages),
            })
        })
    }
}

// --- the world --------------------------------------------------------------------------------------------------------------

/// Everything of a test that survives a kill of the daemon: the bus, the clock, the lock files, the scripted outside.
pub struct World {
    pub dir: TestDir,
    pub nats: Option<NatsServer>,
    pub clock: SharedClock,
    pub moments: Arc<TestMoments>,
    pub locks: FileLocks,
    pub runners: Arc<FakeRunners>,
    pub trees: Arc<FakeTrees>,
    pub config: Arc<FakeConfig>,
    pub ending: Arc<FakeEnding>,
    pub running: Arc<FakeRunning>,
    pub log: Arc<FakeLog>,
    pub model: Arc<FakeModel>,
    pub names: Arc<dyn daemon_app::ports::WorkerNames>,
    pub records: Arc<FakeRecords>,
    pub places: Places,
    /// The keys of the daemon that started last: what a test speaks as is given a key there when its run has ended, as a test of a
    /// runner that is gone speaks for one that is not.
    door: Mutex<Option<Arc<runner_door::RunDoorKeys>>>,
    /// The daemon that started last: its runtime, and its application, which is asked to be quiet before a test is given a key.
    settle: Mutex<Option<(tokio::runtime::Handle, Arc<Shop>)>>,
    /// What the daemon's own parts see of the keys, if a test puts something around them (the raw keys stay the daemon's table).
    pub wrap_door: Mutex<Option<WrapDoor>>,
}

/// Something put around the keys that the daemon's reactors make them by.
pub type WrapDoor =
    Box<dyn Fn(Arc<runner_door::RunDoorKeys>) -> Arc<dyn worker_ports::RunDoor> + Send + Sync>;

impl World {
    pub fn new(name: &str) -> World {
        let dir = TestDir::new(name);
        let nats = NatsServer::start(&dir.path().join("nats"));
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("a test home");
        let clock = SharedClock::open(&home).expect("a clock");
        clock
            .set(worker_ports::At::from_unix(Duration::from_secs(1_000_000)))
            .expect("a time");
        let moments = Arc::new(TestMoments::open(&home).expect("moments"));
        let places = Places::at(dir.path().join("data")).expect("a data directory");
        let fs: Arc<dyn Fs> =
            Arc::new(Os::new(os::host(), Path::new("/")).expect("the file system"));
        let locks = FileLocks::new(places.clone(), fs);
        World {
            dir,
            nats: Some(nats),
            clock,
            moments,
            locks,
            runners: Arc::default(),
            trees: Arc::default(),
            config: Arc::new(FakeConfig {
                allow_prompts_off: AtomicBool::new(false),
                claim_prompts_on: AtomicBool::new(false),
                trusted: AtomicBool::new(false),
                testing_gone: AtomicBool::new(false),
                guard_lost: AtomicBool::new(false),
                refuse_prompts_off: AtomicBool::new(false),
                project_permissions: AtomicBool::new(false),
                unreadable: std::sync::atomic::AtomicUsize::new(0),
                admits: std::sync::atomic::AtomicUsize::new(0),
                title_model: Mutex::new(String::new()),
                asked_in: Mutex::default(),
            }),
            ending: Arc::default(),
            running: Arc::default(),
            log: Arc::default(),
            model: Arc::default(),
            names: Arc::new(daemon_app::ports::OwnNames),
            records: Arc::default(),
            places,
            door: Mutex::new(None),
            settle: Mutex::new(None),
            wrap_door: Mutex::new(None),
        }
    }

    /// The keys of the runs and their records, as a daemon that starts now has them: a new table over the records that are there.
    pub fn new_door(&self) -> Arc<runner_door::RunDoorKeys> {
        let door = self.make_door();
        *self.door.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&door));
        door
    }

    fn make_door(&self) -> Arc<runner_door::RunDoorKeys> {
        // Each key is another, across the daemons of one test too: a restarted daemon makes no key that a run before it has.
        static KEYS: AtomicU32 = AtomicU32::new(1);
        Arc::new(runner_door::RunDoorKeys::new(
            self.fs(),
            self.runners_dir(),
            Arc::new(move || {
                let n = KEYS.fetch_add(1, Ordering::SeqCst);
                let mut key = [0u8; 32];
                key[..4].copy_from_slice(&n.to_be_bytes());
                key[4..8].copy_from_slice(&std::process::id().to_be_bytes());
                Ok(key)
            }),
            std::process::id(),
        ))
    }

    pub fn fs(&self) -> Arc<dyn Fs> {
        Arc::new(Os::new(os::host(), Path::new("/")).expect("the file system"))
    }

    /// Where the daemon writes the records of its runs' keys.
    pub fn runners_dir(&self) -> PathBuf {
        self.places.runner_doors_dir()
    }

    /// The runner's questions as `worker` over the runners' door, by the record of the worker's first run. The record is made by the
    /// daemon when the run is wished, a moment after the call that opened the worker answered: it is waited for, as a runner that began
    /// early asks again.
    pub async fn asks(&self, worker: impl AsRef<str>) -> runner_wire_grpc::GrpcAsks {
        let worker = worker.as_ref();
        self.asks_run(worker, &format!("{worker}.1")).await
    }

    pub async fn asks_run(&self, worker: &str, run: &str) -> runner_wire_grpc::GrpcAsks {
        // What the daemon owes is done first, so that the end of a run that is still on its way does not take back the key of a test:
        // an event that waits for what is away is never quiet, and is not waited for longer than a moment.
        let settle = self
            .settle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some((handle, app)) = settle {
            let quiet = handle.spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(2), app.quiet()).await;
            });
            let _ = quiet.await;
        }
        let door = self
            .door
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        asks_in(&self.places, door.as_deref(), worker, run).await
    }

    pub fn outside(&self) -> Outside {
        Outside {
            door: self.make_door(),
            clock: Arc::new(self.clock.clone()),
            moments: self.moments.clone(),
            locks: Arc::new(self.locks.clone()),
            runners: self.runners.clone(),
            trees: self.trees.clone(),
            config: self.config.clone(),
            layout: Arc::new(FakeLayout(self.dir.path().join("data"), self.trees.clone())),
            ending: self.ending.clone(),
            running: self.running.clone(),
            log: self.log.clone(),
            model: self.model.clone(),
            names: self.names.clone(),
            records: self.records.clone(),
        }
    }

    pub fn nats(&self) -> &NatsServer {
        self.nats.as_ref().expect("the bus")
    }

    pub fn db(&self) -> PathBuf {
        self.dir.path().join("daemon.db")
    }

    /// How often the daemon has said that an event waits for what is away: read BEFORE the act whose event is to wait, and given to
    /// [`World::held`] after it. Read after the act, the line may be there already, and no other comes.
    pub fn holds(&self) -> usize {
        self.log.count(HOLDS)
    }

    /// Until the daemon has said once more than `before` that an event waits for what is away: angzarr holds such an event, sends it
    /// again with growing pauses and leaves no dead letter, so that nothing is ever "quiet" then.
    pub async fn held(&self, before: usize) {
        self.log.until(HOLDS, before + 1).await;
    }

    /// Lets a wait of `wait` on ctxloom's clock pass, once somebody waits it: the clock stands still until then, so what began to
    /// wait is due at exactly `wait` from now. Moved before, the wait would begin at the later time and never end.
    pub async fn pass(&self, wait: Duration) {
        use worker_ports::Clock as _;
        let due = self.clock.now().checked_add(wait).expect("a time");
        tokio::time::timeout(Duration::from_secs(20), async {
            while !self.clock.dues().contains(&due) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("nobody waits {wait:?}: {:?}", self.clock.dues()));
        self.advance(wait + Duration::from_secs(1));
    }

    pub fn advance(&self, by: Duration) {
        self.clock.advance(by).expect("the clock moves");
    }

    /// A daemon, started: its own runtime, so that a kill is a runtime dropped.
    pub async fn start(&self) -> Node {
        self.start_held(Backoff {
            initial: SignedDuration::from_secs(1),
            multiplier: 1.6,
            max: SignedDuration::from_secs(3),
            jitter: 0.2,
        })
        .await
    }

    /// The same, with these pauses for an event that is held because its target is away.
    pub async fn start_held(&self, held_retry: Backoff) -> Node {
        let door = self.new_door();
        let seen: Arc<dyn worker_ports::RunDoor> = match &*self
            .wrap_door
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            Some(wrap) => wrap(Arc::clone(&door)),
            None => Arc::clone(&door) as _,
        };
        let settings = Settings {
            file: self.db(),
            nats: self.nats().client().await,
            outside: Outside {
                door: seen,
                ..self.outside()
            },
            door,
            held_retry,
        };
        let node = tokio::task::spawn_blocking(move || {
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(4)
                    .enable_all()
                    .build()
                    .expect("a runtime");
                let daemon = rt
                    .block_on(Daemon::start(settings))
                    .expect("the daemon starts");
                Node {
                    rt: Some(rt),
                    daemon: Some(daemon),
                }
            })
            .join()
            .expect("a thread")
        })
        .await
        .expect("a task");
        // What a test speaks as is given a key after the daemon has finished with what it owes (the end of a run revokes its key).
        if let (Some(rt), Some(daemon)) = (node.rt.as_ref(), node.daemon.as_ref()) {
            *self.settle.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((rt.handle().clone(), Arc::clone(&daemon.app)));
        }
        node
    }

    /// Takes the lock of a worker, as its runner does, and holds it until the value is dropped.
    /// The one before may just have let go: a process that another test is starting at that moment has a copy of every open file
    /// until its program runs, and the lock is held for as long as a copy is. So the system is asked first when it is free.
    pub fn take(&self, worker: &str) -> Held {
        let worker = WorkerName::from(worker);
        self.locks
            .wait_until_free(&worker)
            .expect("the lock can be looked at");
        self.locks.take(&worker).expect("the lock is free")
    }
}

/// Ends a runtime at once and joins its threads. Letting go of them while they end (`shutdown_background`) runs into glibc's
/// `pthread_detach`, which reads a thread's memory after the thread may have freed it (glibc bug 19951: SIGSEGV, now and then). A thread
/// that waits for something else is let go after a second: it is not ending then.
fn end(rt: tokio::runtime::Runtime) {
    tokio::task::block_in_place(|| rt.shutdown_timeout(Duration::from_secs(1)));
}

/// A daemon, in a runtime of its own.
pub struct Node {
    rt: Option<tokio::runtime::Runtime>,
    pub daemon: Option<Daemon>,
}

impl Node {
    pub fn daemon(&self) -> &Daemon {
        self.daemon.as_ref().expect("the daemon")
    }

    /// Runs `work` in the daemon's own runtime and answers when it is done.
    pub async fn on<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> T {
        self.rt
            .as_ref()
            .expect("a runtime")
            .handle()
            .spawn(work)
            .await
            .expect("the work ended")
    }

    /// A crash: nothing is ended in order. Every task of the daemon stops where it is, its file is as it was.
    pub fn kill(mut self) {
        if let Some(daemon) = self.daemon.take() {
            daemon.crash();
        }
        if let Some(rt) = self.rt.take() {
            end(rt);
        }
    }

    /// An orderly end.
    pub async fn shutdown(mut self) {
        let daemon = self.daemon.take().expect("the daemon");
        let rt = self.rt.take().expect("a runtime");
        let ended = rt.spawn(async move { daemon.shutdown(Duration::ZERO).await });
        ended.await.expect("it ends");
        end(rt);
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            end(rt);
        }
    }
}

// --- the scripted runner ------------------------------------------------------------------------------------------------------

/// The runners' side, as a test plays it: an App of its own with the real `run`, the bus, and the facts a runner sends its worker.
pub struct Runner {
    places: Places,
    door: Option<Arc<runner_door::RunDoorKeys>>,
    pub app: Arc<App<Arc<SqliteStore>>>,
    pub nats: async_nats::Client,
    stop: Option<StopHandle>,
    /// What tells the worker, as the real runner's policy does, that the run took a stop or a clear.
    tellers: Vec<tokio::task::JoinHandle<()>>,
}

type Shop = App<Arc<SqliteStore>>;

pub fn run_cover(run: &str) -> Cover {
    Cover {
        aggregate: "run".to_owned(),
        root: Some(Uuid::from_bytes(run_root(run))),
        edition: None,
    }
}

pub fn worker_cover(name: &str) -> Cover {
    Cover {
        aggregate: "worker".to_owned(),
        root: Some(Uuid::from_bytes(worker_root(name))),
        edition: None,
    }
}

pub fn fact_id(text: &str) -> String {
    text.to_owned()
}

impl Runner {
    pub async fn start(world: &World, file: &str) -> Runner {
        let nats = world.nats().client().await;
        let store = Arc::new(SqliteStore::over(
            connect::to_write(&world.dir.path().join(file), &connect::Settings::default())
                .await
                .expect("a store"),
        ));
        let mut registry = Registry::new();
        run::register_run(&mut registry, run::default_run::DefaultRun::default).expect("the run");
        // The worker is the daemon's, over the runners' door: what a runner says to it goes by the record of the run of that worker.
        registry
            .remote(
                "worker",
                Remote::new(ScriptedReports::new(world.places.clone()))
                    .limit(Duration::from_secs(30)),
            )
            .expect("the worker is remote");
        let app = Arc::new(
            App::builder(store, registry, TokioTime::new())
                .spawn_on(Arc::new(TokioSpawn::current()))
                .start()
                .await
                .expect("the runner's app"),
        );
        Runner {
            places: world.places.clone(),
            door: world
                .door
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            app,
            nats,
            stop: None,
            tellers: Vec::new(),
        }
    }

    /// Listens for the commands of this run's stream only, and tells the worker that the run took a stop or a clear when its record holds
    /// that it was asked, as the policy of a real runner does (`runner-app`'s `ToWorker`).
    pub async fn listen(&mut self, run: &str) {
        self.listen_silently(run).await;
        self.tells_when_taken(run);
    }

    /// What the real runner's policy does once the run's record holds `StopAsked` or `ClearAsked`: the worker is told, once each, under an
    /// id of the fact's own. A test that is about a runner that never tells uses [`Runner::listen_silently`].
    fn tells_when_taken(&mut self, run: &str) {
        let (app, run) = (Arc::clone(&self.app), run.to_owned());
        let worker = daemon_app::work::worker_of(&run).to_owned();
        self.tellers.push(tokio::spawn(async move {
            let client = WorkerClient::new(Arc::clone(&app));
            let (mut stop, mut clear) = (false, false);
            let at = angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_000);
            while !(stop && clear) {
                let names: Vec<String> = app
                    .events(&run_cover(&run))
                    .await
                    .unwrap_or_default()
                    .iter()
                    .filter_map(page_event)
                    .filter_map(|any| RunEvent::from_any(any).ok())
                    .map(|e| format!("{e:?}").split('(').next().unwrap_or("").to_owned())
                    .collect();
                if !stop && names.iter().any(|n| n == "StopAsked") {
                    stop = client
                        .record_stop_taken(daemon_app::shop::root(&worker))
                        .run(run.as_str())
                        .at(at)
                        .send(&format!("stop-taken-{run}"), LIMIT)
                        .await
                        .is_ok();
                }
                if !clear && names.iter().any(|n| n == "ClearAsked") {
                    clear = client
                        .record_clear_taken(daemon_app::shop::root(&worker))
                        .run(run.as_str())
                        .at(at)
                        .send(&format!("clear-taken-{run}"), LIMIT)
                        .await
                        .is_ok();
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }));
    }

    /// Listens for the commands of this run's stream only, and tells the worker nothing of a stop or a clear that it takes: a runner that
    /// is killed between the run's record and its fact.
    pub async fn listen_silently(&mut self, run: &str) {
        let (handle, stopped) = self.stop.take().map_or_else(stop, |s| {
            let (_, stopped) = stop();
            (s, stopped)
        });
        let commands = CommandReceiver::new(self.nats.clone(), Arc::clone(&self.app))
            .stream(&run_cover(run))
            .await
            .expect("a receiver");
        self.stop = Some(handle);
        tokio::spawn(async move {
            let _ = commands.serve(async move { stopped.fired().await }).await;
        });
        ping(&self.nats).await;
    }

    pub fn worker(&self) -> WorkerClient {
        WorkerClient::new(Arc::clone(&self.app))
    }

    pub fn run(&self) -> RunClient {
        RunClient::new(Arc::clone(&self.app))
    }

    /// The runner has taken its lock and says so.
    pub async fn connected(&self, worker: &str, run: &str, pid: u32) {
        let sent = self
            .worker()
            .record_runner_connected(daemon_app::shop::root(worker))
            .run(run)
            .protocol(1)
            .pid(pid)
            .at(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_000))
            .send(&fact_id(&format!("connected-{run}")), LIMIT)
            .await;
        assert!(sent.is_ok(), "{sent:?}");
    }

    /// What the daemon says to start for this run, over the bus, and the run begun with it in this runner's own store.
    pub async fn begin(&self, worker: &str, run: &str) {
        let asks = asks_in(&self.places, self.door.as_deref(), worker, run).await;
        let runner_wire::ToStart::Order(order) = asks
            .what_to_start(WhatToStart {
                run: run.to_owned(),
            })
            .await
            .expect("an answer")
        else {
            panic!("nothing to start")
        };
        let loadout =
            words::domain::Loadout::try_from(order.loadout.expect("a loadout")).expect("words");
        let texts: Vec<words::domain::Text> = order
            .texts
            .into_iter()
            .map(|t| words::domain::Text::try_from(t).expect("a text"))
            .collect();
        let sent = self
            .run()
            .begin_run(RunRoot::of(Uuid::from_bytes(run_root(run))))
            .worker(worker)
            .loadout(loadout)
            .resume(order.resume)
            .texts(texts)
            .protocol(1)
            .send(Uuid::from_bytes(run_root(&format!("begin-{run}"))), LIMIT)
            .await;
        assert!(sent.is_ok(), "{sent:?}");
    }

    /// The run is over in this runner's store, and the worker is told it ended.
    pub async fn ends(&self, worker: &str, run: &str, ending: words::domain::Ending, at: u64) {
        let told = self
            .worker()
            .record_run_ended(daemon_app::shop::root(worker))
            .run(run)
            .ending(ending)
            .code(0)
            .signal(0)
            .at(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(at))
            .limit_until(angzarr_embedded::Timestamp::UNIX_EPOCH)
            .detail("")
            .send(&fact_id(&format!("ended-{run}")), LIMIT)
            .await;
        assert!(told.is_ok(), "{told:?}");
    }

    /// The names of the events of a run, in order.
    pub async fn run_events(&self, run: &str) -> Vec<String> {
        let pages = self.app.events(&run_cover(run)).await.unwrap_or_default();
        pages
            .iter()
            .filter_map(page_event)
            .filter_map(|any| RunEvent::from_any(any).ok())
            .map(|e| format!("{e:?}").split('(').next().unwrap_or("").to_owned())
            .collect()
    }

    /// Until the run's store holds an event named `name`: what a daemon that holds an event and sends it again does is no `quiet` of
    /// anybody's, so the run's own record is looked at; a backstop that fails the test ends the wait.
    pub async fn until_event(&self, run: &str, name: &str) {
        let got = tokio::time::timeout(Duration::from_secs(60), async {
            while !self.run_events(run).await.iter().any(|e| e == name) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(got.is_ok(), "the run {run} never recorded {name}");
    }

    pub async fn shutdown(self) {
        for teller in &self.tellers {
            teller.abort();
        }
        if let Some(handle) = self.stop {
            handle.fire();
        }
        let _ = self.app.shutdown(Duration::ZERO).await;
    }
}

/// One request and its answer on `nats`.
pub async fn ping(nats: &async_nats::Client) {
    use futures::StreamExt as _;
    let subject = format!("test.ping.{}", std::process::id());
    let mut asked = nats
        .subscribe(subject.clone())
        .await
        .expect("a subscription");
    let answering = nats.clone();
    let answer = tokio::spawn(async move {
        if let Some(message) = asked.next().await {
            if let Some(reply) = message.reply {
                let _ = answering.publish(reply, "".into()).await;
            }
        }
    });
    tokio::time::timeout(Duration::from_secs(5), nats.request(subject, "".into()))
        .await
        .expect("an answer in time")
        .expect("an answer");
    answer.await.expect("the answering ended");
}

// --- reading the daemon's own stream -----------------------------------------------------------------------------------------

/// The names of the events of a worker's stream, in order, as the daemon recorded them.
pub async fn worker_events(node: &Node, worker: &str) -> Vec<WorkerEvent> {
    let app = Arc::clone(&node.daemon().app);
    let cover = worker_cover(worker);
    node.on(async move { daemon_app::shop::events(&app, &cover).await })
        .await
        .expect("a record that reads")
}

pub fn names(events: &[WorkerEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            format!("{e:?}")
                .split(['(', ' '])
                .next()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

/// Opens a worker of a person for `role` and answers its name and first run.
pub async fn open_terminal(node: &Node, call: &str, role: &str) -> (String, String) {
    use worker_ports::{CallId, OpenWorker, PersonKeeper as _};
    let keeper = node.daemon().keeper();
    let (call, role) = (call.to_owned(), role.to_owned());
    let started = node
        .on(async move {
            keeper
                .open_worker(
                    CallId::from(call),
                    OpenWorker {
                        role,
                        title: None,
                        directory: PathBuf::from("/work/project"),
                        one_off: None,
                        degraded: false,
                    },
                )
                .await
        })
        .await
        .expect("the worker opens");
    (started.worker.to_string(), started.run.to_string())
}

/// A child that its orchestrator opens over the bus, as its runner asks for it.
pub async fn open_child(world: &World, orchestrator: &str, call: &str, role: &str) -> String {
    let asks = world.asks(orchestrator).await;
    asks.open_child(
        call.to_owned(),
        OpenChild {
            role: role.to_owned(),
            task: "check the tests".to_owned(),
            directory: String::new(),
        },
    )
    .await
    .expect("the child opens")
    .worker
}

/// The runner's questions as `worker` over the runners' door, by the record of `run`. The daemon makes the record when the run is wished, a
/// moment after the call that opened the worker answered: it is waited for, as a runner that began early asks again.
pub async fn asks_in(
    places: &Places,
    door: Option<&runner_door::RunDoorKeys>,
    worker: &str,
    run: &str,
) -> runner_wire_grpc::GrpcAsks {
    use worker_ports::RunDoor as _;
    // A run that ended has no key any more; a test that speaks for its worker as the orchestrator's tool does is given one.
    if let Some(door) = door {
        door.ensure_key(worker, run).expect("a key");
    }
    let record = places.run_door(run);
    let fs: Arc<dyn Fs> = Arc::new(Os::new(os::host(), Path::new("/")).expect("the file system"));
    tokio::time::timeout(Duration::from_secs(30), async {
        while !fs.exists(&record).unwrap_or(false) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the daemon made no key for {run}"));
    runner_wire_grpc::GrpcAsks::new(fs, record, worker)
}

pub static NEXT: AtomicU32 = AtomicU32::new(1);

/// A pid for a scripted runner.
pub fn pid() -> u32 {
    4000 + NEXT.fetch_add(1, Ordering::SeqCst)
}

pub const _UNUSED: Option<BoxFuture<'static, ()>> = None;

/// Until the worker's stream holds `count` events named `name`: the stream is told when it changes, not looked at on a timer.
pub async fn wait_for_event(node: &Node, worker: &str, name: &str, count: usize) {
    let app = Arc::clone(&node.daemon().app);
    let cover = worker_cover(worker);
    let name = name.to_owned();
    node.on(async move {
        // The application is quiet when no handler owes anything; the alarm clock's next look comes from the clock, which a test
        // moves, so the loop ends in the number of moves that the test made.
        loop {
            // Quiet where it can be; an event that waits for a runner that is away (held, angzarr d6363c09) is never quiet, so a short
            // look at the stream is taken all the same.
            tokio::select! {
                () = app.quiet() => {}
                () = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
            let events = daemon_app::shop::events(&app, &cover)
                .await
                .unwrap_or_default();
            let names: Vec<String> = events
                .iter()
                .map(|e| {
                    format!("{e:?}")
                        .split(['(', ' '])
                        .next()
                        .unwrap_or("")
                        .to_owned()
                })
                .collect();
            if names.iter().filter(|n| **n == name).count() >= count {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
}

/// Until the worker's stream holds an event named any of `wanted`: [`wait_for_event`], for a race whose two sides leave different events.
pub async fn wait_for_any_event(node: &Node, worker: &str, wanted: &[&str]) {
    let app = Arc::clone(&node.daemon().app);
    let cover = worker_cover(worker);
    let wanted: Vec<String> = wanted.iter().map(|w| (*w).to_owned()).collect();
    node.on(async move {
        loop {
            tokio::select! {
                () = app.quiet() => {}
                () = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
            let events = daemon_app::shop::events(&app, &cover)
                .await
                .unwrap_or_default();
            let found = events.iter().any(|e| {
                let name = format!("{e:?}");
                let name = name.split(['(', ' ']).next().unwrap_or("").to_owned();
                wanted.contains(&name)
            });
            if found {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
}

/// The words of the texts that the daemon would have a run begin with.
pub async fn ask_texts(world: &World, worker: &str, run: &str) -> Vec<String> {
    let asks = world.asks_run(worker, run).await;
    match asks
        .what_to_start(WhatToStart {
            run: run.to_owned(),
        })
        .await
        .expect("an answer")
    {
        runner_wire::ToStart::Order(order) => order.texts.into_iter().map(|t| t.text).collect(),
        runner_wire::ToStart::Nothing(nothing) => panic!("nothing to start: {}", nothing.why),
    }
}

// --- the scripted runner's reports -------------------------------------------------------------------------------------------

/// What the scripted runner's application says to the worker: over the runners' door, as a real runner does, by the record of the run
/// of the worker whose stream the fact is for (a test's runner speaks for the workers it is given, one run each). The record is waited
/// for, as a runner that began early asks again.
pub struct ScriptedReports {
    places: Places,
    ports: Mutex<BTreeMap<PathBuf, runner_wire_grpc::GrpcReports>>,
}

impl ScriptedReports {
    pub fn new(places: Places) -> ScriptedReports {
        ScriptedReports {
            places,
            ports: Mutex::new(BTreeMap::new()),
        }
    }

    /// The port for the worker whose stream root is `root` (any, for a call that names none).
    async fn port(
        &self,
        root: Option<Vec<u8>>,
    ) -> Result<runner_wire_grpc::GrpcReports, angzarr_embedded::CodedError> {
        let fs: Arc<dyn Fs> =
            Arc::new(Os::new(os::host(), Path::new("/")).expect("the file system"));
        let dir = self.places.runner_doors_dir();
        let found = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Some(found) = find_record(fs.as_ref(), &dir, root.as_deref()) {
                    return found;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        let Ok((path, worker)) = found else {
            return Err(angzarr_proto_status::call::unavailable(
                "worker",
                "no record of a run's door",
            ));
        };
        let mut ports = self.ports.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(ports
            .entry(path.clone())
            .or_insert_with(|| runner_wire_grpc::GrpcReports::new(fs, path, worker))
            .clone())
    }
}

/// The record, in `dir`, of a run of the worker whose stream has root `root` (any worker's, for none).
fn find_record(fs: &dyn Fs, dir: &Path, root: Option<&[u8]>) -> Option<(PathBuf, String)> {
    fs.read_dir(dir)
        .ok()?
        .into_iter()
        .map(|entry| dir.join(&entry.name))
        .find_map(|path| {
            let record = runner_wire::DoorRecord::decode(&fs.read(&path).ok()?)?;
            let own = worker_root(&record.worker);
            root.is_none_or(|r| r == own.as_slice())
                .then_some((path, record.worker))
        })
}

fn root_of(cover: Option<&Cover>) -> Option<Vec<u8>> {
    cover
        .and_then(|c| c.root.as_ref())
        .map(|r| r.value.to_vec())
}

impl angzarr_embedded::CommandHandlerCoordinatorService for ScriptedReports {
    fn handle<'a>(
        &'a self,
        book: &'a angzarr_embedded::v1::CommandBook,
        deadline: angzarr_embedded::Deadline,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<
            angzarr_embedded::angzarr_proto_transport_distributed::v1::CommandResult,
            angzarr_embedded::CodedError,
        >,
    > {
        Box::pin(async move {
            self.port(root_of(book.cover.as_ref()))
                .await?
                .handle(book, deadline)
                .await
        })
    }

    fn handle_sync<'a>(
        &'a self,
        request: &'a angzarr_embedded::angzarr_proto_transport_distributed::v1::HandleSyncRequest,
        deadline: angzarr_embedded::Deadline,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<
            angzarr_embedded::angzarr_proto_transport_distributed::v1::CommandSyncResult,
            angzarr_embedded::CodedError,
        >,
    > {
        Box::pin(async move {
            let root = root_of(request.command.as_ref().and_then(|c| c.cover.as_ref()));
            self.port(root).await?.handle_sync(request, deadline).await
        })
    }

    fn record<'a>(
        &'a self,
        book: &'a angzarr_embedded::v1::ReferenceBook,
        deadline: angzarr_embedded::Deadline,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<
            angzarr_embedded::angzarr_proto_transport_distributed::v1::Accepted,
            angzarr_embedded::CodedError,
        >,
    > {
        Box::pin(async move {
            self.port(root_of(book.cover.as_ref()))
                .await?
                .record(book, deadline)
                .await
        })
    }

    fn record_sync<'a>(
        &'a self,
        request: &'a angzarr_embedded::angzarr_proto_transport_distributed::v1::RecordSyncRequest,
        deadline: angzarr_embedded::Deadline,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<
            angzarr_embedded::angzarr_proto_transport_distributed::v1::AcceptedSync,
            angzarr_embedded::CodedError,
        >,
    > {
        Box::pin(async move { self.port(None).await?.record_sync(request, deadline).await })
    }
}
