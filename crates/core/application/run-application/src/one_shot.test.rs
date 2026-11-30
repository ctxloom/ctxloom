//! The one-shot over the real aggregates in an in-memory store, with the
//! plan, the project, the names and the engine scripted.

use exit_code::{Exit, ExitClass};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::testing::MemoryStore;
use angzarr_embedded::v1::{event_page, CommandBook, Cover, EventPage};
use angzarr_embedded::{Answered, Catalog, CommandBookExt, Failure, Rejected, StoreError};
use coded_diagnostic::{Diagnostic, Report};
use library_application::{
    AppError as PlanError, DryRun, FindingRow, Flags, Notice, Outcome, Previewed, RunRequest,
};
use ports::{Names, Project, ProjectIdentity};
use run_launcher::fakes::{
    names as event_names, run_events, session_events, Credentialed, MemoryRecords, ScriptedEngine,
    ScriptedRunner, TestEdge,
};
use run_launcher::{Launcher, RunLockTable};
use run_ports::{
    Arrival, Credentials, Edge, FailureClass, Limits, LinkState, LoginLinks, RecordsError,
    TurnOutcome, Unserved,
};
use runs_application::{AppError as CoreError, Enqueuer};

use crate::{Core, OneShot, Parts, Place, Planner, RunError, Runs};

/// The edge the use cases see, over the test edge, with two ways to be
/// unfaithful that a test turns on: a run stream shown without its end, and a
/// claim of a name answered as the release of a name nobody holds (a refusal
/// that is not the name being taken).
#[derive(Default)]
struct Seen {
    edge: Arc<TestEdge>,
    hide_end: AtomicBool,
    claims_refused: AtomicBool,
    /// A session's mint refused (its harp sent as one no session may have),
    /// after its name was claimed.
    mint_refused: AtomicBool,
    /// The claims of a name that were made.
    claims: AtomicUsize,
    /// Every command and fact handled, in the order they happened (ruling
    /// 73f's order).
    timeline: Timeline,
    /// The last run command sent, decoded: what an enqueue was judged on.
    enqueued: Mutex<Option<runs::EnqueueRun>>,
    /// The session's loadout refused (sent to a stream no domain serves):
    /// the launch must fail, never go on without it.
    loadout_refused: AtomicBool,
    /// Where the run's end fact is held, when a test forces what lies between
    /// the engine's exit and that fact.
    hold_end: Mutex<Option<Arc<HoldEnd>>>,
}

/// A gate on the end fact: `reached` says the host is about to record it and
/// waits there until the test `release`s it.
#[derive(Default)]
struct HoldEnd {
    /// The facts it holds the host at; none: the run's end.
    at: Vec<&'static str>,
    reached: AtomicBool,
    release: tokio::sync::Notify,
}

/// What happened, in order, across the edge (`EnqueueRun refused`,
/// `MintSession`, ...) and the locks taken and let go (`run-lock`,
/// `lock <harp>`, ...).
type Timeline = Arc<Mutex<Vec<String>>>;

/// The timeline without the locks: what crossed the edge.
fn edge_timeline(rig: &Rig) -> Vec<String> {
    rig.timeline
        .lock()
        .unwrap()
        .iter()
        .filter(|t| !(t.starts_with("lock ") || t.starts_with("unlock ") || t.starts_with("run-")))
        .cloned()
        .collect()
}

/// The payload type a book carries, by its short name.
fn sent(book: &CommandBook) -> String {
    use angzarr_embedded::v1::command_page::Body;
    let url = match book.page.as_ref().and_then(|p| p.body.as_ref()) {
        Some(Body::Command(command)) => command
            .payload
            .as_ref()
            .map(|any| any.type_url.clone())
            .unwrap_or_default(),
        Some(Body::Fact(fact)) => fact
            .payload
            .as_ref()
            .map(|any| any.type_url.clone())
            .unwrap_or_default(),
        None => String::new(),
    };
    url.rsplit('.').next().unwrap_or_default().to_string()
}

impl Seen {
    /// The host at its end fact: held there while a test holds it.
    async fn held(&self, what: &str) {
        let hold = self.hold_end.lock().unwrap().clone();
        let ends = ["RecordRunExited", "RecordLaunchFailed"];
        if let Some(hold) = hold.filter(|hold| match hold.at.is_empty() {
            true => ends.contains(&what),
            false => hold.at.contains(&what),
        }) {
            self.timeline.lock().unwrap().push("end held".to_string());
            hold.reached.store(true, Ordering::SeqCst);
            hold.release.notified().await;
        }
    }
}

impl Edge for Seen {
    async fn serve(&self, book: CommandBook, arrival: Arrival) -> Result<Answered, Unserved> {
        let what = sent(&book);
        self.held(&what).await;
        let answered = self.edge.serve(book, arrival).await;
        if answered.is_ok() {
            self.timeline.lock().unwrap().push(what);
        }
        answered
    }

    async fn handle(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        let names = book
            .cover
            .as_ref()
            .is_some_and(|c| c.domain == sessions::NAMES_DOMAIN);
        if names {
            self.claims.fetch_add(1, Ordering::SeqCst);
        }
        let what = sent(&book);
        if let Some(angzarr_embedded::v1::command_page::Body::Command(command)) =
            book.page.as_ref().and_then(|p| p.body.as_ref())
        {
            use angzarr_embedded::Payload;
            if let Some(Ok(runs::RunCommand::EnqueueRun(enqueue))) =
                command.payload.as_ref().map(runs::RunCommand::from_any)
            {
                *self.enqueued.lock().unwrap() = Some(enqueue);
            }
        }
        if what == "RecordLoadout" && self.loadout_refused.load(Ordering::SeqCst) {
            let mut book = book;
            if let Some(cover) = book.cover.as_mut() {
                cover.domain = "no-such-domain".to_string();
            }
            return self.edge.handle(book).await;
        }
        if self.mint_refused.load(Ordering::SeqCst) {
            use angzarr_embedded::Payload;
            if let Some(angzarr_embedded::v1::command_page::Body::Command(command)) =
                book.page.as_ref().and_then(|p| p.body.as_ref())
            {
                if let Some(Ok(sessions::SessionCommand::MintSession(mut mint))) = command
                    .payload
                    .as_ref()
                    .map(sessions::SessionCommand::from_any)
                {
                    mint.harp = "a/b".to_string();
                    let mint = sessions::SessionCommand::from(mint);
                    return self
                        .edge
                        .handle(CommandBook::command_of(
                            book.cover.unwrap_or_default(),
                            &mint,
                        ))
                        .await;
                }
            }
        }
        if names && self.claims_refused.load(Ordering::SeqCst) {
            let release = sessions::NameClaimCommand::from(sessions::ReleaseName {
                session: "none".to_string(),
            });
            return self
                .edge
                .handle(CommandBook::command_of(
                    book.cover.unwrap_or_default(),
                    &release,
                ))
                .await;
        }
        self.held(&what).await;
        let answered = self.edge.handle(book).await;
        let outcome = if answered.is_ok() { "" } else { " refused" };
        self.timeline
            .lock()
            .unwrap()
            .push(format!("{what}{outcome}"));
        answered
    }

    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        let mut pages = self.edge.events(cover, from).await?;
        if self.hide_end.load(Ordering::SeqCst) {
            pages.retain(|page| {
                !matches!(&page.body, Some(event_page::Body::Event(any))
                    if any.type_url.ends_with(".RunEnded"))
            });
        }
        Ok(pages)
    }
}

struct TestCore(Arc<Seen>);

impl Core for TestCore {
    type Edge = Seen;
    type Store = MemoryStore;

    fn edge(&self) -> Arc<Seen> {
        Arc::clone(&self.0)
    }
    fn store(&self) -> &MemoryStore {
        &self.0.edge.store
    }
    fn catalog(&self) -> &Catalog {
        self.0.edge.catalog()
    }
}

/// What the library would plan, scripted.
struct ScriptedPlan {
    prompt: String,
    backend: String,
    fatal: Vec<FindingRow>,
    model: String,
    effort: String,
    permissions: Option<String>,
    drive: library_application::Drive,
    error: Option<fn() -> PlanError>,
    asked: Arc<Mutex<Vec<RunRequest>>>,
    axis: String,
    agent: String,
    untrusted: Vec<String>,
}

impl Planner for ScriptedPlan {
    fn plan(&self, _: &Flags, request: &RunRequest) -> Outcome<Previewed> {
        self.asked.lock().unwrap().push(request.clone());
        let notices = vec![Notice::text(
            "a finding the plan proceeded past".to_string(),
        )];
        if let Some(error) = self.error {
            return Outcome {
                result: Err(error()),
                notices,
            };
        }
        let plan = DryRun {
            agent: self.agent.clone(),
            workspace: String::new(),
            runtime: String::new(),
            engine: self.backend.clone(),
            profiles: vec!["dev".to_string()],
            fragments: vec!["demo#fragments/example".to_string()],
            context: "THE-CONTEXT".to_string(),
            tokens: 0,
            prompt: self.prompt.clone(),
            findings: Vec::new(),
            // The flag, else the "config's" default, as the library settles it.
            axes: (
                if request.workspace.is_empty() {
                    self.axis.clone()
                } else {
                    request.workspace.clone()
                },
                "host".to_string(),
            ),
            model: self.model.clone(),
            effort: self.effort.clone(),
            permissions: self.permissions.clone(),
            drive: self.drive.clone(),
            settings: None,
            settings_agent: String::new(),
            surfaces: surface_ports::Inputs {
                deny_tools: vec!["PLANNED-DENY".to_string()],
                ..Default::default()
            },
            untrusted: self.untrusted.clone(),
            dotenv: Default::default(),
        };
        Outcome {
            result: Ok(Previewed {
                plan,
                fatal: self.fatal.clone(),
            }),
            notices,
        }
    }
}

struct FixedProject(Option<Report>);

impl ProjectIdentity for FixedProject {
    fn for_write(&mut self, _: Option<&str>) -> Result<Project, Report> {
        match self.0.take() {
            Some(report) => Err(report),
            None => Ok(Project {
                id: "calm-otter".to_string(),
                root: Some("/work/proj".to_string()),
                store: "/h/.ctxloom/projects/calm-otter/ctxloom.db".into(),
            }),
        }
    }
    fn for_read(&mut self, _: Option<&str>) -> Result<Option<Project>, Report> {
        Ok(None)
    }
    fn every_project(&mut self) -> Result<Vec<Project>, Report> {
        Ok(Vec::new())
    }
    fn rootless_directory(&mut self) -> Result<Option<String>, Report> {
        Ok(None)
    }
}

struct ScriptedNames(VecDeque<String>);

impl Names for ScriptedNames {
    fn task_id(&mut self) -> String {
        unreachable!("a run names a project-shaped session")
    }
    fn task_id_for(&mut self, _: &str, _: u64) -> String {
        unreachable!("a run names a project-shaped session")
    }
    fn project_id(&mut self) -> String {
        self.0.pop_front().expect("a name was scripted")
    }
}

/// The session locks, in memory: each hold and each let-go is said on the
/// timeline (`lock <harp>`, `unlock <harp>`) with how many launches the runner
/// had seen by then, so a test reads the order off the run, never waits.
#[derive(Clone, Default)]
struct Locks {
    timeline: Timeline,
    runner: Option<ScriptedRunner>,
    /// Each let-go: (harp, launches seen).
    released: Arc<Mutex<Vec<(String, usize)>>>,
    /// Each hold: (harp, launches seen).
    held: Arc<Mutex<Vec<(String, usize)>>>,
    /// A reason every hold is refused, as another process holding it: a
    /// failure after the session is minted and before its engine starts.
    refuse: Option<&'static str>,
}

impl Locks {
    fn launches(&self) -> usize {
        self.runner.as_ref().map_or(0, |r| {
            r.seen.lock().unwrap().len() + r.seen_terminal.lock().unwrap().len()
        })
    }
}

/// A held fake lock: its drop is the let-go.
struct FakeHeld {
    harp: String,
    locks: Locks,
}

impl Drop for FakeHeld {
    fn drop(&mut self) {
        self.locks
            .released
            .lock()
            .unwrap()
            .push((self.harp.clone(), self.locks.launches()));
        self.locks
            .timeline
            .lock()
            .unwrap()
            .push(format!("unlock {}", self.harp));
    }
}

impl session_ports::SessionLock for Locks {
    fn hold(&mut self, harp: &str) -> Result<session_ports::Held, session_ports::LockError> {
        if let Some(reason) = self.refuse {
            return Err(session_ports::LockError::Held(Report::new(reason)));
        }
        self.held
            .lock()
            .unwrap()
            .push((harp.to_string(), self.launches()));
        self.timeline.lock().unwrap().push(format!("lock {harp}"));
        Ok(session_ports::Held::new(FakeHeld {
            harp: harp.to_string(),
            locks: self.clone(),
        }))
    }
}

/// The run locks, in memory: a hold and its let-go are said on the timeline
/// (`run-lock`, `run-unlock`), the let-go with how many launches the runner
/// had seen by then, so a test reads the order off the run.
#[derive(Clone, Default)]
struct RunLocks {
    timeline: Timeline,
    runner: Option<ScriptedRunner>,
    /// Each let-go: the launches seen by then.
    released: Arc<Mutex<Vec<usize>>>,
    /// The harps whose session lock another process holds.
    live: Arc<Mutex<Vec<String>>>,
}

/// The path the fake run lock is at.
const RUN_LOCK: &str = "/home/u/.ctxloom/runs/the-run.lock";

struct FakeRunHeld(RunLocks);

impl Drop for FakeRunHeld {
    fn drop(&mut self) {
        let launches = self.0.runner.as_ref().map_or(0, |r| {
            r.seen.lock().unwrap().len() + r.seen_terminal.lock().unwrap().len()
        });
        self.0.released.lock().unwrap().push(launches);
        self.0
            .timeline
            .lock()
            .unwrap()
            .push("run-unlock".to_string());
    }
}

impl run_ports::RunLocks for RunLocks {
    fn hold_run(&self, _: &str) -> Result<run_ports::HeldLock, run_ports::LockError> {
        self.timeline.lock().unwrap().push("run-lock".to_string());
        Ok(run_ports::HeldLock::new(
            RUN_LOCK.to_string(),
            FakeRunHeld(self.clone()),
        ))
    }

    fn probe(&self, path: &str) -> run_ports::LockProbe {
        match path == FRONTEND_LOCK {
            true => run_ports::LockProbe::Held,
            false => run_ports::LockProbe::Unproven,
        }
    }

    fn session(&self, _: &str, harp: &str) -> run_ports::LockProbe {
        if self.live.lock().unwrap().iter().any(|h| h == harp) {
            run_ports::LockProbe::Held
        } else {
            run_ports::LockProbe::Unproven
        }
    }
}

