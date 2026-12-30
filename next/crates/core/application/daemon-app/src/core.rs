//! What both doors share: the application, the ids that make a repeated call one command, the names of workers, and the opening of a
//! worker (its role, its name, its worktree, the command and what comes of a refusal).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Answer, SendOptions, SignedDuration};
use angzarr_store_sqlite::sqlx::{self, SqlitePool};
use harp_core::{name_for, HashSize, NameOptions};
use runner_wire::limits;
use tree_ports::{NoTree, Placement, TreeAnswer};
use words::domain::{Loadout, Text, Way};
use worker::domain::{
    Caller, Kind, Made, OpenWorkerRefuses, SendToWorkerRefuses, Times, Why, Without, WorkerEvent,
    Worktree, WorktreeRecord,
};
use worker_ports::{Moment, Refusal};
use worker_rules::run_id;

use crate::default_close_tree::site_of;
use crate::facts::WorkerFacts;
use crate::ports::{Admitted, Times as Settings};
use crate::shop::{cover, events, root, Handle, Shop, Unreadable, LIMIT};
use crate::work::Work;

/// Reached when the worktree of a child was made and the worker is not yet opened: a scenario holds or kills the daemon here.
pub const TREE_MADE: Moment = Moment::new("tree-made");

/// The namespace of the ids that a repeated call is made one command by.
const IDS: uuid::Uuid = uuid::Uuid::from_bytes([
    0x63, 0x74, 0x78, 0x6c, 0x6f, 0x6f, 0x6d, 0x2d, 0x63, 0x61, 0x6c, 0x6c, 0x2d, 0x69, 0x64, 0x73,
]);

/// The id of the command that a call makes, for one purpose of it: the same call, the same purpose, the same id.
pub fn command_id(call: &str, purpose: &str) -> Uuid {
    let id = uuid::Uuid::new_v5(&IDS, format!("{call}/{purpose}").as_bytes());
    Uuid::from_bytes(*id.as_bytes())
}

/// The id of a person's call as the daemon holds it. An id counts for its sender only: two senders with one id are two calls, and
/// what one sender does with its ids cannot use up or repeat another's. A worker's name has no `:`, so no id of one sender is
/// another's. [inferred] The scoped id is what the worker records and what an agent is shown of a message.
pub fn person_call(call: &str) -> String {
    format!("person:{call}")
}

/// The id of an agent's call, as [`person_call`] says.
pub fn agent_call(worker: &str, call: &str) -> String {
    format!("agent:{worker}:{call}")
}

/// The id as its sender wrote it.
pub fn unscoped(call: &str) -> &str {
    if let Some(rest) = call.strip_prefix("person:") {
        return rest;
    }
    call.strip_prefix("agent:")
        .and_then(|rest| rest.split_once(':'))
        .map_or(call, |(_, id)| id)
}

/// Why a worker was not opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Denied {
    /// The settings or the role's file say no.
    Config(Refusal),
    NoSuchRole(String),
    NoContainer(String),
    PromptsOff(String),
    NoOrchestrator(String),
    /// The orchestrator is closed or being closed: it takes no new child.
    OrchestratorClosed(String),
    NoWorktree(String),
    /// A text that cannot arrive (`runner_wire::limits`): what it is, its size and the limit, in bytes.
    TooLarge {
        what: String,
        size: u64,
        limit: u64,
    },
    /// The sender used the id before, for other words: the id as the sender wrote it.
    IdUsed(String),
    /// The daemon cannot say now: the call is repeated under the same id.
    Unavailable(String),
}

impl From<Unreadable> for Denied {
    fn from(unreadable: Unreadable) -> Self {
        Denied::Unavailable(unreadable.to_string())
    }
}