struct Rig {
    run_locks: RunLocks,
    locks: Locks,
    timeline: Timeline,
    runs: Runs<TestCore, ScriptedRunner, MemoryRecords>,
    edge: Arc<TestEdge>,
    runner: ScriptedRunner,
    records: MemoryRecords,
    asked: Arc<Mutex<Vec<RunRequest>>>,
    links: Links,
}

/// The session directory's link, in memory, shared by every clone.
#[derive(Clone, Default)]
struct Links {
    login: bool,
    held: Arc<Mutex<Option<LinkState>>>,
    made: Arc<Mutex<Vec<(String, String, String)>>>,
}

impl LoginLinks for Links {
    fn present(&self, path: &str) -> bool {
        // the file exists wherever the configured source (or the default) puts it
        self.login
            && (path == "/home/u/.claude/.credentials.json" || path == "/home/u/.acme/creds.json")
    }
    fn state(&self, _: &str, _: &str) -> LinkState {
        self.held
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(LinkState::Absent)
    }
    fn link(&mut self, harp: &str, rel: &str, target: &str) -> Result<(), RecordsError> {
        self.made
            .lock()
            .unwrap()
            .push((harp.to_string(), rel.to_string(), target.to_string()));
        Ok(())
    }
    fn copy(&mut self, _: &str, _: &str, _: &str) -> Result<(), RecordsError> {
        unreachable!("no engine of these tests copies its login")
    }
}

struct Script {
    prompt: &'static str,
    backend: &'static str,
    engine: ScriptedEngine,
    runner: ScriptedRunner,
    fatal: Vec<FindingRow>,
    /// The model and effort the plan resolved.
    model: &'static str,
    effort: &'static str,
    /// The permissions document the plan resolved (owner rulings 135, 137).
    permissions: Option<&'static str>,
    /// How the plan says the engine is run.
    drive: library_application::Drive,
    plan_error: Option<fn() -> PlanError>,
    project_error: Option<Report>,
    names: Vec<&'static str>,
    /// What the engine asks for as a credential; none by default.
    credentials: Credentials,
    /// The caller's environment.
    env: Vec<(&'static str, &'static str)>,
    /// Whether the user's login file is there.
    login: bool,
    os: &'static str,
    /// The directory of the running binary.
    program_dir: &'static str,
    /// A reason the session's lock is refused, if it is.
    lock_refuse: Option<&'static str>,
    /// The user's git identity, if known.
    git_user: Option<run_ports::GitUser>,
    /// The workspace the plan settles on (`DryRun.axes.0`), and its agent.
    axis: &'static str,
    agent: &'static str,
    /// How the launcher's workspaces port answers; none: the launcher has
    /// none.
    workspaces: Option<Arc<run_launcher::fakes::ScriptedWorkspaces>>,
    /// The untrusted project settings the plan says the launch reads.
    untrusted: &'static [&'static str],
}

impl Script {
    fn answering() -> Script {
        Script {
            prompt: "THE-PROMPT",
            backend: "fake",
            engine: ScriptedEngine::answering("THE-ANSWER", Some("native-7")),
            runner: ScriptedRunner::exits(0),
            fatal: Vec::new(),
            model: "",
            effort: "",
            permissions: None,
            drive: Default::default(),
            plan_error: None,
            project_error: None,
            names: vec!["amber-swift-owl", "calm-quiet-fox", "wild-brave-elk"],
            credentials: Credentials::default(),
            env: vec![("PATH", "/bin"), ("HOME", "/home/u")],
            login: true,
            os: "linux",
            program_dir: "/opt/ctxloom/bin",
            lock_refuse: None,
            git_user: None,
            axis: "",
            agent: "",
            workspaces: None,
            untrusted: &[],
        }
    }
}

/// The harp the composition root named the run's project with (slice 2 M1).
const PROJECT_HARP: &str = "calm-quiet-heron";

/// Where the scripted run is, its user's home the one the composition root
/// resolves from the script's environment on unix.
fn place(script: &Script) -> Place {
    Place {
        project_dir: "/work/proj".to_string(),
        project_harp: PROJECT_HARP.to_string(),
        output_root: "/home/u/Documents/ctxloom/proj".to_string(),
        program_dir: script.program_dir.to_string(),
        user_home: script
            .env
            .iter()
            .find(|(name, _)| *name == "HOME")
            .map(|(_, home)| home.to_string()),
        worktrees: WORKTREES.to_string(),
    }
}

/// The project's checkouts directory the scripted run is told.
const WORKTREES: &str = "/h/.ctxloom/worktrees/calm-otter";

/// The launcher, placing worktrees through the script's workspaces, if any.
fn placing_through(
    launcher: Launcher<Seen, ScriptedRunner, MemoryRecords>,
    workspaces: Option<Arc<run_launcher::fakes::ScriptedWorkspaces>>,
) -> Launcher<Seen, ScriptedRunner, MemoryRecords> {
    match workspaces {
        Some(workspaces) => launcher.with_workspaces(workspaces),
        None => launcher,
    }
}

fn rig(script: Script) -> Rig {
    let place = place(&script);
    let edge = Arc::new(TestEdge::new());
    let records = MemoryRecords::default();
    let claims = Arc::new(RunLockTable::new());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let timeline = Timeline::default();
    let seen = Arc::new(Seen {
        edge: Arc::clone(&edge),
        timeline: Arc::clone(&timeline),
        ..Seen::default()
    });
    let links = Links {
        login: script.login,
        ..Links::default()
    };
    let launcher = Launcher::new(
        Arc::clone(&seen),
        script.runner.clone(),
        records.clone(),
        vec![Arc::new(Credentialed(script.engine, script.credentials))],
        Arc::clone(&claims),
        Arc::new(run_ports::TestSealing),
        Limits::new(std::time::Duration::from_secs(5)),
    )
    .on_os(script.os)
    .deferring_ends();
    let launcher = placing_through(launcher, script.workspaces.clone());
    let run_locks = RunLocks {
        timeline: Arc::clone(&timeline),
        runner: Some(script.runner.clone()),
        ..RunLocks::default()
    };
    let locks = Locks {
        timeline: Arc::clone(&timeline),
        runner: Some(script.runner.clone()),
        refuse: script.lock_refuse,
        ..Locks::default()
    };
    let runs = Runs::new(Parts {
        core: TestCore(Arc::clone(&seen)),
        planner: Box::new(ScriptedPlan {
            prompt: script.prompt.to_string(),
            backend: script.backend.to_string(),
            fatal: script.fatal,
            model: script.model.to_string(),
            effort: script.effort.to_string(),
            permissions: script.permissions.map(ToString::to_string),
            drive: script.drive.clone(),
            error: script.plan_error,
            asked: Arc::clone(&asked),
            axis: script.axis.to_string(),
            agent: script.agent.to_string(),
            untrusted: script.untrusted.iter().map(ToString::to_string).collect(),
        }),
        identity: Box::new(FixedProject(script.project_error)),
        names: Box::new(ScriptedNames(
            script.names.iter().map(|n| n.to_string()).collect(),
        )),
        enqueuer: Enqueuer::new(Arc::clone(&seen)),
        launcher,
        dirs: Box::new(records.clone()),
        claims,
        sealing: Arc::new(run_ports::TestSealing),
        place,
        env: script
            .env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        links: Box::new(links.clone()),
        os: script.os.to_string(),
        locks: Box::new(locks.clone()),
        run_locks: Arc::new(run_locks.clone()),
        git_user: script.git_user.clone(),
    });
    Rig {
        run_locks,
        locks,
        timeline,
        runs,
        edge,
        runner: script.runner,
        records,
        asked,
        links,
    }
}

fn ask() -> OneShot {
    OneShot::default()
}

// Owner ruling 112: the engine's HOME is its session home, which the run seeds
// with the user's git identity, so a commit its tools make has an author.
#[tokio::test]
async fn the_session_home_is_seeded_with_the_users_git_identity() {
    let user = run_ports::GitUser {
        name: "Alice Example".to_string(),
        email: "alice@example.com".to_string(),
    };
    let mut script = Script::answering();
    script.git_user = Some(user.clone());
    let mut rig = rig(script);
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(
        rig.records.text(&answer.harp, "home/.gitconfig"),
        run_ports::git_config(&user)
    );
    assert!(rig.records.text(&answer.harp, "home/.gitconfig").is_some());
}

#[tokio::test]
async fn a_one_shot_answers_with_the_engines_reply_on_a_session_of_its_own() {
    let mut rig = rig(Script::answering());
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let answer = done.result.unwrap();
    assert_eq!(answer.answer, "THE-ANSWER");
    assert_eq!(answer.harp, "amber-swift-owl");
    assert_eq!(answer.engine, "fake");
    // Slice 2 B3: the session's stable id is the UUIDv5 of its name.
    assert_eq!(
        answer.session,
        sessions::SessionName::new(PROJECT_HARP, "amber-swift-owl")
            .unwrap()
            .uid()
    );
    // The session was minted on the name, once, and its run ran and ended.
    let events = session_events(&rig.edge, &answer.session).await;
    assert!(events
        .iter()
        .any(|e| matches!(e, sessions::SessionEvent::SessionMinted(m)
        if m.harp == "amber-swift-owl" && m.origin == sessions::Origin::Oneshot
            && m.project_id == "calm-otter" && m.project_dir == "/work/proj"
            && m.output_dir == "/home/u/Documents/ctxloom/proj/amber-swift-owl")));
    assert_eq!(
        event_names(&run_events(&rig.edge, &answer.session).await),
        [
            "RunEnqueued",
            "RunnerAttached",
            "RunnerStarted",
            "TurnStarted",
            "TurnCompleted",
            "RunEnded"
        ]
    );
}

// Owner ruling 2026-11-20: a one-shot journals the grant record a hosted
// child's launch does (what it was permitted), for `session show`.
#[tokio::test]
async fn a_one_shots_run_journals_what_it_was_granted() {
    let mut script = Script::answering();
    script.permissions = Some(r#"{"defaultMode":"plan"}"#);
    let mut rig = rig(script);
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let enqueued = rig.runs.core.0.enqueued.lock().unwrap().clone().unwrap();
    let grant = enqueued.grant.expect("the run carries its grant");
    assert_eq!(grant.mcp_servers, ["ctxloom"]);
    assert_eq!(grant.permissions, r#"{"defaultMode":"plan"}"#);
}

// P3 (owner ruling 2026-11-25): the grant is journaled for a terminal
// session too, as a child's and a one-shot's are (it was left unset for the
// human's own session). RED: the enqueue still leaves it out.
#[tokio::test]
async fn a_terminal_sessions_run_journals_its_grant_too() {
    let mut rig = rig(Script::answering());
    rig.runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let enqueued = rig.runs.core.0.enqueued.lock().unwrap().clone().unwrap();
    let grant = enqueued.grant.expect("the terminal run carries its grant");
    assert_eq!(grant.mcp_servers, ["ctxloom"]);
}

// Step 8 (D7): a one-shot's engine asks through ctxloom's approval prompt,
// so the daemon that hosts it is told, with where it was placed, the agent it
// was planned for and how long its asks wait; the terminal's is told it is
// one (its asks are her terminal's, S28).
#[tokio::test]
async fn a_placement_tells_the_agent_and_the_approval_timeout_its_asks_take() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let placed = |told: &Arc<Mutex<Vec<crate::Placement>>>| {
        let told = Arc::clone(told);
        Box::new(move |p: &crate::Placement| told.lock().unwrap().push(p.clone())) as crate::Telling
    };
    let mut script = Script::answering();
    script.agent = "dev";
    script.drive.approval_timeout = std::time::Duration::from_secs(90);
    let mut runs = rig(script).runs.telling(placed(&told));
    runs.one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let mut script = Script::answering();
    script.prompt = "";
    script.runner = ScriptedRunner::exits(0);
    let mut runs = rig(script).runs.telling(placed(&told));
    runs.interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let told = told.lock().unwrap();
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(told[0].agent, "dev");
    assert_eq!(told[0].approval_timeout, std::time::Duration::from_secs(90));
    assert!(!told[0].interactive);
    assert!(told[1].interactive);
}

#[tokio::test]
async fn the_engine_is_handed_the_plans_context_and_prompt_and_the_callers_environment() {
    let mut rig = rig(Script::answering());
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let seen = rig.runner.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].stdin, b"THE-PROMPT");
    assert_eq!(seen[0].cwd.as_deref(), Some("/work/proj"));
    assert_eq!(seen[0].env.get("HOME").map(String::as_str), Some("/home/u"));
    assert_eq!(
        rig.records
            .text("amber-swift-owl", "home/ctx.md")
            .as_deref(),
        Some("THE-CONTEXT")
    );
}

// Ruling 87a: the session's events are its record, in the store; nothing of
// them is projected into its directory (no `metadata.json`, no `records/`, no
// transcript, no position). What is left is the session home the engine needs.
#[tokio::test]
async fn the_session_directory_holds_only_the_session_home() {
    for interactive in [false, true] {
        let mut rig = rig(Script::answering());
        if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        } else {
            rig.runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        }
        let names = rig.records.names("amber-swift-owl");
        assert!(
            names.iter().any(|n| n == "home/ctx.md"),
            "the session home is written: {names:?}"
        );
        let projected: Vec<&String> = names.iter().filter(|n| !n.starts_with("home/")).collect();
        assert!(
            projected.is_empty(),
            "interactive={interactive}: nothing but the home: {projected:?}"
        );
    }
}

#[tokio::test]
async fn the_plan_is_asked_with_the_request_and_its_notices_come_back() {
    let mut rig = rig(Script::answering());
    let request = OneShot {
        run: RunRequest {
            profile: "dev".to_string(),
            prompt: "p".to_string(),
            ..RunRequest::default()
        },
        engine: String::new(),
        session: String::new(),
        distill: None,
    };
    let done = rig.runs.one_shot(&Flags::default(), &request).await;
    assert_eq!(rig.asked.lock().unwrap()[0].profile, "dev");
    assert_eq!(done.notices.len(), 1);
}