impl From<runner_wire::Refusal> for Denied {
    fn from(refusal: runner_wire::Refusal) -> Self {
        match refusal {
            runner_wire::Refusal::TooLarge { what, size, limit } => {
                Denied::TooLarge { what, size, limit }
            }
            runner_wire::Refusal::IdUsed { id } => Denied::IdUsed(id),
            other => Denied::Unavailable(other.to_string()),
        }
    }
}

impl From<Refusal> for Denied {
    fn from(refusal: Refusal) -> Self {
        Denied::Config(refusal)
    }
}

/// What a worker is opened as.
pub enum Opening {
    /// A worker of a person: it works in the folder the command ran in.
    Terminal {
        directory: PathBuf,
        title: String,
        /// The person said `--degraded`.
        degraded: bool,
    },
    /// A one-off request: as a worker of a person's in where it works, with nobody to restart it and in no list.
    OneOff { directory: PathBuf },
    /// A child: it works in a tree of its own, from where its orchestrator is, unless its role says otherwise.
    Child {
        orchestrator: String,
        directory: Option<PathBuf>,
        task: String,
        title: String,
    },
}

impl Opening {
    /// The person said `--degraded`: the worker goes on without what its profiles cannot give.
    fn degraded(&self) -> bool {
        matches!(self, Opening::Terminal { degraded: true, .. })
    }
}

/// A worker that was opened.
#[derive(Clone, Debug)]
pub struct Opened {
    pub name: String,
    pub run: String,
    pub admitted: Admitted,
    pub loadout: Loadout,
    /// What the orchestrator of a child is to be told of how it was opened.
    pub notice: Vec<String>,
}

/// Shared by both doors.
#[derive(Clone)]
pub struct Core {
    pub handle: Handle,
    pub pool: SqlitePool,
    pub work: Work,
}

pub fn times_of(settings: &Settings) -> Times {
    let signed = |d: Duration| SignedDuration::try_from(d).unwrap_or(SignedDuration::MAX);
    Times {
        first_wait: signed(settings.first_wait),
        longest_wait: signed(settings.longest_wait),
        give_up_after: signed(settings.give_up_after),
    }
}

/// How long a stop or a clear is waited for to be taken by its run (told by the run, as a fact of its worker), on ctxloom's clock.
pub const CLEAR_WAIT: Duration = Duration::from_secs(5);

impl Core {
    pub fn new(handle: Handle, pool: SqlitePool, work: Work) -> Core {
        Core { handle, pool, work }
    }

    pub fn shop(&self) -> Option<Arc<Shop>> {
        self.handle.shop()
    }

    pub async fn facts(&self, worker: &str) -> Result<WorkerFacts, Unreadable> {
        let shop = self.shop().ok_or_else(|| Unreadable {
            why: "the daemon has not started".to_owned(),
        })?;
        Ok(WorkerFacts::of(&events(&shop, &cover(worker)).await?))
    }

    /// The answer to a clear waits until the run has taken it: its record holds the clear and the run told its worker that it took it
    /// (`ClearTaken`), or the run ended (a clear is the end of the run). Nothing that happens after the answer (a turn that ends, a
    /// message that waits) can then overtake it. The run is not asked here: the clear is carried to it by the worker's own record, and
    /// what comes back is a fact. `false`: the run did not tell within [`CLEAR_WAIT`] of ctxloom's clock; the clear is recorded in the
    /// worker and is carried to the run all the same.
    pub async fn clear_taken(&self, run: &str) -> bool {
        self.taken(run, |facts, run| facts.clear_taken.contains(run))
            .await
    }

    /// The answer to a stop waits until the run has taken it (`StopTaken` is in the worker's record), or the run ended, so that nothing
    /// that happens after the answer (a turn that ends, a message that waits) can overtake the stop: it is the last word. As
    /// [`Core::clear_taken`]; `false`: the run did not tell within [`CLEAR_WAIT`], the stop is recorded in the worker, and its force
    /// ends the agent all the same.
    pub async fn stop_taken(&self, run: &str) -> bool {
        self.taken(run, |facts, run| facts.stop_taken.contains(run))
            .await
    }