#[tokio::test]
async fn a_plan_that_is_refused_starts_nothing_and_keeps_its_error() {
    let mut rig = rig(Script {
        plan_error: Some(|| PlanError::AgentExclusive {
            other: "profile".to_string(),
        }),
        ..Script::answering()
    });
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let error = done.result.unwrap_err();
    assert!(matches!(
        &error,
        RunError::Plan(plan) if matches!(**plan, PlanError::AgentExclusive { .. })
    ));
    assert_eq!(error.exit(), Exit::REFUSED);
    assert_eq!(done.notices.len(), 1, "what the plan noticed is still said");
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_fatal_startup_finding_refuses_the_run_before_any_session() {
    let mut rig = rig(Script {
        fatal: vec![FindingRow {
            kind: "profile".to_string(),
            text: "no such bundle".to_string(),
            remedy: String::new(),
            fatal: true,
        }],
        ..Script::answering()
    });
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert_eq!(error.exit(), Exit::FATAL_FINDINGS);
    assert!(matches!(
        &error,
        RunError::Plan(plan) if matches!(**plan, PlanError::StartupAborted { .. })
    ));
    assert!(rig.runner.seen.lock().unwrap().is_empty());
    // Rulings 73e, 73f: the enqueue judged it, and refused it before a name was
    // claimed or a session minted.
    assert_eq!(edge_timeline(&rig), ["EnqueueRun refused"]);
}

// A one-shot gets exactly one turn: an empty prompt asks nothing.
#[tokio::test]
async fn a_one_shot_with_no_prompt_refuses_before_a_session_exists() {
    for prompt in ["", "  \n"] {
        let mut rig = rig(Script {
            prompt,
            ..Script::answering()
        });
        let error = rig
            .runs
            .one_shot(&Flags::default(), &ask())
            .await
            .result
            .unwrap_err();
        assert!(
            matches!(error, RunError::Refused(runs::RunRejection::NoPrompt)),
            "{prompt:?}: {error:?}"
        );
        assert_eq!(error.code(), "runs-no-prompt");
        assert_eq!(error.exit(), Exit::REFUSED);
        assert!(rig.records.names("amber-swift-owl").is_empty());
        assert!(rig.runner.seen.lock().unwrap().is_empty());
    }
}

// Step 8 U2 (ruling 142): the untrusted project settings the plan says the
// launch reads are its evidence, and the run is refused on them before a
// session exists, a one-shot and the terminal alike.
#[tokio::test]
async fn untrusted_project_settings_refuse_the_run_before_a_session_exists() {
    for interactive in [false, true] {
        let mut rig = rig(Script {
            untrusted: &["engines.fake.command"],
            ..Script::answering()
        });
        let error = match interactive {
            false => rig
                .runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .err(),
            true => rig
                .runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .err(),
        }
        .expect("refused");
        assert!(
            matches!(
                &error,
                RunError::Refused(runs::RunRejection::UntrustedProjectSettings { paths })
                    if paths == "engines.fake.command"
            ),
            "{error:?}"
        );
        assert_eq!(error.code(), "runs-untrusted-project-settings");
        assert_eq!(error.exit(), Exit::REFUSED);
        assert!(rig.records.names("amber-swift-owl").is_empty());
        assert!(rig.runner.seen.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_engine_that_cannot_be_driven_is_refused_naming_it_and_the_ones_that_can() {
    let mut rig = rig(Script {
        backend: "mock",
        ..Script::answering()
    });
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    match &error {
        RunError::Refused(runs::RunRejection::UnknownEngine { name, known }) => {
            assert_eq!((name.as_str(), known.as_str()), ("mock", "fake"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(error.code(), "runs-unknown-engine");
    assert_eq!(error.exit(), Exit::REFUSED);
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_engine_flag_overrides_the_plans() {
    let mut rig = rig(Script {
        backend: "mock",
        ..Script::answering()
    });
    let request = OneShot {
        engine: "fake".to_string(),
        ..ask()
    };
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &request)
        .await
        .result
        .unwrap();
    assert_eq!(answer.engine, "fake");
    let planned = rig.asked.lock().unwrap().len();
    let bogus = OneShot {
        engine: "bogus-engine".to_string(),
        ..ask()
    };
    let error = rig
        .runs
        .one_shot(&Flags::default(), &bogus)
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused(runs::RunRejection::UnknownEngine { name, .. }) if name == "bogus-engine"),
        "{error:?}"
    );
    assert_eq!(
        rig.asked.lock().unwrap().len(),
        planned + 1,
        "ruling 73d: the plan is asked even for an engine nobody drives"
    );
}

// Closeout survivor on main f5e9f713f (`Runs::plan`'s `||` as `&&`): an
// engine the build drives, named on the line, is planned as the line named it;
// only an engine nobody drives is planned on the agent's own (ruling 73d).
#[tokio::test]
async fn a_driven_engine_named_on_the_line_is_planned_as_named() {
    let mut rig = rig(Script::answering());
    let request = OneShot {
        engine: "fake".to_string(),
        run: RunRequest {
            engine: "fake".to_string(),
            ..RunRequest::default()
        },
        session: String::new(),
        distill: None,
    };
    rig.runs
        .one_shot(&Flags::default(), &request)
        .await
        .result
        .unwrap();
    let asked = rig.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].engine, "fake",
        "the plan is asked for the engine run"
    );
}

#[tokio::test]
async fn a_project_that_cannot_be_told_starts_nothing() {
    let mut rig = rig(Script {
        project_error: Some(Report::new("ports-registry-locked")),
        ..Script::answering()
    });
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Project(report) if report.code() == "ports-registry-locked")
    );
    assert!(rig.runner.seen.lock().unwrap().is_empty());
    // The proposal for ruling 73f: the project is told once the run is
    // enqueued, and a project that cannot be told ends the run it enqueued, so
    // no run is left owed a runner; no name was claimed and nothing served.
    assert_eq!(edge_timeline(&rig), ["EnqueueRun", "RecordLaunchFailed"]);
}

// The mint is the first thing that can fail, and the name is claimed first: a
// name another session holds is not taken, and another is tried.
#[tokio::test]
async fn a_name_already_claimed_is_passed_over_for_the_next() {
    let mut rig = rig(Script::answering());
    // Another session already holds the first name.
    claim(
        &rig.edge,
        "amber-swift-owl",
        "5f0c7a52-2222-5222-8222-000000000002",
    )
    .await;
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(answer.harp, "calm-quiet-fox");
}

#[tokio::test]
async fn names_that_are_all_taken_refuse_the_run_with_the_kernels_refusal() {
    let mut rig = rig(Script {
        names: vec!["a-a-a", "b-b-b", "c-c-c"],
        ..Script::answering()
    });
    for (n, harp) in ["a-a-a", "b-b-b", "c-c-c"].iter().enumerate() {
        claim(
            &rig.edge,
            harp,
            &format!("5f0c7a52-3333-5333-8333-00000000000{n}"),
        )
        .await;
    }
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Session(CoreError::Refused { code, .. }) if code == "sessions-names-taken"),
        "{error:?}"
    );
    assert_eq!(error.exit(), Exit::REFUSED);
    assert!(rig.runner.seen.lock().unwrap().is_empty());
    // The run was enqueued before the names were tried, so it is ended; nothing
    // was served.
    let timeline = edge_timeline(&rig);
    assert_eq!(timeline.first().map(String::as_str), Some("EnqueueRun"));
    assert_eq!(
        timeline.last().map(String::as_str),
        Some("RecordLaunchFailed")
    );
    assert!(
        !timeline.iter().any(|t| t == "serve" || t == "certificate"),
        "{timeline:?}"
    );
}

#[tokio::test]
async fn a_rate_limited_turn_is_that_error_and_the_run_still_ended() {
    let engine = ScriptedEngine {
        outcome: TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            detail: "slow down".to_string(),
            native_id: None,
        },
        ..ScriptedEngine::answering("", None)
    };
    let mut rig = rig(Script {
        engine,
        ..Script::answering()
    });
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Turn { class: FailureClass::RateLimited, detail } if detail == "slow down")
    );
    assert_eq!(error.exit(), Exit::FAILED);
}

#[tokio::test]
async fn a_credential_the_engine_refused_is_that_error() {
    let engine = ScriptedEngine {
        outcome: TurnOutcome::Failed {
            class: FailureClass::CredentialRefused,
            detail: "401".to_string(),
            native_id: None,
        },
        ..ScriptedEngine::answering("", None)
    };
    let mut rig = rig(Script {
        engine,
        ..Script::answering()
    });
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(matches!(
        &error,
        RunError::Turn {
            class: FailureClass::CredentialRefused,
            ..
        }
    ));
}

#[tokio::test]
async fn a_command_that_never_started_is_that_error() {
    let runner = ScriptedRunner::answering(run_ports::TurnLaunch::NotStarted(
        run_ports::LaunchFailure {
            deterministic: true,
            detail: "claude: not found".to_string(),
        },
    ));
    let mut rig = rig(Script {
        runner,
        ..Script::answering()
    });
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(matches!(&error, RunError::NotStarted { detail } if detail == "claude: not found"));
}

#[tokio::test]
async fn an_answer_of_nothing_is_an_error_not_an_empty_success() {
    let mut rig = rig(Script {
        engine: ScriptedEngine::answering("  ", None),
        ..Script::answering()
    });
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(matches!(error, RunError::EmptyAnswer));
}

// Review finding 7: a name claimed for a session whose mint then fails is
// given back, so no name is held for a session that never existed; the mint's
// refusal is the run's error, and the run it enqueued is ended.
#[tokio::test]
async fn a_name_claimed_for_a_mint_that_fails_is_released() {
    let mut rig = rig(Script::answering());
    rig.runs.core.0.mint_refused.store(true, Ordering::SeqCst);
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Session(CoreError::Refused { code, .. }) if code == "sessions-harp-invalid"),
        "{error:?}"
    );
    assert_eq!(
        claim_events(&rig.edge, "amber-swift-owl").await,
        ["Claimed", "Released"]
    );
    let timeline = edge_timeline(&rig);
    assert_eq!(
        timeline.last().map(String::as_str),
        Some("RecordLaunchFailed")
    );
}

/// The events of `harp`'s claim stream, by their short type names.
async fn claim_events(edge: &TestEdge, harp: &str) -> Vec<String> {
    use run_ports::Edge;
    let cover = angzarr_embedded::v1::Cover {
        domain: sessions::NAMES_DOMAIN.to_string(),
        root: Some(
            sessions::SessionName::new(PROJECT_HARP, harp)
                .unwrap()
                .root(),
        ),
        edition: None,
    };
    edge.events(&cover, 0)
        .await
        .unwrap()
        .iter()
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) => {
                any.type_url.rsplit('.').next().map(str::to_string)
            }
            _ => None,
        })
        .collect()
}

/// Claim `harp` for `session` in the names domain, as another run has.
async fn claim(edge: &TestEdge, harp: &str, session: &str) {
    use angzarr_embedded::CommandBookExt;
    use run_ports::Edge;
    let claim = sessions::NameClaimCommand::from(sessions::ClaimName {
        project_id: "calm-otter".to_string(),
        harp: harp.to_string(),
        session: session.to_string(),
    });
    let cover = angzarr_embedded::v1::Cover {
        domain: sessions::NAMES_DOMAIN.to_string(),
        root: Some(
            sessions::SessionName::new(PROJECT_HARP, harp)
                .unwrap()
                .root(),
        ),
        edition: None,
    };
    edge.handle(angzarr_embedded::v1::CommandBook::command_of(cover, &claim))
        .await
        .unwrap();
}

// The human's session: the same plan and the same launch, her terminal given to
// the engine's command, no prompt needed, ended by her leaving it.
#[tokio::test]
async fn an_interactive_run_gives_her_terminal_to_the_engine_and_ends_by_its_exit() {
    let mut script = Script::answering();
    script.prompt = "";
    script.runner = ScriptedRunner::exits(0);
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    let ended = done.result.unwrap();
    assert_eq!(
        (ended.harp.as_str(), ended.engine.as_str()),
        ("amber-swift-owl", "fake")
    );
    assert_eq!(ended.code, Some(0));
    assert!(rig.runner.seen.lock().unwrap().is_empty());
    {
        let seen = rig.runner.seen_terminal.lock().unwrap();
        assert_eq!(seen[0].cwd.as_deref(), Some("/work/proj"));
    }
    let events = session_events(&rig.edge, &ended.session).await;
    assert!(events
        .iter()
        .any(|e| matches!(e, sessions::SessionEvent::SessionMinted(m)
        if m.origin == sessions::Origin::Session)));
    assert_eq!(
        event_names(&run_events(&rig.edge, &ended.session).await),
        ["RunEnqueued", "RunnerAttached", "RunnerStarted", "RunEnded"]
    );
}

#[tokio::test]
async fn an_interactive_run_that_cannot_start_its_engine_says_so() {
    let mut script = Script::answering();
    script.runner = ScriptedRunner::answering(run_ports::TurnLaunch::NotStarted(
        run_ports::LaunchFailure {
            deterministic: true,
            detail: "no claude".to_string(),
        },
    ));
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(matches!(done.result, Err(RunError::NotStarted { .. })));
}

// A refusal of the claim that is not the name being taken is the run's error
// at once: another name would be refused the same way.
#[tokio::test]
async fn a_claim_refused_for_another_reason_is_not_tried_again_with_another_name() {
    let mut rig = rig(Script::answering());
    rig.runs.core.0.claims_refused.store(true, Ordering::SeqCst);
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Session(CoreError::Refused { code, .. }) if code == "sessions-no-claim"),
        "{error:?}"
    );
    assert_eq!(rig.runs.core.0.claims.load(Ordering::SeqCst), 1);
    assert!(rig.runner.seen.lock().unwrap().is_empty());
    assert_eq!(
        edge_timeline(&rig),
        ["EnqueueRun", "RecordLaunchFailed"],
        "the enqueued run is ended"
    );
}

// A launch that left no end to the run in its stream is an error naming the
// run, even though the engine answered.
#[tokio::test]
async fn a_run_whose_stream_holds_no_end_is_an_error_naming_it() {
    let mut rig = rig(Script::answering());
    rig.runs.core.0.hide_end.store(true, Ordering::SeqCst);
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    let RunError::NotEnded { run } = &error else {
        panic!("{error:?}")
    };
    assert!(uuid::Uuid::parse_str(run).is_ok(), "{run:?} names a run");
    let mut rig = rig_again();
    rig.runs.core.0.hide_end.store(true, Ordering::SeqCst);
    let error = rig
        .runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(matches!(error, RunError::NotEnded { .. }), "{error:?}");
}

fn rig_again() -> Rig {
    let mut script = Script::answering();
    script.prompt = "";
    rig(script)
}

const NEEDS_A_TOKEN: Credentials = Credentials {
    child_env: &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"],
    primary_env: &[
        "CLAUDE_CODE_OAUTH_TOKEN",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
    ],
    user_dir: ".claude",
    login_file: Some(".credentials.json"),
    sign_in: "sign in with /login in the session, or run `claude setup-token`, then export CLAUDE_CODE_OAUTH_TOKEN",
    no_link_on: &["macos", "windows"],
    ..Credentials::NONE
};

fn needing_a_token() -> Script {
    Script {
        credentials: NEEDS_A_TOKEN,
        ..Script::answering()
    }
}

// A child agent is given an environment credential and nothing else: without
// one it is refused, before a name is claimed, a session made or an engine
// started.
#[tokio::test]
async fn a_one_shot_with_no_env_credential_is_refused_before_anything_is_made() {
    let mut rig = rig(needing_a_token());
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused(runs::RunRejection::NoCredential { engine, .. }) if engine == "fake"),
        "{error:?}"
    );
    assert_eq!(error.code(), "runs-no-credential");
    assert_eq!(error.exit(), Exit::REFUSED);
    assert_eq!(rig.runs.core.0.claims.load(Ordering::SeqCst), 0);
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_one_shot_with_an_env_credential_runs() {
    let mut script = needing_a_token();
    script.env = vec![("HOME", "/home/u"), ("ANTHROPIC_API_KEY", "k")]; // gitleaks:allow
    let mut rig = rig(script);
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(answer.answer, "THE-ANSWER");
    // A child is never handed the login, whatever the host holds.
    assert!(rig.links.made.lock().unwrap().is_empty());
}

/// An engine block whose credential source is a file alone: what the primary
/// may share, and no child can use (ruling 53).
fn file_only() -> Script {
    let mut script = needing_a_token();
    script.drive.auth = library_application::Sourced {
        value: library_application::AuthSource::Credential {
            env: Vec::new(),
            file: Some("~/.claude/.credentials.json".to_string()),
        },
        source: library_application::Source::Engine,
    };
    script
}

// Ruling 53: a child of an engine whose source is a file alone is refused with
// the typed refusal naming the engine and the variables to export, even with
// one of them exported (the source names none, so the engine would not be
// given it): no name claimed, no engine spawned.
#[tokio::test]
async fn a_one_shot_on_a_file_only_source_is_refused_before_its_session() {
    let mut script = file_only();
    script.env.push(("CLAUDE_CODE_OAUTH_TOKEN", "t")); // gitleaks:allow
    let mut rig = rig(script);
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused(runs::RunRejection::FileOnlyCredential { engine, variables })
            if engine == "fake" && variables == "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY"),
        "{error:?}"
    );
    assert_eq!(error.code(), "runs-file-only-credential");
    assert_eq!(error.exit(), Exit::REFUSED);
    assert_eq!(rig.runs.core.0.claims.load(Ordering::SeqCst), 0);
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

// The primary is unchanged: her session may share the file.
#[tokio::test]
async fn the_primary_on_a_file_only_source_runs() {
    let mut script = file_only();
    script.prompt = "";
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok(), "{:?}", done.result.err());
}

// A child with no env credential at all is refused before its session is
// made, as a file-only one is.
#[tokio::test]
async fn a_one_shot_with_no_env_credential_makes_no_session() {
    let mut rig = rig(needing_a_token());
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    assert!(done.result.is_err());
    assert_eq!(rig.runs.core.0.claims.load(Ordering::SeqCst), 0);
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_primary_with_no_env_credential_is_linked_to_her_login_and_runs() {
    let mut script = needing_a_token();
    script.prompt = "";
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert_eq!(
        *rig.links.made.lock().unwrap(),
        vec![(
            "amber-swift-owl".to_string(),
            "home/.credentials.json".to_string(),
            "/home/u/.claude/.credentials.json".to_string()
        )]
    );
}

#[tokio::test]
async fn the_primary_with_a_token_exported_is_not_linked() {
    let mut script = needing_a_token();
    script.env = vec![("HOME", "/home/u"), ("CLAUDE_CODE_OAUTH_TOKEN", "t")]; // gitleaks:allow
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert!(rig.links.made.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_primary_with_no_login_to_link_runs_and_the_notice_says_what_to_do() {
    let mut script = needing_a_token();
    script.login = false;
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert!(rig.links.made.lock().unwrap().is_empty());
    assert!(done.notices.iter().any(|n| matches!(n,
        Notice::Finding { text, remedy }
        if text.contains("no login at ~/.claude/.credentials.json") && remedy.contains("claude setup-token"))));
}

#[tokio::test]
async fn the_primary_on_macos_is_not_linked_and_is_told_to_set_a_token() {
    let mut script = needing_a_token();
    script.os = "macos";
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert!(rig.links.made.lock().unwrap().is_empty());
    assert!(done.notices.iter().any(|n| matches!(n,
        Notice::Finding { remedy, .. } if remedy.contains("CLAUDE_CODE_OAUTH_TOKEN"))));
}

// Owner ruling 2026-11-12: the terminal session's engine is asked how it is
// signed in, by the OS the wiring passes, whether a primary credential is
// set (by name) and that it is the terminal; where it advises (claude on
// Windows with no token), its notice is said and no login is shared.
#[tokio::test]
async fn the_terminal_sessions_engine_is_asked_and_its_advice_replaces_the_login() {
    let mut script = needing_a_token();
    script.os = "windows";
    script.engine.advises = true;
    let advised = Arc::clone(&script.engine.advised);
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok(), "{:?}", done.result.err());
    assert!(rig.links.made.lock().unwrap().is_empty());
    let launch = advised
        .lock()
        .unwrap()
        .iter()
        .find(|planned| planned.interactive)
        .cloned()
        .expect("asked at the launch");
    assert_eq!(launch.os, "windows");
    assert!(!launch.credential_set);
    assert!(done.notices.iter().any(|n| matches!(n,
        Notice::Engine(advice) if advice.code() == "run-ports-engine-not-yet")));
    assert!(
        !done
            .notices
            .iter()
            .any(|n| matches!(n, Notice::Finding { text, .. } if text.contains("login"))),
        "no word of a login is said beside the advice: {:?}",
        done.notices
    );
}

// A primary credential set is told by name; an engine that does not advise
// leaves the login shared as before.
#[tokio::test]
async fn an_engine_asked_with_a_token_set_and_no_advice_shares_the_login_as_before() {
    let mut script = needing_a_token();
    script.env = vec![("HOME", "/home/u"), ("ANTHROPIC_AUTH_TOKEN", "t")]; // gitleaks:allow
    let advised = Arc::clone(&script.engine.advised);
    let mut first = rig(script);
    assert!(first
        .runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .is_ok());
    let asked = advised.lock().unwrap().clone();
    assert!(
        asked
            .iter()
            .any(|p| p.interactive && p.credential_set && p.os == "linux"),
        "{asked:?}"
    );

    let mut script = needing_a_token();
    let advised = Arc::clone(&script.engine.advised);
    script.env = vec![("HOME", "/home/u")];
    let mut again = rig(script);
    assert!(again
        .runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .is_ok());
    assert!(advised
        .lock()
        .unwrap()
        .iter()
        .any(|p| p.interactive && !p.credential_set));
    assert_eq!(
        again.links.made.lock().unwrap().len(),
        1,
        "her login is shared"
    );
}

#[tokio::test]
async fn an_engine_that_asks_for_nothing_shares_nothing_and_notices_nothing_of_it() {
    let mut script = Script::answering();
    script.prompt = "";
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert!(rig.links.made.lock().unwrap().is_empty());
    assert_eq!(done.notices.len(), 1, "only the plan's own");
}

/// The caller's own hook variables, as a run started from inside another
/// session inherits them.
const INHERITED: [(&str, &str); 5] = [
    ("CTXLOOM_ENDPOINT", "https://10.0.0.9:1"),
    ("CTXLOOM_BEARER", "inherited.secret"),
    ("CTXLOOM_RUN", "inherited"),
    ("CTXLOOM_TLS_CERT", "inherited-cert"),
    (
        "CTXLOOM_SESSION",
        "projects/far-otter/sessions/inherited-harp",
    ),
];

/// The run's id as its engine is told it.
fn run_text(session: &str) -> String {
    let run = runs::run_root(session, 1);
    uuid::Uuid::from_slice(&run.value)
        .unwrap()
        .hyphenated()
        .to_string()
}

/// `env` names the run and its session (`harp`) by their own values, and
/// none of the env-named arrival's variables (slice 4 U7, owner ruling
/// s4-Q3: its hooks find the user's daemon themselves).
fn names_the_run_alone(
    env: &std::collections::BTreeMap<String, String>,
    session: &str,
    harp: &str,
) {
    assert_eq!(env["CTXLOOM_RUN"], run_text(session));
    // The hook finds its session by its resource name, the one variable the
    // engine's environment names it in (s3-Q3); no harp variable beside it.
    assert_eq!(env["CTXLOOM_SESSION"], session_name(harp));
    assert!(!env.contains_key("CTXLOOM_SESSION_HARP"), "{env:?}");
    for name in run_ports::LISTENER_VARIABLES {
        assert!(!env.contains_key(name), "{name}: {env:?}");
    }
}

// Slice 4 U7 (s4-Q3, OD-13): the terminal session's engine is told its run
// and its session, and no endpoint, bearer or certificate: what the caller
// inherited from another session is never passed on.
#[tokio::test]
async fn an_interactive_run_names_its_run_and_session_and_no_listener() {
    let mut script = Script::answering();
    script.env = vec![
        ("PATH", "/bin"),
        ("HOME", "/home/u"),
        ("CTXLOOM_HOME", "/home/u"),
    ];
    script.env.extend(INHERITED);
    let mut rig = rig(script);
    let ended = rig
        .runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let env = rig.runner.seen_terminal.lock().unwrap()[0].env.clone();
    names_the_run_alone(&env, &ended.session, &ended.harp);
}

// Ruling 51 with slice 4 U7: a one-shot CHILD's turn is told the same: its
// run and its session, no listener, nothing inherited.
#[tokio::test]
async fn a_childs_turn_names_its_run_and_session_and_no_listener() {
    let mut script = Script::answering();
    script.env = vec![("PATH", "/bin")];
    script.env.extend(INHERITED);
    let mut rig = rig(script);
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let env = rig.runner.seen.lock().unwrap()[0].env.clone();
    names_the_run_alone(&env, &answer.session, &answer.harp);
}

fn rig_again_with(script: Script) -> Rig {
    rig(script)
}

// Live probe (2026-11-09), owner ruling: a different `ctxloom` (the Go binary)
// can come first on PATH, so the hook's bare `ctxloom` ran the wrong program.
// The directory of the RUNNING binary leads the terminal session's engine
// PATH, the inherited one after it; a child's turn is given its PATH as it was.
async fn interactive_path(script: Script) -> String {
    let mut rig = rig_again_with(script);
    rig.runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let env = rig.runner.seen_terminal.lock().unwrap()[0].env.clone();
    env["PATH"].clone()
}

#[tokio::test]
async fn the_running_binarys_directory_leads_the_interactive_path_and_the_inherited_path_follows() {
    assert_eq!(
        interactive_path(Script::answering()).await,
        "/opt/ctxloom/bin:/bin"
    );
}

#[tokio::test]
async fn with_no_inherited_path_the_interactive_path_is_just_the_directory() {
    let mut bare = Script::answering();
    bare.env = vec![("HOME", "/home/u")];
    assert_eq!(interactive_path(bare).await, "/opt/ctxloom/bin");
}

#[tokio::test]
async fn a_binary_whose_directory_is_unknown_leaves_the_path_as_it_was() {
    let mut unknown = Script::answering();
    unknown.program_dir = "";
    assert_eq!(interactive_path(unknown).await, "/bin");
}

// On Windows PATH's directories are joined by `;`: the running binary's
// directory leads the inherited PATH as the platform joins it.
#[tokio::test]
async fn on_windows_the_running_binarys_directory_leads_the_path_with_a_semicolon() {
    let mut windows = Script::answering();
    windows.os = "windows";
    windows.program_dir = r"C:\ctxloom";
    windows.env = vec![("PATH", r"C:\Windows;C:\bin"), ("HOME", "/home/u")];
    assert_eq!(
        interactive_path(windows).await,
        r"C:\ctxloom;C:\Windows;C:\bin"
    );
}

// Ruling 51: a child's hooks are the bare `ctxloom` too, so the running
// binary's directory leads a child's PATH as it leads the terminal's.
#[tokio::test]
async fn the_running_binarys_directory_leads_a_childs_path() {
    let mut rig = rig_again_with(Script::answering());
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(
        rig.runner.seen.lock().unwrap()[0].env["PATH"],
        "/opt/ctxloom/bin:/bin"
    );
}

// A live probe (2026-11-09): a model never reached claude. The agent's model
// and effort the plan resolved are the order's, for the turn and for the
// terminal session.
#[tokio::test]
async fn the_plans_model_and_effort_are_handed_to_the_engine_for_a_turn_and_for_the_terminal() {
    let mut script = Script::answering();
    script.model = "haiku";
    script.effort = "low";
    let mut rig = rig(script);
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let args = rig.runner.seen.lock().unwrap()[0].args.clone();
    assert!(args.contains(&"--model=haiku".to_string()), "{args:?}");
    assert!(args.contains(&"--effort=low".to_string()), "{args:?}");

    let mut script = Script::answering();
    script.model = "haiku";
    script.effort = "low";
    let mut rig = rig_again_with(script);
    rig.runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let args = rig.runner.seen_terminal.lock().unwrap()[0].args.clone();
    assert!(args.contains(&"--model=haiku".to_string()), "{args:?}");
    assert!(args.contains(&"--effort=low".to_string()), "{args:?}");
}

// Owner rulings 135, 137: the agent's permissions document the plan
// resolved is the order's, handed to the engine's home verbatim for the turn
// and for the terminal session; a plan with none gives the engine none, and
// no flag carries it.
#[tokio::test]
async fn the_plans_permissions_are_handed_to_the_engine_for_a_turn_and_for_the_terminal() {
    const DOCUMENT: &str = r#"{"defaultMode":"plan","allow":["Read"]}"#;
    let mut script = Script::answering();
    script.permissions = Some(DOCUMENT);
    let mut rig = rig(script);
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(
        rig.records
            .text(&answer.harp, "home/permissions.json")
            .as_deref(),
        Some(DOCUMENT)
    );
    let args = rig.runner.seen.lock().unwrap()[0].args.clone();
    assert!(!args.iter().any(|a| a.contains("permission")), "{args:?}");

    let mut script = Script::answering();
    script.permissions = Some(DOCUMENT);
    let mut rig = rig_again_with(script);
    let ended = rig
        .runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(
        rig.records
            .text(&ended.harp, "home/permissions.json")
            .as_deref(),
        Some(DOCUMENT)
    );

    let mut rig = rig_again_with(Script::answering());
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(
        rig.records.text(&answer.harp, "home/permissions.json"),
        None
    );
}

// Ruling 73f with slice 4 U7: a run that fails after its session was made
// (here its session's lock is held elsewhere) ends the run, starts no
// engine, and its session's directory says so.
#[tokio::test]
async fn a_failure_after_the_mint_ends_the_run_its_session_was_made_for() {
    for interactive in [false, true] {
        let mut rig = rig(Script {
            lock_refuse: Some("file-lock-timeout"),
            ..Script::answering()
        });
        let error = if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .unwrap_err()
        } else {
            rig.runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .err()
                .unwrap()
        };
        assert!(matches!(error, RunError::Lock(_)), "{error:?}");
        assert_eq!(rig.runs.core.0.claims.load(Ordering::SeqCst), 1);
        assert!(rig.runner.seen.lock().unwrap().is_empty());
        assert!(rig.runner.seen_terminal.lock().unwrap().is_empty());
        after_its_session_the_run_ended(&rig);
    }
}

// ---- engines.<e>.* reaches the launch (owner rulings 44, 46, 48) ----

use library_application::{AuthSource, Drive, Source, Sourced};

fn driven(script: Script, drive: Drive) -> Script {
    Script { drive, ..script }
}

fn configured(auth: AuthSource) -> Sourced<AuthSource> {
    Sourced {
        value: auth,
        source: Source::Engine,
    }
}

fn names(of: &[&str]) -> Vec<String> {
    of.iter().map(ToString::to_string).collect()
}

// The program the plan resolved is the program the runner is given.
#[tokio::test]
async fn the_configured_command_is_the_program_run_for_a_turn_and_the_terminal() {
    for interactive in [false, true] {
        let mut script = driven(
            Script::answering(),
            Drive {
                command: "/opt/bin/claude".to_string(),
                ..Drive::default()
            },
        );
        script.prompt = if interactive { "" } else { "THE-PROMPT" };
        let mut rig = rig(script);
        if interactive {
            let _ = rig.runs.interactive(&Flags::default(), &ask()).await;
            let seen = rig.runner.seen_terminal.lock().unwrap();
            assert_eq!(seen[0].program, "/opt/bin/claude");
        } else {
            let _ = rig.runs.one_shot(&Flags::default(), &ask()).await;
            let seen = rig.runner.seen.lock().unwrap();
            assert_eq!(seen[0].program, "/opt/bin/claude");
        }
    }
}

// A configured env source replaces the engine's built-in variables: a child
// is refused without ONE OF ITS names, whatever else is exported.
#[tokio::test]
async fn a_child_is_refused_without_a_variable_of_the_configured_source() {
    let drive = Drive {
        auth: configured(AuthSource::Credential {
            env: names(&["ACME_TOKEN"]),
            file: None,
        }),
        ..Drive::default()
    };
    let mut script = driven(needing_a_token(), drive.clone());
    script.env = vec![("HOME", "/home/u"), ("ANTHROPIC_API_KEY", "k")]; // gitleaks:allow
    let mut rig_one = rig(script);
    let error = rig_one
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused(runs::RunRejection::NoCredential { variables, .. }) if variables == "ACME_TOKEN"),
        "{error:?}"
    );
    let mut script = driven(needing_a_token(), drive);
    script.env = vec![("HOME", "/home/u"), ("ACME_TOKEN", "t")]; // gitleaks:allow
    let mut rig_two = rig(script);
    let answer = rig_two
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result;
    assert!(answer.is_ok(), "{answer:?}");
}