    /// Waits for the worker's record to say `took` of `run`, or for the run's end, up to [`CLEAR_WAIT`] of ctxloom's clock. Subscribed
    /// first, looked at second, waited for third: a fact in between is not missed.
    async fn taken(&self, run: &str, took: fn(&WorkerFacts, &str) -> bool) -> bool {
        let clock = self.work.outside.clock.clone();
        let now = clock.now();
        let until = now.checked_add(CLEAR_WAIT).unwrap_or(now);
        let worker = crate::work::worker_of(run);
        let mut told = self.work.ends();
        loop {
            match self.facts(worker).await {
                Ok(facts) if took(&facts, run) || facts.ended.contains(run) => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
            tokio::select! {
                changed = told.changed() => {
                    if changed.is_err() {
                        return false;
                    }
                }
                () = clock.sleep_until(until) => return false,
            }
        }
    }

    /// Makes the table of the calls, if there is none.
    pub async fn create(pool: &SqlitePool) -> Result<(), sqlx::Error> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS calls (call TEXT PRIMARY KEY, worker TEXT NOT NULL UNIQUE, attempt INTEGER NOT NULL)",
        )
        .execute(pool)
        .await
        .map(|_| ())
    }

    /// The name a call opens a worker under: the one it had, or a new one made from the call that no worker has. A name is never
    /// used twice, and a repeat of a call finds its own.
    async fn name_of(
        &self,
        call: &str,
        attempt: Option<u32>,
    ) -> Result<(String, u32), sqlx::Error> {
        let had: Option<(String, i64)> =
            sqlx::query_as("SELECT worker, attempt FROM calls WHERE call = ?")
                .bind(call)
                .fetch_optional(&self.pool)
                .await?;
        let tried = u32::try_from(had.as_ref().map_or(0, |h| h.1)).unwrap_or(0);
        if let (Some((worker, _)), None) = (&had, attempt) {
            return Ok((worker.clone(), tried));
        }
        let next = attempt.unwrap_or(0);
        let taken: BTreeSet<String> = sqlx::query_scalar("SELECT name FROM worker_list")
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .chain(
                sqlx::query_scalar::<_, String>("SELECT worker FROM calls")
                    .fetch_all(&self.pool)
                    .await?,
            )
            .collect();
        let input = format!("{call}/{next}");
        let name = self
            .work
            .outside
            .names
            .make(input.as_bytes(), &|candidate| taken.contains(candidate))
            .or_else(|| {
                name_for(
                    input.as_bytes(),
                    &NameOptions::default(),
                    HashSize::Bits64,
                    |candidate| taken.contains(candidate),
                )
                .ok()
            })
            .unwrap_or_else(|| {
                format!(
                    "worker-{}",
                    uuid::Uuid::new_v5(&IDS, input.as_bytes()).simple()
                )
            });
        sqlx::query(
            "INSERT INTO calls (call, worker, attempt) VALUES (?, ?, ?)
             ON CONFLICT(call) DO UPDATE SET worker = excluded.worker, attempt = excluded.attempt",
        )
        .bind(call)
        .bind(&name)
        .bind(i64::from(next))
        .execute(&self.pool)
        .await?;
        Ok((name, next))
    }

    fn unavailable(why: impl ToString) -> Denied {
        Denied::Unavailable(why.to_string())
    }

    /// A child's start holds its orchestrator's family gate for reading until its worker is on record (see `closing`).
    async fn child_gate(&self, opening: &Opening) -> Option<tokio::sync::OwnedRwLockReadGuard<()>> {
        match opening {
            Opening::Child { orchestrator, .. } => {
                Some(self.work.family(orchestrator).read_owned().await)
            }
            _ => None,
        }
    }

    /// The folder whose library a worker's role is read from: the one the person's command ran in. A child reads that of the folder
    /// where its orchestrator was started, with the edits there that are not committed, and not that of its own worktree (a grandchild
    /// too: the orchestrator's own is what its opening recorded); sent to another project, that project's. [inferred]
    /// The role as it is admitted for this opening, and the folder whose library it was read from.
    async fn admit_for(
        &self,
        role: &str,
        opening: &Opening,
    ) -> Result<(PathBuf, Admitted), Denied> {
        let folder = self.library_folder_of(opening).await;
        let degraded = opening.degraded();
        let config = &self.work.outside.config;
        let mut admitted = config.admit_degraded(role, &folder, degraded)?;
        // The prompts are judged from the settings the program will run with, the one reading of them, not from a flag beside them.
        admitted.prompts_off = config.prompts_off(admitted.role.settings.as_deref());
        Ok((folder, admitted))
    }

    async fn library_folder_of(&self, opening: &Opening) -> PathBuf {
        match opening {
            Opening::Terminal { directory, .. } | Opening::OneOff { directory } => {
                directory.clone()
            }
            Opening::Child {
                directory: Some(directory),
                ..
            } => directory.clone(),
            Opening::Child {
                orchestrator,
                directory: None,
                ..
            } => match self.facts(orchestrator).await {
                Ok(facts) if facts.opened => PathBuf::from(facts.library_folder()),
                _ => PathBuf::new(),
            },
        }
    }

    /// What the library says of the folder where a child will work: the notes of a start there, which the admission of the role alone
    /// cannot see (a worktree whose files are too many to be read). The opening's own notes stand for what is no child, and where the role
    /// cannot be admitted for that folder now.
    async fn notes_where_it_works(
        &self,
        (role, library_folder, folder): (&str, &std::path::Path, &str),
        opening: &Opening,
        admitted: &Admitted,
    ) -> Vec<String> {
        let config = &self.work.outside.config;
        match opening {
            Opening::Child { .. } => config
                .admit_working(
                    role,
                    library_folder,
                    std::path::Path::new(folder),
                    opening.degraded(),
                )
                .map_or_else(|_| admitted.notes.clone(), |a| a.notes),
            _ => admitted.notes.clone(),
        }
    }

    /// Opens a worker under a call: once, however often the call is repeated. A call whose worker is open (and perhaps closed since)
    /// is answered from the worker's record: no tree is made and no command is sent. A tree is given back only if this call made it,
    /// which is when the name was free: the folder of a name that is taken is its owner's.
    pub async fn open(
        &self,
        call: &str,
        role: &str,
        opening: Opening,
        task: Option<Text>,
    ) -> Result<Opened, Denied> {
        let _gate = self.child_gate(&opening).await;
        let _one = self.work.one_at_a_time(call).await;
        let settings = self.work.outside.config.times()?;
        let shop = self
            .handle
            .shop()
            .ok_or_else(|| Self::unavailable("the daemon has not started"))?;
        let (mut name, mut attempt) = self.name_of(call, None).await.map_err(Self::unavailable)?;
        // A name is written down for one call before its worker is asked for, and no other call gets it. So a worker of this name was
        // opened by this call, also when the daemon was killed before it could say so.
        let facts = self.facts(&name).await?;
        if facts.opened {
            // The same call with the same words is the same worker; with others it is refused, and nothing is answered from the record.
            let task_differs = task.as_ref().is_some_and(|task| {
                facts
                    .texts
                    .iter()
                    .find(|t| t.id == call)
                    .is_some_and(|t| t.text != task.text)
            });
            if facts.loadout.role != role || task_differs {
                return Err(Denied::IdUsed(unscoped(call).to_owned()));
            }
            return Ok(opened_from(&facts));
        }
        let (library_folder, admitted) = self.admit_for(role, &opening).await?;
        limits::check(limits::GUIDANCE, admitted.guidance.len())?;
        if let Some(task) = &task {
            limits::check(limits::TASK, task.text.len())?;
        }
        loop {
            let (worktree, folder, branch, notice) = self.place(&name, &opening, &admitted).await?;
            self.work.outside.moments.reached(TREE_MADE);
            let mut loadout = loadout_of(
                &admitted,
                &folder,
                &branch,
                &library_folder.display().to_string(),
            );
            let notes_here = self
                .notes_where_it_works((role, &library_folder, &folder), &opening, &admitted)
                .await;
            loadout.notes = child_notes(&opening, &name, &notice, &admitted, &notes_here);
            let (kind, orchestrator, title) = kind_of(&opening);
            let sent = worker::domain::WorkerClient::new(shop.clone())
                .open_worker(root(&name))
                .name(name.clone())
                .kind(kind)
                .orchestrator(orchestrator)
                .loadout(loadout.clone())
                .task(
                    task.clone()
                        .unwrap_or_else(|| text_of("", "", Way::Wake, "")),
                )
                .title(title)
                .worktree(worktree)
                .role_found(true)
                .prompts_off_allowed(settings.allow_prompts_off_on_host)
                .times(times_of(&settings))
                .send_with(
                    SendOptions::new(command_id(call, &name), LIMIT)
                        .wait_for([worker_list::WORKER_LIST]),
                )
                .await
                .map_err(Self::unavailable)?;
            match sent {
                Answer::Accepted(_) => {
                    return Ok(Opened {
                        run: run_id(&name, 1),
                        name,
                        admitted: admitted.clone(),
                        loadout,
                        notice: [notice, notes_here.clone()].concat(),
                    });
                }
                Answer::Refused(OpenWorkerRefuses::NameTaken(_)) => {
                    // Raced for the name: the tree of it is the other worker's, and stays.
                    (name, attempt) = self
                        .name_of(call, Some(attempt + 1))
                        .await
                        .map_err(Self::unavailable)?;
                }
                Answer::Refused(refused) => {
                    // The worker was not opened, and the name was free: the tree is the one this call made.
                    self.give_back(&name).await;
                    return Err(match refused {
                        OpenWorkerRefuses::NameTaken(_) => unreachable!("answered above"),
                        OpenWorkerRefuses::NoSuchRole(r) => Denied::NoSuchRole(r.role),
                        OpenWorkerRefuses::NoContainer(r) => Denied::NoContainer(r.role),
                        OpenWorkerRefuses::PromptsOff(r) => Denied::PromptsOff(r.role),
                        OpenWorkerRefuses::NoOrchestrator(r) => Denied::NoOrchestrator(r.name),
                        OpenWorkerRefuses::NoWorktree(r) => Denied::NoWorktree(r.name),
                        OpenWorkerRefuses::BadName(r) => {
                            Self::unavailable(format!("bad name {}", r.name))
                        }
                    });
                }
            }
        }
    }

    /// Where the worker works: its folder and branch, the record of it, and what its orchestrator is to be told.
    async fn place(
        &self,
        name: &str,
        opening: &Opening,
        admitted: &Admitted,
    ) -> Result<(Worktree, String, String, Vec<String>), Denied> {
        let Opening::Child {
            orchestrator,
            directory,
            ..
        } = opening
        else {
            let (Opening::Terminal { directory, .. } | Opening::OneOff { directory }) = opening
            else {
                unreachable!("an opening is a terminal, a one-off request or a child")
            };
            let folder = directory.display().to_string();
            let record = Worktree {
                record: WorktreeRecord::Without(Without {
                    why: Why::Terminal,
                    folder: folder.clone(),
                }),
            };
            return Ok((record, folder, String::new(), Vec::new()));
        };
        let chief = self.facts(orchestrator).await?;
        if !chief.opened {
            return Err(Denied::NoOrchestrator(orchestrator.clone()));
        }
        if chief.closing || chief.closed {
            return Err(Denied::OrchestratorClosed(orchestrator.clone()));
        }
        let from = directory
            .clone()
            .unwrap_or_else(|| PathBuf::from(chief.folder()));
        let placement = match admitted.role.same_folder {
            true => Placement::SameFolder,
            false => Placement::OwnTree,
        };
        let site = tree_ports::WorkerSite {
            worker: name.to_owned(),
            orchestrator_dir: from.clone(),
            trees_dir: self.work.outside.layout.trees_dir(),
        };
        let trees = self.work.outside.trees.clone();
        let made = tokio::task::spawn_blocking(move || trees.make(&site, placement))
            .await
            .map_err(Self::unavailable)?;
        let answer = made.map_err(|_| Denied::NoWorktree(name.to_owned()))?;
        Ok(match answer {
            TreeAnswer::Tree(tree) => {
                let folder = tree.work_dir.display().to_string();
                let mut notice = Vec::new();
                if !tree.left_out.is_empty() {
                    notice.push(format!(
                        "changes in your folder that are not committed are not in the folder of {name}: {}",
                        tree.left_out.join(", ")
                    ));
                }
                let record = Worktree {
                    record: WorktreeRecord::Made(Made {
                        folder: folder.clone(),
                        branch: tree.branch.clone(),
                        first_commit: tree.base,
                        left_out: tree.left_out,
                    }),
                };
                (record, folder, tree.branch, notice)
            }
            TreeAnswer::NoTree(why) => {
                let (why, said) = match why {
                    NoTree::RoleSaysSameFolder => {
                        (Why::RoleSaysSameFolder, "its role says the same folder")
                    }
                    _ => (Why::NoVersionControl, "the project has no version control"),
                };
                let folder = from.display().to_string();
                let notice = vec![format!("{name} works in your folder: {said}")];
                let record = Worktree {
                    record: WorktreeRecord::Without(Without {
                        why,
                        folder: folder.clone(),
                    }),
                };
                (record, folder, String::new(), notice)
            }
        })
    }

    /// A tree that was made for a worker that was not opened goes again; its branch stays. Nothing is lost: it has not been worked in.
    async fn give_back(&self, name: &str) {
        let site = site_of(&self.work, name);
        if let Err(why) = self.work.close_tree(site).await {
            self.work.log(
                "the worktree of a worker that was not opened could not be given back",
                why,
            );
        }
    }
}