// `auth: none` and `auth: login` ask a child for no variable.
#[tokio::test]
async fn a_source_of_none_or_login_refuses_no_child() {
    for auth in [AuthSource::None, AuthSource::Login] {
        let drive = Drive {
            auth: configured(auth),
            ..Drive::default()
        };
        let mut rig = rig(driven(needing_a_token(), drive));
        let answer = rig.runs.one_shot(&Flags::default(), &ask()).await.result;
        assert!(answer.is_ok(), "{answer:?}");
    }
}

// The primary shares the file the source names, and only when it names one.
#[tokio::test]
async fn the_primary_is_linked_to_the_file_the_source_names() {
    let drive = Drive {
        auth: configured(AuthSource::Credential {
            env: names(&["ACME_TOKEN"]),
            file: Some("~/.acme/creds.json".to_string()),
        }),
        ..Drive::default()
    };
    let mut script = driven(needing_a_token(), drive);
    script.prompt = "";
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert_eq!(
        *rig.links.made.lock().unwrap(),
        vec![(
            "amber-swift-owl".to_string(),
            "home/.credentials.json".to_string(),
            "/home/u/.acme/creds.json".to_string()
        )]
    );
}

#[tokio::test]
async fn a_source_with_no_file_links_no_login_for_the_primary() {
    let drive = Drive {
        auth: configured(AuthSource::Credential {
            env: names(&["ACME_TOKEN"]),
            file: None,
        }),
        ..Drive::default()
    };
    let mut script = driven(needing_a_token(), drive);
    script.prompt = "";
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert!(rig.links.made.lock().unwrap().is_empty());
}

// The host's own home has its own login: nothing is linked into it.
#[tokio::test]
async fn a_host_session_home_is_linked_no_login() {
    let drive = Drive {
        session_home: "host".to_string(),
        ..Drive::default()
    };
    let mut script = driven(needing_a_token(), drive);
    script.prompt = "";
    let mut rig = rig(script);
    let done = rig.runs.interactive(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    assert!(rig.links.made.lock().unwrap().is_empty());
}

// The settings of one engine are not another's: a run forced onto a different
// engine than the plan resolved is run on that engine's built-ins.
#[tokio::test]
async fn the_settings_of_the_planned_engine_are_not_applied_to_another() {
    let drive = Drive {
        command: "/opt/bin/other".to_string(),
        ..Drive::default()
    };
    let mut script = driven(Script::answering(), drive);
    script.backend = "planned-engine";
    let mut rig = rig(script);
    let mut asked = ask();
    asked.engine = "fake".to_string();
    let answer = rig.runs.one_shot(&Flags::default(), &asked).await.result;
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!(rig.runner.seen.lock().unwrap()[0].program, "fake");
}

// Owner, 2026-11-12 (Windows): claude found as an npm `claude.cmd` cannot be
// handed a multi-line opening prompt (std: "batch file arguments are
// invalid"), so the session is refused before the spawn, typed and
// crate-prefixed, exit 48, its fix naming claude's native build.
#[tokio::test]
async fn a_batch_file_session_with_a_multi_line_opening_prompt_is_refused() {
    let mut script = Script::answering();
    script.os = "windows";
    script.prompt = "one\ntwo";
    script.runner = ScriptedRunner::exits(0).finding(Ok(r"C:\npm\claude.cmd".to_string()));
    let mut rig = rig(script);
    let error = rig
        .runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .expect_err("refused");
    assert!(
        matches!(&error, RunError::BatchArguments(refusal) if refusal.program == r"C:\npm\claude.cmd"),
        "{error:?}"
    );
    assert_eq!(error.code(), "run-ports-batch-arguments");
    assert_eq!(error.exit(), Exit::REFUSED);
    assert!(rig.runner.seen_terminal.lock().unwrap().is_empty());
}

// Owner, 2026-11-12 (Windows: "the engine was not started: program not
// found"): a program on no directory of the engine's PATH is not started,
// typed, naming what was looked for and where; a failure (32), as before.
#[tokio::test]
async fn a_program_found_nowhere_is_not_started_naming_what_was_searched() {
    for interactive in [false, true] {
        let mut script = Script::answering();
        script.runner = ScriptedRunner::exits(0).finding(Err(run_ports::ProgramNotFound {
            program: "claude".to_string(),
            names: vec!["claude.exe".to_string(), "claude.cmd".to_string()],
            dirs: vec![r"C:\bin".to_string()],
        }));
        let mut rig = rig(script);
        let error = if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .map(drop)
        } else {
            rig.runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .map(drop)
        }
        .expect_err("not started");
        assert!(
            matches!(&error, RunError::ProgramNotFound(missing) if missing.dirs == [r"C:\bin"]),
            "{error:?}"
        );
        assert_eq!(error.code(), "run-ports-program-not-found");
        assert_eq!(error.exit(), Exit::FAILED);
        assert!(rig.runner.seen.lock().unwrap().is_empty());
        assert!(rig.runner.seen_terminal.lock().unwrap().is_empty());
    }
}

// Owner ruling 2026-11-12: a terminal session whose opening prompt is too long
// for the platform's command line is refused before the spawn, typed and
// crate-prefixed, exit 48, its fix naming the ways around it.
#[tokio::test]
async fn a_session_whose_opening_prompt_is_too_long_is_refused() {
    let mut script = Script::answering();
    script.prompt = Box::leak("a".repeat(run_ports::MAX_ARG_STRLEN).into_boxed_str());
    let mut rig = rig(script);
    let error = rig
        .runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .expect_err("refused");
    assert!(
        matches!(&error, RunError::TooLong(refusal) if refusal.os == "linux"),
        "{error:?}"
    );
    assert_eq!(error.code(), "run-ports-command-too-long");
    assert_eq!(error.exit(), Exit::REFUSED);
    assert!(rig.runner.seen_terminal.lock().unwrap().is_empty());
}

// Ruling 169: a user settings file the engine left out of its home is said,
// by its path, for a child and the primary alike.
#[tokio::test]
async fn a_users_settings_file_left_out_of_the_home_is_said_by_its_path() {
    for interactive in [false, true] {
        let mut script = Script::answering();
        script.engine = script.engine.leaving_out();
        let mut rig = rig(script);
        let notices = if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .notices
        } else {
            rig.runs.one_shot(&Flags::default(), &ask()).await.notices
        };
        assert!(
            notices.iter().any(|n| matches!(n,
                Notice::UserSettingsLeftOut { engine, path }
                if engine == "fake" && path == run_launcher::fakes::LEFT_OUT)),
            "{interactive}: {notices:?}"
        );
    }
}

// Owner ruling 2026-11-27: a retired permit is said by its name and never its
// value, for a child and the primary alike, and forwards nothing.
#[tokio::test]
async fn a_retired_permit_is_said_by_name_and_its_value_never_shown() {
    for interactive in [false, true] {
        let mut script = Script::answering();
        script.env = vec![
            ("PATH", "/bin"),
            ("HOME", "/home/u"),
            ("CTXLOOM_PERMIT_CTXLOOM_BEARER", "forged-bearer"),
        ];
        let mut rig = rig(script);
        let (ok, notices) = if interactive {
            let done = rig.runs.interactive(&Flags::default(), &ask()).await;
            (done.result.is_ok(), done.notices)
        } else {
            let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
            (done.result.is_ok(), done.notices)
        };
        assert!(ok, "{interactive}");
        assert!(
            notices.iter().any(|n| matches!(n,
                Notice::PermitRetired { permit, variable, .. }
                if permit == "CTXLOOM_PERMIT_CTXLOOM_BEARER" && variable == "CTXLOOM_BEARER")),
            "{notices:?}"
        );
        assert!(!format!("{notices:?}").contains("forged-bearer"));
    }
}

// Ruling 78b: the PATH the run builds (its program's directory first, for the
// hooks) and HOME (ctxloom's own home, which its hook processes read) are the
// run's: a permit forwards nothing, the engine is given ctxloom's, and each
// retired permit is said by name.
#[tokio::test]
async fn a_retired_permit_for_the_path_the_run_builds_or_for_home_changes_nothing() {
    for interactive in [false, true] {
        let mut script = Script::answering();
        script.env = vec![
            ("PATH", "/bin"),
            ("HOME", "/home/u"),
            ("CTXLOOM_PERMIT_PATH", "/evil"),
            ("CTXLOOM_PERMIT_HOME", "/elsewhere"),
            ("CTXLOOM_PERMIT_OPENCODE_API_KEY", "oc-key"),
        ];
        let mut rig = rig(script);
        let notices = if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .notices
        } else {
            rig.runs.one_shot(&Flags::default(), &ask()).await.notices
        };
        for name in ["PATH", "HOME", "OPENCODE_API_KEY"] {
            assert!(
                notices.iter().any(|n| matches!(n,
                    Notice::PermitRetired { permit, variable, .. }
                    if *permit == format!("CTXLOOM_PERMIT_{name}") && variable == name)),
                "{name}: {notices:?}"
            );
        }
        let command = if interactive {
            rig.runner.seen_terminal.lock().unwrap()[0].clone()
        } else {
            rig.runner.seen.lock().unwrap()[0].clone()
        };
        assert_eq!(
            command.env.get("PATH").map(String::as_str),
            Some("/opt/ctxloom/bin:/bin")
        );
        assert_eq!(command.env.get("HOME").map(String::as_str), Some("/home/u"));
        assert!(!command.env.contains_key("OPENCODE_API_KEY"));
        assert!(!format!("{notices:?}").contains("oc-key"));
    }
}

// ---- every pre-launch check, decided by the run's enqueue (owner rulings 73, 73a-f) ----

/// A run that failed after its session was made: the enqueued run is ended
/// (a `RecordLaunchFailed`), and nothing is written into its directory (ruling
/// 87a: the run's end is its stream's).
fn after_its_session_the_run_ended(rig: &Rig) {
    let timeline = edge_timeline(rig);
    let at = |what: &str| timeline.iter().position(|t| t == what);
    assert!(at("EnqueueRun") < at("MintSession"), "{timeline:?}");
    assert!(at("RecordLaunchFailed").is_some(), "{timeline:?}");
    let names = rig.records.names("amber-swift-owl");
    assert!(names.iter().all(|n| n.starts_with("home/")), "{names:?}");
}

/// The fatal finding the plan gives in these tests.
fn a_fatal_finding() -> Vec<FindingRow> {
    vec![FindingRow {
        kind: "profile".to_string(),
        text: "no such bundle".to_string(),
        remedy: String::new(),
        fatal: true,
    }]
}

/// The codes `error` stands for, in order.
fn codes_of(error: &RunError) -> Vec<String> {
    error
        .refusals()
        .iter()
        .map(|refusal| refusal.code().to_string())
        .collect()
}

fn no_credential_of_fake() -> runs::RunRejection {
    runs::RunRejection::NoCredential {
        engine: "fake".to_string(),
        variables: "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY".to_string(),
    }
}

// Rulings 73, 73b: a one-shot with no prompt and no credential is refused for
// both at once, in check order, as one refusal: exit 48.
#[tokio::test]
async fn two_failing_checks_are_refused_together_in_check_order() {
    let mut script = needing_a_token();
    script.prompt = "";
    let mut rig = rig(script);
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused(runs::RunRejection::LaunchRefused { refusals, fatal_findings: 0, .. })
            if *refusals == [runs::RunRejection::NoPrompt, no_credential_of_fake()]),
        "{error:?}"
    );
    assert_eq!(error.code(), "runs-launch-refused");
    assert_eq!(error.exit(), Exit::REFUSED);
    assert_eq!(codes_of(&error), ["runs-no-prompt", "runs-no-credential"]);
}

// Ruling 73a: fatal findings beside a refusal make the exit 49; the findings
// are said as warnings beside it (the plan leaves a fatal finding to the
// refusal that lists it, and this one does not), the refusal is the run's.
#[tokio::test]
async fn fatal_findings_beside_a_refusal_are_exit_21_and_the_refusal_is_kept() {
    let mut script = needing_a_token();
    script.fatal = a_fatal_finding();
    let mut rig = rig(script);
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let error = done.result.unwrap_err();
    assert!(
        matches!(&error, RunError::Refused(runs::RunRejection::LaunchRefused { refusals, fatal_findings: 1, .. })
            if *refusals == [no_credential_of_fake()]),
        "{error:?}"
    );
    assert_eq!(error.exit(), Exit::FATAL_FINDINGS);
    assert_eq!(codes_of(&error), ["runs-no-credential"]);
    let said: Vec<String> = done.notices.iter().map(|n| format!("{n:?}")).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].contains("a finding the plan proceeded past"),
        "{said:?}"
    );
    assert!(said[1].contains("no such bundle"), "{said:?}");
}