/// What kind of worker an opening makes, who its orchestrator is, and its title.
fn kind_of(opening: &Opening) -> (Kind, String, String) {
    match opening {
        Opening::Terminal { title, .. } => (Kind::Terminal, String::new(), title.clone()),
        Opening::OneOff { .. } => (Kind::OneOff, String::new(), String::new()),
        Opening::Child {
            orchestrator,
            title,
            ..
        } => (Kind::Child, orchestrator.clone(), title.clone()),
    }
}

/// What the orchestrator of the child `name` is told of how it was opened, one thing to a line.
/// Kept with the child, so that the answer of its orchestrator's tool is the same when the call is repeated.
fn child_notes(
    opening: &Opening,
    name: &str,
    notice: &[String],
    admitted: &Admitted,
    said: &[String],
) -> Vec<String> {
    if !matches!(opening, Opening::Child { .. }) {
        return Vec::new();
    }
    let mut notes = [notice, said].concat();
    if admitted.prompts_off {
        notes.push(format!(
            "{name} runs with its permission prompts off: the setting allows it on the host"
        ));
    }
    notes
}

/// What a run is launched with, as the worker records it.
pub fn loadout_of(
    admitted: &Admitted,
    folder: &str,
    branch: &str,
    library_folder: &str,
) -> Loadout {
    let role = &admitted.role;
    Loadout {
        role: role.name.clone(),
        program: role.program.clone(),
        model: role.model.clone(),
        effort: role.effort.clone(),
        settings: role.settings.clone().unwrap_or_default(),
        guidance: admitted.guidance.clone(),
        fragments: admitted.fragments.clone(),
        items: admitted.items.iter().map(crate::items::record).collect(),
        place: "host".to_owned(),
        folder: folder.to_owned(),
        branch: branch.to_owned(),
        prompts_on: !admitted.prompts_off,
        ways: Vec::new(),
        library_folder: library_folder.to_owned(),
        library_home: admitted.library_home.clone(),
        trusted: admitted.trusted,
        notes: Vec::new(),
    }
}