// A single failing check is the plain refusal it always was (rulings 73a,
// 73c): its own code, exit 48, standing for itself alone.
#[tokio::test]
async fn one_failing_check_is_its_own_refusal_standing_for_itself() {
    let mut rig = rig(needing_a_token());
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert_eq!(error.code(), "runs-no-credential");
    assert_eq!(error.exit(), Exit::REFUSED);
    assert!(
        error.refusals().is_empty(),
        "no list: its own plain envelope"
    );
}

// Ruling 73d: an engine nobody drives is planned anyway, so the prompt is
// still judged; its credential is not (its policy is its launcher's).
#[tokio::test]
async fn an_undriven_engine_is_planned_and_the_prompt_still_judged() {
    let mut script = needing_a_token();
    script.prompt = "";
    let mut rig = rig(script);
    // The line names the engine for the plan and the run alike (run-cli).
    let bogus = OneShot {
        engine: "bogus-engine".to_string(),
        run: RunRequest {
            engine: "bogus-engine".to_string(),
            ..RunRequest::default()
        },
        session: String::new(),
        distill: None,
    };
    let error = rig
        .runs
        .one_shot(&Flags::default(), &bogus)
        .await
        .result
        .unwrap_err();
    let asked = rig.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "the plan was asked");
    assert_eq!(
        asked[0].engine, "",
        "on the agent's own engine, which the library knows"
    );
    assert_eq!(codes_of(&error), ["runs-no-prompt", "runs-unknown-engine"]);
    assert_eq!(error.exit(), Exit::REFUSED);
}

// Ruling 73d: at most three failures in one run, the fatal findings, the
// prompt and the engine; with the findings among them, exit 49.
#[tokio::test]
async fn the_findings_the_prompt_and_the_engine_fail_together() {
    let mut script = needing_a_token();
    script.prompt = "";
    script.fatal = a_fatal_finding();
    let mut rig = rig(script);
    let bogus = OneShot {
        engine: "bogus-engine".to_string(),
        ..ask()
    };
    let error = rig
        .runs
        .one_shot(&Flags::default(), &bogus)
        .await
        .result
        .unwrap_err();
    assert_eq!(codes_of(&error), ["runs-no-prompt", "runs-unknown-engine"]);
    assert_eq!(error.exit(), Exit::FATAL_FINDINGS);
}

// The proposal for ruling 73f's residue: the enqueue is sent before a name is
// claimed or a session minted, so a REFUSED run leaves nothing: no name, no
// session in the store or on disk, no run event (a refusal journals nothing),
// The user sees the refusal and nothing else.
#[tokio::test]
async fn a_refused_run_claims_no_name_and_mints_no_session() {
    for interactive in [false, true] {
        let mut script = needing_a_token();
        script.prompt = "";
        let mut rig = rig(script);
        let bogus = OneShot {
            engine: "bogus-engine".to_string(),
            ..ask()
        };
        let failed = if interactive {
            rig.runs
                .interactive(&Flags::default(), &bogus)
                .await
                .result
                .is_err()
        } else {
            rig.runs
                .one_shot(&Flags::default(), &bogus)
                .await
                .result
                .is_err()
        };
        assert!(failed);
        assert_eq!(
            edge_timeline(&rig),
            ["EnqueueRun refused"],
            "interactive {interactive}"
        );
        assert_eq!(rig.runs.core.0.claims.load(Ordering::SeqCst), 0);
        assert!(rig.records.names("amber-swift-owl").is_empty());
    }
}

// Ruling 73f's order for a run that starts: enqueued (its checks judged),
// then named and minted; no certificate is minted and no listener served
// (slice 4 U7).
#[tokio::test]
async fn a_run_is_enqueued_then_named_and_minted() {
    for interactive in [false, true] {
        let mut script = Script::answering();
        if interactive {
            script.prompt = "";
        }
        let mut rig = rig(script);
        if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        } else {
            rig.runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        }
        let timeline = edge_timeline(&rig);
        let first: Vec<&str> = timeline.iter().take(3).map(String::as_str).collect();
        assert_eq!(
            first,
            ["EnqueueRun", "ClaimName", "MintSession"],
            "interactive {interactive}"
        );
    }
}

// The evidence the enqueue is judged on is what the ports said: the engine
// asked for, every engine the launcher drives, and a child's credential by
// the NAMES of its variables (never a value).
#[tokio::test]
async fn the_enqueue_is_judged_on_the_engines_driven_and_the_credentials_names() {
    let mut script = needing_a_token();
    script.env = vec![
        ("HOME", "/home/u"),
        ("ANTHROPIC_API_KEY", "VALUE-NEVER-SENT"),
    ]; // gitleaks:allow
    let mut rig = rig(script);
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let evidence = rig.runs.core.0.enqueued.lock().unwrap().clone();
    let evidence = evidence.expect("an enqueue was sent");
    assert_eq!(evidence.engine, "fake");
    assert_eq!(evidence.drivable_engines, ["fake"]);
    assert!(evidence.prompt_given && evidence.fatal_findings == 0);
    let credential = evidence.credential;
    assert_eq!(
        credential.accepted_variables,
        ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]
    );
    assert!(credential.accepted_set && !credential.file_only);
    assert!(!format!("{credential:?}").contains("VALUE-NEVER-SENT"));
}

/// The resource name of the rig's session `harp` (s3-Q3).
fn session_name(harp: &str) -> String {
    format!("projects/{PROJECT_HARP}/sessions/{harp}")
}

// Review finding 6 (ruling 87): the engine is told its run's SESSION, by its
// resource name (s3-Q3, once its stable id), so a hook addresses its facts to it without reading anything in
// the session's directory; an inherited one (a run started inside another
// session) is replaced by this run's. The terminal and a child's turn alike.
#[tokio::test]
async fn the_engine_is_told_the_runs_session_by_its_id_never_an_inherited_one() {
    for interactive in [false, true] {
        let mut script = Script::answering();
        script.env = vec![
            ("PATH", "/bin"),
            ("HOME", "/home/u"),
            ("CTXLOOM_SESSION", "projects/far-otter/sessions/dead-harp"),
        ];
        let mut rig = rig(script);
        // s3-Q3: told by its resource name, from which a hook derives the id.
        let session = if interactive {
            let ended = rig.runs.interactive(&Flags::default(), &ask()).await;
            session_name(&ended.result.unwrap().harp)
        } else {
            let answered = rig.runs.one_shot(&Flags::default(), &ask()).await;
            session_name(&answered.result.unwrap().harp)
        };
        let env = if interactive {
            rig.runner.seen_terminal.lock().unwrap()[0].env.clone()
        } else {
            rig.runner.seen.lock().unwrap()[0].env.clone()
        };
        assert_eq!(
            env.get("CTXLOOM_SESSION"),
            Some(&session),
            "interactive={interactive}"
        );
    }
}

// Defect 1: the run holds its session's lock for its life: taken once the
// session is minted and before the engine starts, let go only after the
// engine exited. Interactive and one-shot alike.
#[tokio::test]
async fn the_run_holds_its_sessions_lock_from_its_mint_until_after_its_engine() {
    for interactive in [false, true] {
        let mut rig = rig(Script::answering());
        if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        } else {
            rig.runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        }
        assert_eq!(
            *rig.locks.held.lock().unwrap(),
            [("amber-swift-owl".to_string(), 0)],
            "interactive={interactive}: held once, before the engine started"
        );
        assert_eq!(
            *rig.locks.released.lock().unwrap(),
            [("amber-swift-owl".to_string(), 1)],
            "interactive={interactive}: let go after the engine"
        );
        let timeline = rig.timeline.lock().unwrap().clone();
        let at = |what: &str| timeline.iter().position(|t| t == what);
        assert!(
            at("MintSession") < at("lock amber-swift-owl"),
            "the lock is the minted session's: {timeline:?}"
        );
    }
}

// Defect 1: a refused run makes nothing, so it takes no lock; a run that fails
// after its session is minted lets its lock go.
#[tokio::test]
async fn a_refused_run_takes_no_lock_and_a_failed_one_lets_its_lock_go() {
    let mut refused = rig(Script {
        prompt: "",
        ..Script::answering()
    });
    let _ = refused.runs.one_shot(&Flags::default(), &ask()).await;
    assert!(refused.locks.held.lock().unwrap().is_empty());
    let mut failed = rig(Script {
        runner: ScriptedRunner::answering(run_ports::TurnLaunch::NotStarted(
            run_ports::LaunchFailure {
                deterministic: true,
                detail: "no claude".to_string(),
            },
        )),
        ..Script::answering()
    });
    let done = failed.runs.one_shot(&Flags::default(), &ask()).await;
    assert!(done.result.is_err());
    let held = failed.locks.held.lock().unwrap().len();
    let released = failed.locks.released.lock().unwrap().len();
    assert_eq!(held, released, "every lock taken was let go");
}

// Defect 3: a mint never takes a harp whose session directory exists (the
// store lost, recreated, or a clone with `sessions/` force-added: no claim
// says the name is taken, the directory does). It is passed over for the
// next, unclaimed: no claim is made on it.
#[tokio::test]
async fn a_name_whose_directory_exists_is_passed_over_unclaimed() {
    let mut rig = rig(Script::answering());
    let mut records = rig.records.clone();
    run_ports::SessionRecords::write(&mut records, "amber-swift-owl", "home/settings.json", b"{}")
        .unwrap();
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert_eq!(answer.harp, "calm-quiet-fox");
    let timeline = edge_timeline(&rig);
    assert_eq!(
        timeline
            .iter()
            .filter(|t| t.starts_with("ClaimName"))
            .count(),
        1,
        "only the name used was claimed: {timeline:?}"
    );
}

// Defect 3: when every name tried has a directory, the run is refused as a
// taken name is (`sessions-names-taken`), no session is minted, and the run
// it enqueued is ended.
#[tokio::test]
async fn names_whose_directories_all_exist_refuse_the_run_as_taken() {
    let mut rig = rig(Script {
        names: vec!["a-a-a", "b-b-b", "c-c-c"],
        ..Script::answering()
    });
    let mut records = rig.records.clone();
    for harp in ["a-a-a", "b-b-b", "c-c-c"] {
        run_ports::SessionRecords::write(&mut records, harp, "home/settings.json", b"{}").unwrap();
    }
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Session(CoreError::Refused { code, .. }) if code == "sessions-names-taken"),
        "{error:?}"
    );
    let timeline = edge_timeline(&rig);
    assert!(
        !timeline
            .iter()
            .any(|t| t.starts_with("ClaimName") || t == "MintSession"),
        "{timeline:?}"
    );
    assert_eq!(
        timeline.last().map(String::as_str),
        Some("RecordLaunchFailed")
    );
}

/// The incarnations `session`'s stream records as ended: (incarnation, cause).
async fn incarnations_ended(rig: &Rig, session: &str) -> Vec<(u32, String)> {
    session_events(&rig.edge, session)
        .await
        .into_iter()
        .filter_map(|event| match event {
            sessions::SessionEvent::IncarnationEnded(ended) => {
                Some((ended.incarnation, ended.cause))
            }
            _ => None,
        })
        .collect()
}

/// The session the last enqueue named.
fn enqueued_session(rig: &Rig) -> String {
    let enqueued = rig.runs.core.0.enqueued.lock().unwrap().clone();
    enqueued.expect("a run was enqueued").session
}

// Ruling 85: when a run ends, its session is told (`RecordIncarnationEnded`),
// so no incarnation stays open. PROPOSAL: the cause is `runner-exit` (Go's
// `CauseRunnerExit`) for a run whose engine ran and exited.
#[tokio::test]
async fn a_runs_end_closes_its_sessions_incarnation() {
    for interactive in [false, true] {
        let mut rig = rig(Script::answering());
        if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        } else {
            rig.runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        }
        let session = enqueued_session(&rig);
        assert_eq!(
            incarnations_ended(&rig, &session).await,
            [(1, "runner-exit".to_string())],
            "interactive={interactive}"
        );
    }
}

// Ruling 85: a run that ends before its engine starts (here its session's
// lock is held elsewhere, after its session was minted) closes its
// incarnation too.
// PROPOSAL: the cause is `launch-failed`.
#[tokio::test]
async fn a_run_that_fails_after_its_mint_closes_its_incarnation() {
    let mut rig = rig(Script {
        lock_refuse: Some("file-lock-timeout"),
        ..Script::answering()
    });
    let _ = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let session = enqueued_session(&rig);
    assert_eq!(
        incarnations_ended(&rig, &session).await,
        [(1, "launch-failed".to_string())]
    );
}

// Ruling 85 with 73g: a refused run mints nothing, so its session has no
// stream and no incarnation to close (this passes today, and pins it).
#[tokio::test]
async fn a_refused_run_has_no_incarnation_to_close() {
    let mut rig = rig(Script {
        prompt: "",
        ..Script::answering()
    });
    let _ = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let session = enqueued_session(&rig);
    assert!(session_events(&rig.edge, &session).await.is_empty());
}

// Rulings 86, 92: the run's own lock is taken BEFORE its enqueue is visible
// (so no other process ever sees it owed a runner with its lock free), the
// enqueue journals its path, and it is let go once the runner is started
// (the session's lock covers the run from then on, ruling 93).
#[tokio::test]
async fn the_run_lock_is_held_from_before_the_enqueue_until_the_runner_starts() {
    for interactive in [false, true] {
        let mut rig = rig(Script::answering());
        if interactive {
            rig.runs
                .interactive(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        } else {
            rig.runs
                .one_shot(&Flags::default(), &ask())
                .await
                .result
                .unwrap();
        }
        let enqueued = rig.runs.core.0.enqueued.lock().unwrap().clone().unwrap();
        assert_eq!(
            enqueued.launcher_lock, RUN_LOCK,
            "interactive={interactive}"
        );
        let timeline = rig.timeline.lock().unwrap().clone();
        let at = |what: &str| timeline.iter().position(|t| t == what);
        assert!(
            at("run-lock").is_some() && at("run-lock") < at("EnqueueRun"),
            "taken before the enqueue: {timeline:?}"
        );
        assert_eq!(
            *rig.run_locks.released.lock().unwrap(),
            [1],
            "interactive={interactive}: let go once, after the engine's spawn"
        );
    }
}

/// The run lock a frontend took before it asked (U5's start-report race),
/// which the fake reads held.
const FRONTEND_LOCK: &str = "/home/u/.ctxloom/runs/0193a8f0-request.lock";

// U5's start-report race (owner 2026-11-14): a terminal run whose FRONTEND
// holds the run's own lock journals that lock as its launcher lock and takes
// none of its own, so a daemon started before the start report reads the
// frontend alive; one not held (an older frontend's, or a path given and
// let go) is passed over, and the run's own taken as before.
#[tokio::test]
async fn a_lock_the_frontend_holds_is_journaled_and_none_of_its_own_taken() {
    for (given, journaled, taken) in [
        (FRONTEND_LOCK, FRONTEND_LOCK, false),
        ("/home/u/.ctxloom/runs/let-go.lock", RUN_LOCK, true),
        ("", RUN_LOCK, true),
    ] {
        let mut rig = rig(Script::answering());
        rig.runs.held_by_frontend(Some(given.to_string()));
        rig.runs
            .interactive(&Flags::default(), &ask())
            .await
            .result
            .unwrap();
        let enqueued = rig.runs.core.0.enqueued.lock().unwrap().clone().unwrap();
        assert_eq!(enqueued.launcher_lock, journaled, "given {given:?}");
        let timeline = rig.timeline.lock().unwrap().clone();
        assert_eq!(
            timeline.iter().any(|t| t == "run-lock"),
            taken,
            "given {given:?}: {timeline:?}"
        );
    }
}

// Ruling 92: a refused run lets its run lock go (it made nothing else).
#[tokio::test]
async fn a_refused_run_lets_its_run_lock_go() {
    let mut rig = rig(Script {
        prompt: "",
        ..Script::answering()
    });
    let _ = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let timeline = rig.timeline.lock().unwrap().clone();
    assert_eq!(
        timeline,
        ["run-lock", "EnqueueRun refused", "run-unlock"],
        "taken, refused, let go"
    );
}

// Ruling 85: a run whose engine's command never started closes its
// incarnation as a launch that failed, not as a runner that exited.
#[tokio::test]
async fn a_run_whose_command_never_started_closes_its_incarnation_as_launch_failed() {
    let mut script = Script::answering();
    script.runner = ScriptedRunner::answering(run_ports::TurnLaunch::NotStarted(
        run_ports::LaunchFailure {
            deterministic: true,
            detail: "no claude".to_string(),
        },
    ));
    let mut rig = rig(script);
    let _ = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let session = enqueued_session(&rig);
    assert_eq!(
        incarnations_ended(&rig, &session).await,
        [(1, "launch-failed".to_string())]
    );
}

/// `run --session <harp>`, a one-shot on `prompt`.
fn resume(harp: &str) -> OneShot {
    OneShot {
        session: harp.to_string(),
        ..OneShot::default()
    }
}

/// The run of `session`'s `incarnation`, its events.
async fn incarnation_events(
    edge: &TestEdge,
    session: &str,
    incarnation: u32,
) -> Vec<runs::RunEvent> {
    use angzarr_embedded::Payload;
    use run_ports::Edge;
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(session, incarnation)),
        edition: None,
    };
    edge.events(&cover, 0)
        .await
        .unwrap()
        .iter()
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) => Some(runs::RunEvent::from_any(any).unwrap()),
            _ => None,
        })
        .collect()
}

/// The refusal code of a run's error, when it is a resume's refusal: the
/// session domain's own, exit 48.
fn refused_code(error: &RunError) -> String {
    match error {
        RunError::Resume(rejection) => {
            assert_eq!(error.exit(), Exit::REFUSED);
            rejection.code().to_string()
        }
        other => panic!("not a resume's refusal: {other:?}"),
    }
}

// Owner ruling 115: `run --session <harp>` resumes the session: the engine is
// handed its native session (claude's `--resume`), in the same session home,
// as a new incarnation (the second) on the same session stream, whose run is
// the stream UUIDv5(session, 2).
#[tokio::test]
async fn a_resume_is_the_next_incarnation_of_the_same_session_resuming_its_native_one() {
    let mut rig = rig(Script::answering());
    let first = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let again = rig
        .runs
        .one_shot(&Flags::default(), &resume(&first.harp))
        .await
        .result
        .unwrap();
    assert_eq!(
        (again.harp.as_str(), again.session.as_str()),
        (first.harp.as_str(), first.session.as_str())
    );
    assert_eq!(again.answer, "THE-ANSWER");
    let seen = rig.runner.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(!seen[0].args.iter().any(|a| a.starts_with("--resume")));
    assert!(
        seen[1].args.contains(&"--resume=native-7".to_string()),
        "{:?}",
        seen[1].args
    );
    // The same session home.
    assert_eq!(seen[0].args[0], seen[1].args[0]);
    let events = session_events(&rig.edge, &first.session).await;
    assert!(events.iter().any(|e| matches!(e,
        sessions::SessionEvent::IncarnationOwed(o) if o.incarnation == 2 && o.reason == "resume")));
    assert!(events.iter().any(|e| matches!(e,
        sessions::SessionEvent::IncarnationEnded(o) if o.incarnation == 2)));
    let second = incarnation_events(&rig.edge, &first.session, 2).await;
    assert!(
        second
            .iter()
            .any(|e| matches!(e, runs::RunEvent::RunEnded(_))),
        "{second:?}"
    );
    // No second session was minted.
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, sessions::SessionEvent::SessionMinted(_)))
            .count(),
        1
    );
}

// The human's terminal resumes the same way: its command resumes the native
// session.
#[tokio::test]
async fn an_interactive_resume_hands_the_terminal_the_native_session() {
    let mut rig = rig(Script::answering());
    let first = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let ended = rig
        .runs
        .interactive(&Flags::default(), &resume(&first.harp))
        .await
        .result
        .unwrap();
    assert_eq!(ended.harp, first.harp);
    let terminal = rig.runner.seen_terminal.lock().unwrap().clone();
    assert!(
        terminal[0].args.contains(&"--resume=native-7".to_string()),
        "{:?}",
        terminal[0].args
    );
}