/// The text of a message as the worker takes it.
pub fn text_of(id: &str, text: &str, way: Way, from: &str) -> Text {
    Text {
        id: id.to_owned(),
        text: text.to_owned(),
        way,
        from: from.to_owned(),
        retry: false,
    }
}

/// Whether the command that sent a message woke the worker: it brought a run.
pub fn woke(events: &[WorkerEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, WorkerEvent::RunWished(_)))
}

/// What a worker answers to a message: the events that it made, or why not.
pub type Delivered = Answer<angzarr_embedded::Accepted<WorkerEvent>, SendToWorkerRefuses>;

impl Core {
    /// Whether a text may be sent to a worker: not over the limit of one text, and not making what waits for the worker more than the
    /// limit of what waits together. Asked before anything is recorded. A text whose id the worker holds is a repeat of one it
    /// accepted, and is not counted again. A race between two senders may let the sum go a little over, which the bus does not mind.
    pub async fn fits(&self, to: &str, text: &Text) -> Result<(), Denied> {
        limits::check(limits::MESSAGE, text.text.len())?;
        let facts = self.facts(to).await?;
        if !facts.opened {
            return Ok(());
        }
        if let Some(had) = facts.texts.iter().find(|t| t.id == text.id) {
            return match (&had.text, had.way) == (&text.text, text.way) {
                true => Ok(()),
                false => Err(Denied::IdUsed(unscoped(&text.id).to_owned())),
            };
        }
        limits::check_waiting(facts.waiting_bytes() + text.text.len())?;
        Ok(())
    }