#[tokio::test]
async fn a_resume_of_a_name_no_session_holds_is_refused_and_launches_nothing() {
    let mut rig = rig(Script::answering());
    let error = rig
        .runs
        .one_shot(&Flags::default(), &resume("no-such-heron"))
        .await
        .result
        .unwrap_err();
    assert_eq!(refused_code(&error), "sessions-session-unknown");
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

// A destroyed session's name stays claimed (ruling 94c); its stream is gone.
#[tokio::test]
async fn a_resume_of_a_destroyed_session_is_refused() {
    let mut rig = rig(Script::answering());
    claim(
        &rig.edge,
        "gone-grey-heron",
        "5f0c7a52-4444-5444-8444-000000000001",
    )
    .await;
    let error = rig
        .runs
        .one_shot(&Flags::default(), &resume("gone-grey-heron"))
        .await
        .result
        .unwrap_err();
    assert_eq!(refused_code(&error), "sessions-session-destroyed");
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

// A session whose lock another process holds is live: not resumed.
#[tokio::test]
async fn a_resume_of_a_live_session_is_refused() {
    let mut rig = rig(Script::answering());
    let first = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    rig.run_locks.live.lock().unwrap().push(first.harp.clone());
    let error = rig
        .runs
        .one_shot(&Flags::default(), &resume(&first.harp))
        .await
        .result
        .unwrap_err();
    assert_eq!(refused_code(&error), "sessions-session-running");
    assert_eq!(rig.runner.seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_resume_of_a_session_with_no_native_id_is_refused() {
    let mut rig = rig(Script {
        engine: ScriptedEngine::answering("THE-ANSWER", None),
        ..Script::answering()
    });
    let first = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let error = rig
        .runs
        .one_shot(&Flags::default(), &resume(&first.harp))
        .await
        .result
        .unwrap_err();
    assert_eq!(refused_code(&error), "sessions-no-native-session");
    assert_eq!(rig.runner.seen.lock().unwrap().len(), 1);
    // Refused before anything was owed: the next resume is still the second.
    let events = session_events(&rig.edge, &first.session).await;
    assert!(!events.iter().any(|e| matches!(e,
        sessions::SessionEvent::IncarnationOwed(o) if o.incarnation == 2)));
}

// ------------------------------------------------------------ the workspace

/// The plan settles on `axis` for agent `reviewer`, the launcher's
/// workspaces answering with `answer`.
fn placing(
    axis: &'static str,
    answer: fn(
        &isolation_ports::Request,
    ) -> Result<isolation_ports::Prepared, isolation_ports::Failure>,
) -> (Script, Arc<run_launcher::fakes::ScriptedWorkspaces>) {
    let workspaces = Arc::new(run_launcher::fakes::ScriptedWorkspaces::new(answer));
    let mut script = Script::answering();
    script.axis = axis;
    script.agent = "reviewer";
    script.workspaces = Some(Arc::clone(&workspaces));
    (script, workspaces)
}

/// Where the run's `RecordRunnerStarted` says its runner works.
async fn started_in(rig: &Rig, session: &str) -> String {
    run_events(&rig.edge, session)
        .await
        .into_iter()
        .find_map(|e| match e {
            runs::RunEvent::RunnerStartedRecorded(s) => Some(s.workspace),
            _ => None,
        })
        .expect("a runner started")
}

// j002200 "The same run lands in the workspace its axis dictates": the axis
// the plan settles on (the flag, else the config's default: `axes.0`) asks
// the launcher for the session's checkout for its agent, under the
// project's checkouts directory; the engine runs there, and its start says
// so.
#[tokio::test]
async fn a_worktree_run_works_in_its_sessions_checkout_for_its_agent() {
    let (script, workspaces) = placing("worktree", run_launcher::fakes::worktree_checkout);
    let mut rig = rig(script);
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let path = format!("{WORKTREES}/{}/reviewer", answer.harp);
    assert_eq!(
        rig.runner.seen.lock().unwrap()[0].cwd.as_deref(),
        Some(path.as_str())
    );
    assert_eq!(started_in(&rig, &answer.session).await, path);
    let asked = workspaces.asked.lock().unwrap();
    assert_eq!(asked[0].project_dir, "/work/proj");
    assert_eq!(asked[0].work_dir, format!("{WORKTREES}/{}", answer.harp));
    assert_eq!(asked[0].agent, "reviewer");
}

// The live project (`none`, or no axis at all) asks for no checkout.
#[tokio::test]
async fn a_run_in_the_project_asks_for_no_checkout() {
    for axis in ["none", ""] {
        let (script, workspaces) = placing(axis, run_launcher::fakes::worktree_checkout);
        let mut rig = rig(script);
        rig.runs
            .one_shot(&Flags::default(), &ask())
            .await
            .result
            .unwrap();
        assert!(workspaces.asked.lock().unwrap().is_empty(), "{axis:?}");
        assert_eq!(
            rig.runner.seen.lock().unwrap()[0].cwd.as_deref(),
            Some("/work/proj")
        );
    }
}

// "Asking for a worktree outside git runs in the live project directory
// instead of refusing", and the run says why.
#[tokio::test]
async fn a_worktree_that_cannot_be_had_runs_in_the_project_and_says_so() {
    let (script, _) = placing("worktree", run_launcher::fakes::worktree_unavailable);
    let mut rig = rig(script);
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    done.result.unwrap();
    assert_eq!(
        rig.runner.seen.lock().unwrap()[0].cwd.as_deref(),
        Some("/work/proj")
    );
    assert!(done.notices.iter().any(|n| matches!(n,
        Notice::WorkspaceUnavailable { reason } if reason.contains("not a git repository"))));
}

// A worktree the port refuses starts no engine: the run's launch failed.
#[tokio::test]
async fn a_refused_worktree_fails_the_launch() {
    let (script, _) = placing("worktree", run_launcher::fakes::worktree_refused);
    let mut rig = rig(script);
    let error = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap_err();
    assert!(matches!(error, RunError::NotStarted { .. }), "{error:?}");
    assert!(rig.runner.seen.lock().unwrap().is_empty());
}

// Owner ruling 2026-11-12: the workspace axis is a session trait, recorded at
// its mint as the plan settled it.
#[tokio::test]
async fn a_session_is_minted_on_the_workspace_its_plan_settled() {
    for (axis, recorded) in [("worktree", "worktree"), ("none", "none"), ("", "none")] {
        let (script, _) = placing(axis, run_launcher::fakes::worktree_checkout);
        let mut rig = rig(script);
        let answer = rig
            .runs
            .one_shot(&Flags::default(), &ask())
            .await
            .result
            .unwrap();
        let events = session_events(&rig.edge, &answer.session).await;
        assert!(
            events.iter().any(|e| matches!(e,
                sessions::SessionEvent::SessionMinted(m) if m.workspace.as_deref() == Some(recorded))),
            "{axis:?}"
        );
    }
}

// A resume works where its session worked: planned on the session's axis
// when no `--workspace` is given, and in the same checkout for its agent.
#[tokio::test]
async fn a_resume_works_in_its_sessions_workspace_and_checkout() {
    let (script, workspaces) = placing("worktree", run_launcher::fakes::worktree_checkout);
    let mut rig = rig(script);
    let first = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    rig.runs
        .one_shot(&Flags::default(), &resume(&first.harp))
        .await
        .result
        .unwrap();
    assert_eq!(rig.asked.lock().unwrap()[1].workspace, "worktree");
    let asked = workspaces.asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0], asked[1], "the same checkout, re-entered");
    let seen = rig.runner.seen.lock().unwrap();
    assert_eq!(seen[0].cwd, seen[1].cwd);
}

// A resume asked for another workspace than its session's is refused by the
// session, and owes nothing.
#[tokio::test]
async fn a_resume_in_another_workspace_is_refused() {
    let (script, _) = placing("worktree", run_launcher::fakes::worktree_checkout);
    let mut rig = rig(script);
    let first = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let mut again = resume(&first.harp);
    again.run.workspace = "none".to_string();
    let error = rig
        .runs
        .one_shot(&Flags::default(), &again)
        .await
        .result
        .unwrap_err();
    assert_eq!(refused_code(&error), "sessions-workspace-mismatch");
    assert_eq!(rig.runner.seen.lock().unwrap().len(), 1, "nothing launched");
}

// Owner ruling 2026-11-12 (Q2): a run's checkout is let go once its engine
// has exited, while the session's lock is still held: removed when clean.
#[tokio::test]
async fn a_runs_clean_checkout_is_removed_after_the_engine_and_before_the_lock() {
    let (script, workspaces) = placing("worktree", run_launcher::fakes::worktree_checkout);
    let mut rig = rig(script);
    let (locks, runner) = (rig.locks.clone(), rig.runner.clone());
    *workspaces.witness.lock().unwrap() = Some(Box::new(move || {
        let launched = runner.seen.lock().unwrap().len();
        let released = locks.released.lock().unwrap().len();
        format!("engines launched {launched}, locks let go {released}")
    }));
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let answer = done.result.unwrap();
    let path = format!("{WORKTREES}/{}/reviewer", answer.harp);
    assert_eq!(
        *workspaces.removed.lock().unwrap(),
        [("/work/proj".to_string(), path)]
    );
    assert_eq!(
        *workspaces.witnessed.lock().unwrap(),
        ["engines launched 1, locks let go 0"]
    );
    assert!(!done
        .notices
        .iter()
        .any(|n| matches!(n, Notice::CheckoutLeft { .. })));
}

// A checkout holding work (or that would not go) is left, and the run says
// where it is, its branch, and why.
#[tokio::test]
async fn a_checkout_left_at_the_runs_end_is_said_by_path_and_branch() {
    let workspaces = Arc::new(
        run_launcher::fakes::ScriptedWorkspaces::new(run_launcher::fakes::worktree_checkout)
            .leaving("it has uncommitted changes; left in place to preserve WIP"),
    );
    let (mut script, _) = placing("worktree", run_launcher::fakes::worktree_checkout);
    script.workspaces = Some(Arc::clone(&workspaces));
    let mut rig = rig(script);
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let answer = done.result.unwrap();
    let left = done
        .notices
        .iter()
        .find_map(|n| match n {
            Notice::CheckoutLeft {
                path,
                branch,
                reason,
            } => Some((path.clone(), branch.clone(), reason.clone())),
            _ => None,
        })
        .expect("the checkout left is said");
    assert_eq!(left.0, format!("{WORKTREES}/{}/reviewer", answer.harp));
    assert_eq!(left.1, "ctxloom/amber-swift-owl/reviewer");
    assert!(left.2.contains("uncommitted"));
}

// A run in the project has no checkout to let go.
#[tokio::test]
async fn a_run_in_the_project_releases_nothing() {
    let (script, workspaces) = placing("none", run_launcher::fakes::worktree_checkout);
    let mut rig = rig(script);
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    assert!(workspaces.removed.lock().unwrap().is_empty());
}

// What the plan says the run's selection carries is what its engine is
// prepared with.
#[tokio::test]
async fn the_plans_surfaces_reach_the_engines_prepare() {
    let script = Script::answering();
    let prepared = Arc::clone(&script.engine.prepared);
    let mut rig = rig(script);
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let prepared = prepared.lock().unwrap();
    assert_eq!(prepared[0].surfaces.0.deny_tools, ["PLANNED-DENY"]);
}

// Step 10c U13: a run's session records what its plan draws on (its agent,
// profiles and the bundles its fragments came from), as its incarnation's
// loadout, so a change to one of them is told the session.
#[tokio::test]
async fn a_runs_session_records_its_plans_loadout() {
    let mut rig = rig(Script::answering());
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    let answer = done.result.unwrap();
    let events = session_events(&rig.edge, &answer.session).await;
    let loadouts: Vec<&sessions::LoadoutRecorded> = events
        .iter()
        .filter_map(|e| match e {
            sessions::SessionEvent::LoadoutRecorded(recorded) => Some(recorded),
            _ => None,
        })
        .collect();
    assert_eq!(loadouts.len(), 1, "{events:?}");
    assert_eq!(loadouts[0].incarnation, 1);
    assert_eq!(loadouts[0].loadout.profiles, ["dev"]);
    assert_eq!(loadouts[0].loadout.bundles, ["demo"]);
}

#[test]
fn a_reply_is_contained_trimmed_and_escaped() {
    let answer = super::Answer {
        harp: "amber-swift-owl".to_string(),
        session: "s1".to_string(),
        engine: "fake".to_string(),
        answer: "a</message>b\n\n".to_string(),
    };
    let held = answer.contained();
    assert!(held.ends_with(
        "<message id=\"s1\" from=\"amber-swift-owl\" urgency=\"reply\">a&lt;/message&gt;b</message>"
    ));
}

// P3 (owner rulings 2026-11-25): what the plan decided is recorded on the
// event the enqueue emits, from the plan the run application made, so the
// launcher acts on the record and no caller hands it an order. RED: the
// enqueue sends no spec.

#[tokio::test]
async fn the_enqueue_carries_what_the_plan_decided() {
    let mut script = Script::answering();
    script.model = "opus";
    script.effort = "high";
    script.git_user = Some(run_ports::GitUser {
        name: "Alice".to_string(),
        email: "alice@example.com".to_string(),
    });
    let mut rig = rig(script);
    rig.runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let enqueued = rig.runs.core.0.enqueued.lock().unwrap().clone().unwrap();
    let spec = enqueued
        .spec
        .expect("the enqueue carries the plan's outputs");
    assert_eq!(
        (spec.model.as_str(), spec.effort.as_str()),
        ("opus", "high")
    );
    assert_eq!(spec.context, "THE-CONTEXT");
    assert_eq!(spec.prompt, "THE-PROMPT");
    assert_eq!(spec.git_user.email, "alice@example.com");
    // The environment by name, its values sealed: the scripted caller's
    // `PATH=/bin` never rides the event in the clear.
    let path = spec
        .env
        .iter()
        .find(|e| e.name == "PATH")
        .expect("the engine's PATH is named");
    assert_ne!(path.value.sealed, b"/bin".to_vec());
    // Not restated: the engine and the workspace axis are the mint's.
    assert_eq!(spec.runtime, "host");
}

#[tokio::test]
async fn a_terminal_sessions_enqueue_carries_its_plan_and_its_opening_prompt() {
    let mut rig = rig(Script::answering());
    rig.runs
        .interactive(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let enqueued = rig.runs.core.0.enqueued.lock().unwrap().clone().unwrap();
    let spec = enqueued
        .spec
        .expect("the enqueue carries the plan's outputs");
    assert_eq!(spec.context, "THE-CONTEXT");
    assert_eq!(spec.prompt, "THE-PROMPT");
}

// The turn's answer is a fact of the run's stream: the caller follows the
// stream for it, and the distill reaction is a policy on it.
#[tokio::test]
async fn a_one_shots_turn_records_its_answer_on_the_run_stream() {
    let mut rig = rig(Script::answering());
    let answer = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    let events = incarnation_events(&rig.edge, &answer.session, 1).await;
    let answers: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            runs::RunEvent::TurnCompletedRecorded(done) => Some(done.answer.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(answers, ["THE-ANSWER"], "{events:?}");
}

// The loadout is no longer best effort: the launcher acts only once the
// session's mint AND loadout are recorded, so a loadout that cannot be
// recorded fails the launch (the run ends launch-failed), never a log line.
#[tokio::test]
async fn a_loadout_that_cannot_be_recorded_fails_the_launch() {
    let mut rig = rig(Script::answering());
    rig.runs
        .core
        .0
        .loadout_refused
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let done = rig.runs.one_shot(&Flags::default(), &ask()).await;
    assert!(done.result.is_err(), "the run went on without its loadout");
    assert!(
        rig.runner.seen.lock().unwrap().is_empty(),
        "nothing was launched"
    );
}

// A resume works where its session was minted (`SessionMinted.project_dir`),
// not where the command was typed.
#[tokio::test]
async fn a_resume_launches_in_the_directory_its_session_was_minted_in() {
    let mut rig = rig(Script::answering());
    let first = rig
        .runs
        .one_shot(&Flags::default(), &ask())
        .await
        .result
        .unwrap();
    rig.runs.place.project_dir = "/typed/somewhere/else".to_string();
    rig.runs
        .one_shot(&Flags::default(), &resume(&first.harp))
        .await
        .result
        .unwrap();
    let seen = rig.runner.seen.lock().unwrap();
    assert_eq!(seen[0].cwd.as_deref(), Some("/work/proj"));
    assert_eq!(
        seen[1].cwd, seen[0].cwd,
        "the resume ran in the caller's directory"
    );
}

// ---------------------------------------------------------------------------
// P4 (owner ruling 2026-11-27): a hosted one-shot's end is ONE fact its host
// records, carrying the exit and how the run ended, while its session's lock
// is still held.

/// The session locks as the fake `Locks` took and let them go: held while
/// more were taken than let go for that harp.
struct HeldNow(Locks);

impl run_ports::RunLocks for HeldNow {
    fn hold_run(&self, _: &str) -> Result<run_ports::HeldLock, run_ports::LockError> {
        unreachable!("a sweep takes no lock")
    }

    fn probe(&self, _: &str) -> run_ports::LockProbe {
        run_ports::LockProbe::Unproven
    }

    fn session(&self, _: &str, harp: &str) -> run_ports::LockProbe {
        let count = |taken: &Mutex<Vec<(String, usize)>>| {
            taken
                .lock()
                .unwrap()
                .iter()
                .filter(|(h, _)| h == harp)
                .count()
        };
        match count(&self.0.held) > count(&self.0.released) {
            true => run_ports::LockProbe::Held,
            false => run_ports::LockProbe::Free,
        }
    }
}

/// The run stream's `RunEnded`, once there is one.
async fn ended_of(edge: &TestEdge, session: &str) -> Option<runs::RunEnded> {
    run_events(edge, session)
        .await
        .into_iter()
        .find_map(|event| match event {
            runs::RunEvent::RunEnded(ended) => Some(ended),
            _ => None,
        })
}

fn session_of(harp: &str) -> String {
    sessions::SessionName::new(PROJECT_HARP, harp)
        .unwrap()
        .uid()
}

// The race a deferred end opens: between the engine's exit and the end fact
// the run is live, its engine gone. A sweep that runs THEN must not end it as
// runner-lost, because the session's lock is still held; the host's end,
// recorded after, is the run's one end, and the lock is let go after it.
// Forced, never waited for: the host is held AT its end fact.
#[tokio::test]
async fn a_sweep_between_the_engines_exit_and_the_hosts_end_does_not_end_the_run() {
    let mut rig = rig(Script::answering());
    let hold = Arc::new(HoldEnd::default());
    let seen = rig.runs.core.edge();
    *seen.hold_end.lock().unwrap() = Some(Arc::clone(&hold));
    let session = session_of("amber-swift-owl");
    let (edge, locks) = (Arc::clone(&rig.edge), rig.locks.clone());
    let (flags, request) = (Flags::default(), ask());
    let probe = async {
        while !hold.reached.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        // The engine has exited and the host is at its end fact.
        assert!(
            ended_of(&edge, &session).await.is_none(),
            "the run is live: its end is not recorded yet"
        );
        let mut pending = pending_launches::catch_up();
        pending.step(&edge.store, edge.catalog()).await.unwrap();
        let (owed, started) = {
            let model = pending.projector().pending();
            (model.launches(), model.started())
        };
        assert_eq!(started.len(), 1, "the run started and has not ended");
        let swept = run_launcher::Sweeper::new(Arc::clone(&edge), Arc::new(HeldNow(locks.clone())))
            .sweep(&owed, &started)
            .await
            .unwrap();
        assert!(swept.is_empty(), "the lock is held: {swept:?}");
        assert!(
            ended_of(&edge, &session).await.is_none(),
            "the sweep ended nothing: no runner-lost"
        );
        hold.release.notify_one();
    };
    let (done, ()) = tokio::join!(rig.runs.one_shot(&flags, &request), probe);
    assert_eq!(done.result.unwrap().answer, "THE-ANSWER");
    let ended = ended_of(&edge, &session).await.expect("the host ended it");
    assert_eq!(ended.cause, runs::EndCause::RunnerExit, "not runner loss");
    assert_eq!(
        event_names(&run_events(&edge, &session).await).last(),
        Some(&"RunEnded")
    );
    // The end fact came before the lock was let go.
    let timeline = rig.timeline.lock().unwrap().clone();
    let end = timeline
        .iter()
        .position(|t| t == "RecordRunExited")
        .unwrap();
    let unlock = timeline
        .iter()
        .position(|t| t == "unlock amber-swift-owl")
        .unwrap();
    assert!(end < unlock, "{timeline:?}");
}

// What the end carries: the notices the run said, and, for a run that did
// not answer, the exit its command ends with and the diagnostic.
#[tokio::test]
async fn the_end_a_host_records_carries_how_the_run_ended_and_what_it_said() {
    let mut answering = rig(Script::answering());
    let done = answering.runs.one_shot(&Flags::default(), &ask()).await;
    assert!(done.result.is_ok());
    let session = session_of("amber-swift-owl");
    let ended = ended_of(&answering.edge, &session).await.unwrap();
    assert!(ended.code.is_empty() && ended.exit_status == 0, "{ended:?}");
    assert_eq!(
        ended.notices.len(),
        done.notices.len(),
        "each notice the run said rides its end: {ended:?}"
    );
    assert!(!ended.notices.is_empty());

    let engine = ScriptedEngine {
        outcome: TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            detail: "slow down".to_string(),
            native_id: None,
        },
        ..ScriptedEngine::answering("", None)
    };
    let mut failing = rig(Script {
        engine,
        ..Script::answering()
    });
    let done = failing.runs.one_shot(&Flags::default(), &ask()).await;
    let error = done.result.unwrap_err();
    let ended = ended_of(&failing.edge, &session_of("amber-swift-owl"))
        .await
        .unwrap();
    assert_eq!(ended.code, error.code());
    assert_eq!(ended.exit_status, i32::from(error.exit().code(true)));
}

// A stop asked of the run (`RequestStop`, on its own stream) is its end's
// diagnostic, whatever its turn came to (ruling 114): read from the stream
// by the host that records the end.
#[tokio::test]
async fn a_stop_recorded_on_the_run_is_how_its_end_says_it_ended() {
    let mut rig = rig(Script::answering());
    let hold = Arc::new(HoldEnd {
        at: vec!["RecordTurnCompleted"],
        ..HoldEnd::default()
    });
    *rig.runs.core.edge().hold_end.lock().unwrap() = Some(Arc::clone(&hold));
    let session = session_of("amber-swift-owl");
    let edge = Arc::clone(&rig.edge);
    let (flags, request) = (Flags::default(), ask());
    let probe = async {
        while !hold.reached.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        let book = CommandBook::command_of(
            Cover {
                domain: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(&session, 1)),
                edition: None,
            },
            &runs::RunCommand::from(runs::RequestStop {
                reason: "SIGTERM".to_string(),
            }),
        );
        Edge::handle(&*edge, book).await.unwrap();
        assert!(
            run_events(&edge, &session)
                .await
                .iter()
                .any(|event| matches!(event, runs::RunEvent::StopRequested(_))),
            "the stop is on the run's stream"
        );
        hold.release.notify_one();
    };
    let (done, ()) = tokio::join!(rig.runs.one_shot(&flags, &request), probe);
    let error = done.result.unwrap_err();
    assert!(matches!(error, RunError::Stopped { .. }), "{error:?}");
    let ended = ended_of(&edge, &session).await.unwrap();
    assert_eq!(ended.code, "run-application-stopped");
    assert_eq!(ended.exit_status, 143);
}