    /// A message to a worker, from the person or from an agent: one command under the call's id, so that a repeat adds nothing.
    pub async fn send(
        &self,
        call: &str,
        to: &str,
        text: Text,
        caller: Caller,
    ) -> Result<Delivered, String> {
        let shop = self.shop().ok_or("the daemon has not started")?;
        let settings = self
            .work
            .outside
            .config
            .times()
            .map_err(|refusal| format!("{refusal:?}"))?;
        worker::domain::WorkerClient::new(shop)
            .send_to_worker(root(to))
            .text(text)
            .caller(caller)
            .times(times_of(&settings))
            .send(command_id(call, &format!("send/{to}")), LIMIT)
            .await
            .map_err(|e| e.to_string())
    }
}

/// An opened worker, as its record says it: what the role was, as it was recorded. For a call that is repeated.
pub fn opened_from(facts: &WorkerFacts) -> Opened {
    let loadout = facts.loadout.clone();
    let admitted = Admitted {
        role: worker_ports::Role {
            name: loadout.role.clone(),
            program: loadout.program.clone(),
            model: loadout.model.clone(),
            effort: loadout.effort.clone(),
            settings: (!loadout.settings.is_empty()).then(|| loadout.settings.clone()),
            same_folder: false,
            place: worker_ports::Place::Host,
        },
        guidance: loadout.guidance.clone(),
        prompts_off: !loadout.prompts_on,
        fragments: loadout.fragments.clone(),
        items: loadout
            .items
            .iter()
            .filter_map(crate::items::item)
            .collect(),
        library_home: loadout.library_home.clone(),
        trusted: loadout.trusted,
        notes: Vec::new(),

        denied: Vec::new(),
        whole: Vec::new(),
    };
    Opened {
        name: facts.name.clone(),
        run: run_id(&facts.name, 1),
        admitted,
        notice: loadout.notes.clone(),
        loadout,
    }
}
