//! The doubles and the world the launcher's and the recorder's tests share (and
//! the use cases above them): an
//! edge over the kernel and an in-memory store (so a fact is applied by the
//! real run and session aggregates), a scripted way to run a command, a
//! scripted engine, and a session directory held in memory.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use angzarr_embedded::testing::{MemoryStore, Samples};
use angzarr_embedded::v1::{CommandBook, Cover, EventBook, EventPage, ReferenceBook, Uuid};
use angzarr_embedded::{
    Answer, Answered, CommandBookExt, Failure, Handled, Kernel, OnRetryable, Payload, Registry,
    Rejected, Sampled, StoreError, StreamRef,
};
use run_ports::{
    check_rel, Edge, Engine, EngineError, Exit, HomeFile, LaunchFailure, Limits, PrepareRequest,
    Prepared, RecordsError, RunnerLauncher, Running, SessionRecords, TurnCommand, TurnLaunch,
    TurnOutcome, TurnOutput, TurnRequest, Unserved,
};
use runs::{RunEvent, RunMode};
use sessions::{Origin, SessionEvent};

use crate::{spec_of, Order, Recording};
use run_ports::TestSealing;

pub const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";
pub const HARP: &str = "amber-swift-owl";

/// An edge over the kernel and an in-memory store: the real aggregates.
pub struct TestEdge {
    registry: Registry,
    pub store: MemoryStore,
    samples: Mutex<Samples>,
    /// The store's clock: the seconds the kernel stamps its latest command
    /// at, and how far [`TestEdge::advance`] moved every later one.
    clock: Mutex<StoreClock>,
    /// The order the run [`enqueued_by`] records is of, as the plan of that
    /// run decided it: its mint's engine, its loadout, its spec.
    pub recorded: Mutex<Option<Order>>,
    launches: pending_launches::PendingLaunches,
    stations: station_index::StationIndexes,
}

/// What the edge's store clock has been moved by and last read.
#[derive(Default)]
struct StoreClock {
    skew: i64,
    at: i64,
}

impl Default for TestEdge {
    fn default() -> TestEdge {
        TestEdge::new()
    }
}

impl TestEdge {
    pub fn new() -> TestEdge {
        let mut registry = Registry::new();
        let once = "each aggregate registers once";
        sessions::register_session(&mut registry, sessions::SessionAggregate::default).expect(once);
        registry
            .upcast_with(sessions::SESSION_DOMAIN, sessions::session_upcaster())
            .expect(once);
        sessions::register_name_claim(&mut registry, sessions::NameClaimAggregate::default)
            .expect(once);
        runs::register_run(&mut registry, runs::RunAggregate::default).expect(once);
        // A project's harp, which a session's resource name is built on.
        projects::register_project(&mut registry, projects::ProjectAggregate::default).expect(once);
        // A project's trust (step 8 U1), which the daemon's trust index folds.
        trust::register_trust(&mut registry, trust::TrustAggregate::default).expect(once);
        // A site's station attachment, which the daemon's station index folds.
        station::register_station(&mut registry, station::StationAggregate::default).expect(once);
        // A library tree (step 10a U0), which the daemon's checkouts fold.
        library_tree::register_library(&mut registry, library_tree::LibraryAggregate::default)
            .expect(once);
        registry
            .upcast_with(
                library_tree::LIBRARY_DOMAIN,
                library_tree::library_upcaster(),
            )
            .expect(once);
        // Who views a library tree: opened and closed by policies on the
        // runs' events, announced to by policies on the library's.
        tree_viewers::register_tree_viewers(
            &mut registry,
            tree_viewers::TreeViewersAggregate::default,
        )
        .expect(once);
        // The cross-domain policies the daemon registers: a run's end told to
        // its session is one.
        ctxloom_policies::register(&mut registry);
        // The pending launches, folded inline as the daemon's kernel folds
        // them: what the runner under test reads.
        let launches = pending_launches::PendingLaunches::default();
        registry
            .described_projector(pending_launches::descriptor(), launches.clone())
            .expect(once);
        // The station index, folded inline as the daemon's kernel folds it.
        let stations = station_index::StationIndexes::default();
        registry
            .described_projector(station_index::descriptor(), stations.clone())
            .expect(once);
        TestEdge {
            registry,
            launches,
            stations,
            store: MemoryStore::default(),
            samples: Mutex::new(Samples::starting_at(1_000)),
            clock: Mutex::new(StoreClock { skew: 0, at: 1_000 }),
            recorded: Mutex::new(None),
        }
    }

    /// Move the store's clock on by `seconds`: every command after it is
    /// recorded that much later, as a daemon whose lease's time passes records.
    // A test double shipped for tests only; its tests are the callers', not its own.
    #[cfg_attr(test, mutants::skip)]
    pub fn advance(&self, seconds: u32) {
        let mut clock = self.clock.lock().unwrap();
        clock.skew += i64::from(seconds);
        clock.at += i64::from(seconds);
    }

    /// The store's clock now: where the latest command was recorded, moved by
    /// every [`advance`](TestEdge::advance) since.
    // A test double shipped for tests only; its tests are the callers', not its own.
    #[cfg_attr(test, mutants::skip)]
    pub fn now(&self) -> angzarr_embedded::Timestamp {
        angzarr_embedded::Timestamp {
            seconds: self.clock.lock().unwrap().at,
            nanos: 0,
        }
    }

    /// The station index this edge's kernel folds inline.
    // A test double shipped for tests only; its tests are the callers', not its own.
    #[cfg_attr(test, mutants::skip)]
    pub fn stations(&self) -> station_index::StationIndexes {
        self.stations.clone()
    }

    /// The pending launches this edge's kernel folds inline.
    // A test double shipped for tests only; its tests are the callers', not its own.
    #[cfg_attr(test, mutants::skip)]
    pub fn launches(&self) -> pending_launches::PendingLaunches {
        self.launches.clone()
    }

    // A test double shipped for tests only; its tests are the callers', not its own.
    #[cfg_attr(test, mutants::skip)]
    pub fn catalog(&self) -> &angzarr_embedded::Catalog {
        self.registry.catalog()
    }
}

impl Edge for TestEdge {
    async fn serve(&self, book: CommandBook, _: run_ports::Arrival) -> Result<Answered, Unserved> {
        self.handle(book).await.map_err(Unserved::Failed)
    }

    async fn serve_record(
        &self,
        book: ReferenceBook,
        _: run_ports::Arrival,
    ) -> Result<Answered, Unserved> {
        self.record(book).await.map_err(Unserved::Failed)
    }

    // A test double shipped for tests only; its tests are the callers', not its own.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test fake's own in-memory kernel, never the store"
    )]
    #[cfg_attr(test, mutants::skip)]
    async fn handle(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        let mut sampled: Sampled = self.samples.lock().unwrap().next_sample();
        {
            let mut clock = self.clock.lock().unwrap();
            sampled.now.seconds += clock.skew;
            clock.at = sampled.now.seconds;
        }
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let cover = book.cover.clone();
        // Boxed: the kernel's future is large, and every caller that awaits
        // this method holds it in its own, so the test threads' 2 MiB.
        let handled = match Box::pin(kernel.handle_any(&self.store, book, &sampled)).await {
            Ok(Answer::Accepted(handled)) => handled,
            Ok(Answer::Refused(rejected)) => return Err(Failure::Rejected(rejected)),
            Err(failure) => return Err(widen(failure)),
        };
        Ok(answered(handled, cover))
    }

    // A test double shipped for tests only; its tests are the callers', not its own.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test fake's own in-memory kernel, never the store"
    )]
    #[cfg_attr(test, mutants::skip)]
    async fn record(&self, book: ReferenceBook) -> Result<Answered, Failure<Rejected>> {
        let mut sampled: Sampled = self.samples.lock().unwrap().next_sample();
        {
            let mut clock = self.clock.lock().unwrap();
            sampled.now.seconds += clock.skew;
            clock.at = sampled.now.seconds;
        }
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let cover = book.cover.clone();
        let handled = Box::pin(kernel.record_any(&self.store, book, &sampled))
            .await
            .map_err(widen)?;
        Ok(answered(handled, cover))
    }

    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        let slice =
            angzarr_embedded::angzarr_ports::EventStore::read(&self.store, stream, from, None)
                .await?;
        Ok(slice.pages)
    }

    async fn head(&self, cover: &Cover) -> Result<u64, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        Ok(
            angzarr_embedded::angzarr_ports::EventStore::head(&self.store, stream)
                .await?
                .next_sequence,
        )
    }
}

/// A failure that cannot be a refusal, as one that may.
fn widen(failure: Failure<std::convert::Infallible>) -> Failure<Rejected> {
    match failure {
        Failure::Rejected(never) => match never {},
        Failure::Downstream(downstream) => Failure::Downstream(downstream),
        Failure::Kernel(error) => Failure::Kernel(error),
        Failure::Projection {
            committed,
            failures,
            dead_letters,
        } => Failure::Projection {
            committed,
            failures,
            dead_letters,
        },
    }
}

fn answered(handled: Handled, cover: Option<Cover>) -> Answered {
    let events = handled
        .books()
        .into_iter()
        .find(|book| book.cover == cover)
        .unwrap_or(EventBook {
            cover,
            ..EventBook::default()
        });
    Answered::Accepted {
        events: Some(events),
        delivery: handled.delivery(),
    }
}

pub fn uuid(text: &str) -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::parse_str(text).unwrap().as_bytes())
}

pub fn session_cover(session: &str) -> Cover {
    Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(uuid(session)),
        edition: None,
    }
}

pub fn run_cover(session: &str) -> Cover {
    Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(session, 1)),
        edition: None,
    }
}

fn command_book(cover: Cover, payload: angzarr_embedded::Any) -> CommandBook {
    CommandBook::command(cover, payload)
}

/// Mint `session` as `harp` and enqueue its first run, as a one-shot is.
pub async fn enqueued(edge: &TestEdge, session: &str, harp: &str) {
    enqueued_by(edge, session, harp, "").await;
}

/// The session's mint, its first incarnation's loadout and, for a resume, the
/// engine's own session bound: what the record holds of a session before its
/// run is launched.
async fn session_recorded(edge: &TestEdge, session: &str, harp: &str, order: Option<&Order>) {
    let mint: sessions::SessionCommand = sessions::MintSession {
        harp: harp.to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: match order {
            Some(order) => order.cwd.clone().unwrap_or_default(),
            None => "/work/proj".to_string(),
        },
        output_dir: format!("/out/{harp}"),
        engine: order
            .as_ref()
            .map_or_else(|| "fake".to_string(), |o| o.engine.clone()),
        origin: Origin::Oneshot,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: order
            .map(|o| match o.workspace.axis {
                crate::Axis::Worktree => "worktree".to_string(),
                crate::Axis::None => "none".to_string(),
            })
            .unwrap_or_default(),
        title: None,
        runtime: String::new(),
    }
    .into();
    edge.handle(command_book(session_cover(session), mint.to_any()))
        .await
        .unwrap();
    if let Some(order) = order {
        if let Some(native) = &order.resume {
            let bind = sessions::BindEngineSession {
                native_id: native.clone(),
                transcript_path: String::new(),
                engine_version: None,
            };
            edge.record(sessions::fact_book(
                session_cover(session),
                &bind,
                &format!("bind:{session}:{native}"),
            ))
            .await
            .unwrap();
        }
    }
}

/// [`enqueued`], its lease taken by `holder` (empty: none is taken, the run
/// is no one's).
pub async fn enqueued_by(edge: &TestEdge, session: &str, harp: &str, holder: &str) {
    let order = edge.recorded.lock().unwrap().clone();
    session_recorded(edge, session, harp, order.as_ref()).await;
    let spec = order.as_ref().map(|order| {
        spec_of(
            order,
            Recording {
                program_dir: "",
                workspace_dir: &order.workspace.work_dir,
                runtime: "host",
                distill: None,
                project: "",
                title: None,
            },
            &TestSealing,
        )
        .expect("a test order is sealed")
    });
    let grant = order.as_ref().map(|order| runs::Grant {
        mcp_servers: Vec::new(),
        permissions: order.permissions.clone().unwrap_or_default(),
        footprint: None,
        withheld_servers: Vec::new(),
    });
    let enqueue: runs::RunCommand = runs::EnqueueRun {
        face: None,
        session: session.to_string(),
        incarnation: 1,
        mode: match order.as_ref().is_some_and(|o| o.interactive) {
            true => RunMode::Interactive,
            false => RunMode::OneShot,
        },
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: runs::CredentialEvidence {
            file_only: false,
            builtin_variables: Vec::new(),
            accepted_variables: Vec::new(),
            accepted_set: false,
        },
        fatal_findings: 0,
        fatal: Vec::new(),
        grant,
        untrusted_settings: Vec::new(),
        spec,
        session_runtime: String::new(),
        owner: None,
        harp: String::new(),
        open_incarnation: None,
        location: None,
    }
    .into();
    edge.handle(command_book(run_cover(session), enqueue.to_any()))
        .await
        .unwrap();
    // The run's loadout, recorded on the run once it is enqueued: what a
    // launcher waits for.
    if let Some(order) = &order {
        let loadout = runs::Loadout {
            agent: order.workspace.agent.clone(),
            ..Default::default()
        };
        edge.record(runs::loadout_book(session, 1, 0, loadout))
            .await
            .unwrap();
    }
    let holder = match (holder.is_empty(), order.is_some()) {
        (false, _) => holder,
        (true, true) => HOLDER,
        (true, false) => return,
    };
    let run = runs::run_root(session, 1);
    edge.record(runs_application::lease_taken_book(
        &run,
        holder,
        run_ports::LEASE_SECONDS,
    ))
    .await
    .unwrap();
}

/// The run stream's events, decoded.
pub async fn run_events(edge: &TestEdge, session: &str) -> Vec<RunEvent> {
    events_of(edge.events(&run_cover(session), 0).await.unwrap())
        .iter()
        .map(|any| RunEvent::from_any(any).unwrap())
        .collect()
}

/// The run stream's pages, as a store holds them.
// A test double shipped for tests only; its tests are the callers', not its own.
#[cfg_attr(test, mutants::skip)]
pub async fn run_pages(edge: &TestEdge, session: &str) -> Vec<EventPage> {
    edge.events(&run_cover(session), 0).await.unwrap()
}

/// The session stream's events, decoded.
pub async fn session_events(edge: &TestEdge, session: &str) -> Vec<SessionEvent> {
    events_of(edge.events(&session_cover(session), 0).await.unwrap())
        .iter()
        .map(|any| SessionEvent::from_any(any).unwrap())
        .collect()
}

fn events_of(pages: Vec<EventPage>) -> Vec<angzarr_embedded::Any> {
    pages
        .into_iter()
        .filter_map(|page| match page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => Some(any),
            _ => None,
        })
        .collect()
}

/// The names of the run's events, in order.
pub fn names(events: &[RunEvent]) -> Vec<&'static str> {
    events
        .iter()
        // The lease and the loadout are the rig's own setup, and the exit's
        // own release, not the launcher's doing.
        .filter(|event| {
            !matches!(
                event,
                RunEvent::LeaseTaken(_) | RunEvent::LeaseReleased(_) | RunEvent::LoadoutRecorded(_)
            )
        })
        .map(|event| match event {
            RunEvent::RunEnqueued(_) => "RunEnqueued",
            RunEvent::RunnerAttachedRecorded(_) => "RunnerAttached",
            RunEvent::RunnerStartedRecorded(_) => "RunnerStarted",
            RunEvent::TurnStartedRecorded(_) => "TurnStarted",
            RunEvent::TurnCompletedRecorded(_) => "TurnCompleted",
            RunEvent::TurnFailedRecorded(_) => "TurnFailed",
            RunEvent::RunEnded(_) => "RunEnded",
            _ => "other",
        })
        .collect()
}

/// What a spawned command does while it runs.
pub type Window = Arc<dyn Fn() + Send + Sync>;

/// A command run that answers as scripted, and remembers what it was given.
#[derive(Clone)]
pub struct ScriptedRunner {
    pub answer: TurnLaunch,
    pub seen: Arc<Mutex<Vec<TurnCommand>>>,
    /// The commands given a terminal.
    pub seen_terminal: Arc<Mutex<Vec<TurnCommand>>>,
    /// What the command's process does while it runs, silent: a test's
    /// window onto the store at the moment of a spawn.
    pub during: Arc<Mutex<Option<Window>>>,
    /// A window onto the store INSIDE the spawn, before the pid is known to
    /// the caller.
    pub at_spawn: Arc<Mutex<Option<Window>>>,
    /// The pid of the spawned command.
    pub pid: u32,
    /// What finding the program answers; none, the program as named.
    pub finds: Option<Result<String, run_ports::ProgramNotFound>>,
}

/// The pid a scripted command has.
pub const SCRIPTED_PID: u32 = 4242;

/// A scripted command, spawned and running.
struct ScriptedRunning {
    pid: u32,
    answer: TurnLaunch,
    during: Option<Window>,
}

impl Running for ScriptedRunning {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn finish(self: Box<Self>) -> Result<TurnOutput, LaunchFailure> {
        if let Some(during) = &self.during {
            during();
        }
        match self.answer {
            TurnLaunch::Over(output) => Ok(output),
            TurnLaunch::NotStarted(failure) => Err(failure),
        }
    }
}

impl ScriptedRunner {
    pub fn exits(code: i32) -> ScriptedRunner {
        ScriptedRunner::answering(TurnLaunch::Over(TurnOutput {
            exit: Exit {
                code: Some(code),
                signal: None,
            },
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: false,
            truncated: false,
            drain_incomplete: false,
        }))
    }

    pub fn answering(answer: TurnLaunch) -> ScriptedRunner {
        ScriptedRunner {
            answer,
            seen: Arc::default(),
            seen_terminal: Arc::default(),
            during: Arc::default(),
            at_spawn: Arc::default(),
            pid: SCRIPTED_PID,
            finds: None,
        }
    }

    /// The same, finding every program as `finds` says.
    pub fn finding(self, finds: Result<String, run_ports::ProgramNotFound>) -> ScriptedRunner {
        ScriptedRunner {
            finds: Some(finds),
            ..self
        }
    }

    /// The spawn: a scripted refusal is a command that never started.
    fn spawn(&self) -> Result<Box<dyn Running>, LaunchFailure> {
        let at_spawn = self.at_spawn.lock().unwrap().clone();
        if let Some(at_spawn) = at_spawn {
            at_spawn();
        }
        if let TurnLaunch::NotStarted(failure) = &self.answer {
            return Err(failure.clone());
        }
        Ok(Box::new(ScriptedRunning {
            pid: self.pid,
            answer: self.answer.clone(),
            during: self.during.lock().unwrap().clone(),
        }))
    }
}

impl RunnerLauncher for ScriptedRunner {
    fn launch_piped(
        &self,
        _: &run_ports::TurnCommand,
    ) -> Result<run_ports::PipedProcess, run_ports::LaunchFailure> {
        unreachable!("this fake hosts no piped process")
    }

    fn launch(&self, command: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        self.seen.lock().unwrap().push(command.clone());
        self.spawn()
    }

    fn launch_terminal(&self, command: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        self.seen_terminal.lock().unwrap().push(command.clone());
        self.spawn()
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, run_ports::ProgramNotFound> {
        self.finds
            .clone()
            .unwrap_or_else(|| Ok(command.program.clone()))
    }
}

/// An engine that puts the context in its home, drives a command that names
/// it, and reads any output as it was scripted to.
#[derive(Clone)]
pub struct ScriptedEngine {
    pub outcome: TurnOutcome,
    pub refuses_to_drive: bool,
    /// What its prepare says it left out of the home (owner ruling 169).
    pub left_out: Vec<run_ports::LeftOut>,
    /// Every prepare it was asked, shared by its clones.
    pub prepared: Arc<Mutex<Vec<PrepareRequest>>>,
    /// Whether it advises (owner ruling 168): one notice for every plan it
    /// is asked of, the plans it was asked of kept in `advised`.
    pub advises: bool,
    pub advised: Arc<Mutex<Vec<run_ports::Planned>>>,
    /// Whether it withholds ([`Engine::withhold`]): every server it is asked of, by the variable
    /// `KEY`, the environment it was asked with kept in `withheld_asked`.
    pub withholds: bool,
    pub withheld_asked: Arc<Mutex<Vec<std::collections::BTreeMap<String, String>>>>,
    /// How it is handed a credential (its `credentials`).
    pub credentials: run_ports::Credentials,
}

impl ScriptedEngine {
    pub fn answering(answer: &str, native_id: Option<&str>) -> ScriptedEngine {
        ScriptedEngine {
            outcome: TurnOutcome::Answered {
                answer: answer.to_string(),
                native_id: native_id.map(String::from),
            },
            refuses_to_drive: false,
            left_out: Vec::new(),
            prepared: Arc::default(),
            advises: false,
            advised: Arc::default(),
            withholds: false,
            withheld_asked: Arc::default(),
            credentials: run_ports::Credentials::default(),
        }
    }

    /// The same, saying it left the user's settings at [`LEFT_OUT`] out.
    // A test double shipped for tests only; its tests are the callers' own.
    #[cfg_attr(test, mutants::skip)]
    pub fn leaving_out(self) -> ScriptedEngine {
        ScriptedEngine {
            left_out: vec![run_ports::LeftOut {
                engine: "fake".to_string(),
                path: LEFT_OUT.to_string(),
            }],
            ..self
        }
    }
}

impl Engine for ScriptedEngine {
    fn name(&self) -> &str {
        "fake"
    }

    fn credentials(&self) -> run_ports::Credentials {
        self.credentials
    }

    fn advise(&self, planned: &run_ports::Planned) -> Vec<run_ports::Advice> {
        self.advised.lock().unwrap().push(planned.clone());
        if !self.advises {
            return Vec::new();
        }
        vec![Box::new(EngineError::NotYet {
            engine: "fake".to_string(),
            operation: "advice".to_string(),
        })]
    }

    fn withhold(
        &self,
        servers: &[surface_ports::McpServer],
        env: &std::collections::BTreeMap<String, String>,
    ) -> Vec<run_ports::ServerWithheld> {
        self.withheld_asked.lock().unwrap().push(env.clone());
        if !self.withholds {
            return Vec::new();
        }
        servers
            .iter()
            .map(|server| run_ports::ServerWithheld {
                server: server.name.clone(),
                variable: "KEY".to_string(),
                advice: Box::new(EngineError::NotYet {
                    engine: "fake".to_string(),
                    operation: "withhold".to_string(),
                }),
            })
            .collect()
    }

    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        self.prepared.lock().unwrap().push(request.clone());
        let mut files = vec![HomeFile {
            executable: false,
            rel: "ctx.md".to_string(),
            bytes: request.context.clone().into_bytes(),
        }];
        // The permissions document, where this engine reads it: as given.
        if let Some(document) = &request.permissions {
            files.push(HomeFile {
                executable: false,
                rel: "permissions.json".to_string(),
                bytes: document.clone().into_bytes(),
            });
        }
        Ok(Prepared {
            files,
            copy_in: Vec::new(),
            seeds: Vec::new(),
            context_path: format!("{}/ctx.md", request.home),
            left_out: self.left_out.clone(),
            workspace_files: Vec::new(),
        })
    }

    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        if self.refuses_to_drive {
            return Err(EngineError::NotYet {
                engine: "fake".to_string(),
                operation: "drive_turn".to_string(),
            });
        }
        let mut command = TurnCommand::new(if request.settings.command.is_empty() {
            "fake"
        } else {
            request.settings.command.as_str()
        });
        command.args = vec![request.context_path.clone()];
        if let Some(native) = &request.resume {
            command.args.push(format!("--resume={native}"));
        }
        if !request.model.is_empty() {
            command.args.push(format!("--model={}", request.model));
        }
        if !request.effort.is_empty() {
            command.args.push(format!("--effort={}", request.effort));
        }
        // A turn offered no approval prompt says so (step 8: a launch with
        // no context carries no ctxloom server).
        if !request.approval_prompt {
            command.args.push("--no-approval-prompt".to_string());
        }
        command.env = request.env.clone();
        command.stdin = request.prompt.clone().into_bytes();
        command.cwd = request.cwd.clone();
        Ok(command)
    }

    fn finish_turn(&self, _: &TurnOutput) -> TurnOutcome {
        self.outcome.clone()
    }

    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        let mut command = TurnCommand::new(if request.settings.command.is_empty() {
            "fake-terminal"
        } else {
            request.settings.command.as_str()
        });
        command.args = vec![request.context_path.clone(), request.prompt.clone()];
        if let Some(native) = &request.resume {
            command.args.push(format!("--resume={native}"));
        }
        if !request.model.is_empty() {
            command.args.push(format!("--model={}", request.model));
        }
        if !request.effort.is_empty() {
            command.args.push(format!("--effort={}", request.effort));
        }
        command.env = request.env.clone();
        command.cwd = request.cwd.clone();
        Ok(command)
    }
}

/// An engine that relocates a config dir of its own (`FAKE_CONFIG_DIR`, a
/// name it computes), and is otherwise `0`.
pub struct Relocating(pub ScriptedEngine);

impl Relocating {
    fn relocated(command: Result<TurnCommand, EngineError>) -> Result<TurnCommand, EngineError> {
        command.map(|mut command| {
            command
                .env
                .insert("FAKE_CONFIG_DIR".to_string(), "/session/config".to_string());
            command
        })
    }
}

// A test double shipped for tests only; its tests are the callers' own.
#[cfg_attr(test, mutants::skip)]
impl Engine for Relocating {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        self.0.prepare(request)
    }
    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        Relocating::relocated(self.0.drive_turn(request))
    }
    fn finish_turn(&self, output: &TurnOutput) -> TurnOutcome {
        self.0.finish_turn(output)
    }
    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        Relocating::relocated(self.0.drive_interactive(request))
    }
}

/// An engine that asks for credentials as `1` says, and is otherwise `0`.
pub struct Credentialed(pub ScriptedEngine, pub run_ports::Credentials);

// A test double shipped for tests only; its tests are the callers' own.
#[cfg_attr(test, mutants::skip)]
impl Engine for Credentialed {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        self.0.prepare(request)
    }
    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_turn(request)
    }
    fn finish_turn(&self, output: &TurnOutput) -> TurnOutcome {
        self.0.finish_turn(output)
    }
    fn credentials(&self) -> run_ports::Credentials {
        self.1
    }
    fn advise(&self, planned: &run_ports::Planned) -> Vec<run_ports::Advice> {
        self.0.advise(planned)
    }
    fn withhold(
        &self,
        servers: &[surface_ports::McpServer],
        env: &std::collections::BTreeMap<String, String>,
    ) -> Vec<run_ports::ServerWithheld> {
        self.0.withhold(servers, env)
    }
    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_interactive(request)
    }
}

/// An engine that merges into its home's `state.json` (as claude does into
/// `.claude.json`): it writes what it was handed of it, then `+` and the
/// directory it runs in, and is otherwise `0`.
pub struct Merging(pub ScriptedEngine);

// A test double shipped for tests only; its tests are the callers' own.
#[cfg_attr(test, mutants::skip)]
impl Engine for Merging {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        let mut prepared = self.0.prepare(request)?;
        let mut bytes = request
            .existing
            .get("state.json")
            .cloned()
            .unwrap_or_default();
        bytes.extend_from_slice(format!("+{}", request.cwd.clone().unwrap_or_default()).as_bytes());
        prepared.files.push(HomeFile {
            executable: false,
            rel: "state.json".to_string(),
            bytes,
        });
        Ok(prepared)
    }
    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_turn(request)
    }
    fn finish_turn(&self, output: &TurnOutput) -> TurnOutcome {
        self.0.finish_turn(output)
    }
    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_interactive(request)
    }
    fn merges(&self) -> &'static [&'static str] {
        &["state.json"]
    }
}

/// An engine whose launch carries files it reads only from where it works
/// (`PLACED`, under `.placed/`), as claude's commands and skills under
/// `session_home: host`.
pub struct Placing(pub ScriptedEngine);

/// What [`Placing`] carries into the directory it works in.
pub const PLACED: &str = ".placed/command.md";

/// The script [`Placing`] carries, executable, into the directory it works
/// in and into its home (as a skill's declared script).
pub const PLACED_SCRIPT: &str = ".placed/run.sh";

// A test double shipped for tests only; its tests are the callers' own.
#[cfg_attr(test, mutants::skip)]
impl Engine for Placing {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        let mut prepared = self.0.prepare(request)?;
        prepared.workspace_files.push(HomeFile {
            executable: false,
            rel: PLACED.to_string(),
            bytes: b"PLACED".to_vec(),
        });
        let script = HomeFile {
            executable: true,
            rel: PLACED_SCRIPT.to_string(),
            bytes: b"#!/bin/sh\n".to_vec(),
        };
        prepared.workspace_files.push(script.clone());
        prepared.files.push(script);
        Ok(prepared)
    }
    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_turn(request)
    }
    fn finish_turn(&self, output: &TurnOutput) -> TurnOutcome {
        self.0.finish_turn(output)
    }
    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_interactive(request)
    }
    fn workspace_patterns(&self, _: run_ports::SessionHome) -> Vec<String> {
        vec![".placed/".to_string()]
    }
}

/// An engine that seeds its home with `seed.json` (`SEED`), once.
#[derive(Clone)]
pub struct Seeding(pub ScriptedEngine);

/// What [`Seeding`] seeds its home with.
pub const SEED: &[u8] = b"{\"recent\":[]}";

// A test double shipped for tests only; its tests are the callers' own.
#[cfg_attr(test, mutants::skip)]
impl Engine for Seeding {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        let mut prepared = self.0.prepare(request)?;
        prepared.seeds.push(HomeFile {
            executable: false,
            rel: "seed.json".to_string(),
            bytes: SEED.to_vec(),
        });
        Ok(prepared)
    }
    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_turn(request)
    }
    fn finish_turn(&self, output: &TurnOutput) -> TurnOutcome {
        self.0.finish_turn(output)
    }
    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        self.0.drive_interactive(request)
    }
}

/// A path of the user's own settings a [`ScriptedEngine`] can say it left
/// out of its home (owner ruling 169).
pub const LEFT_OUT: &str = "/home/u/.fake/settings.json";

/// A file of a session directory, by its harp and relative path.
type Files = BTreeMap<(String, String), Vec<u8>>;

/// A session directory held in memory, shared by every clone.
#[derive(Clone, Default)]
pub struct MemoryRecords {
    files: Arc<Mutex<Files>>,
    /// The files written executable, by harp and path.
    executable: Arc<Mutex<std::collections::BTreeSet<(String, String)>>>,
    /// A path prefix whose writes the system refuses.
    pub refuses: Arc<Mutex<Option<String>>>,
}

impl MemoryRecords {
    /// Whether `rel` of `harp` was ever written executable.
    pub fn is_executable(&self, harp: &str, rel: &str) -> bool {
        self.executable
            .lock()
            .unwrap()
            .contains(&(harp.to_string(), rel.to_string()))
    }

    pub fn text(&self, harp: &str, rel: &str) -> Option<String> {
        self.files
            .lock()
            .unwrap()
            .get(&(harp.to_string(), rel.to_string()))
            .map(|bytes| String::from_utf8(bytes.clone()).unwrap())
    }

    // A test double shipped for tests only; its tests are the callers', not its own.
    #[cfg_attr(test, mutants::skip)]
    pub fn names(&self, harp: &str) -> Vec<String> {
        self.files
            .lock()
            .unwrap()
            .keys()
            .filter(|(h, _)| h == harp)
            .map(|(_, rel)| rel.clone())
            .collect()
    }

    // A test double shipped for tests only; its tests are the callers', not its own.
    #[cfg_attr(test, mutants::skip)]
    fn denied(&self, harp: &str, rel: &str) -> Result<(), RecordsError> {
        match self.refuses.lock().unwrap().as_deref() {
            Some(prefix) if rel.starts_with(prefix) => Err(RecordsError::Io {
                harp: harp.to_string(),
                rel: rel.to_string(),
                ext_err_txt: "permission denied".to_string(),
            }),
            _ => Ok(()),
        }
    }
}

impl SessionRecords for MemoryRecords {
    fn dir(&self, harp: &str) -> String {
        format!("/home/u/.ctxloom/projects/p-1/sessions/{harp}")
    }

    // A test double shipped for tests only; its tests are the callers'
    // (run-application's mint tests), not its own.
    #[cfg_attr(test, mutants::skip)]
    fn exists(&mut self, harp: &str) -> bool {
        !self.names(harp).is_empty()
    }

    fn write(&mut self, harp: &str, rel: &str, bytes: &[u8]) -> Result<(), RecordsError> {
        check_rel(rel)?;
        self.denied(harp, rel)?;
        self.files
            .lock()
            .unwrap()
            .insert((harp.to_string(), rel.to_string()), bytes.to_vec());
        Ok(())
    }

    fn write_executable(
        &mut self,
        harp: &str,
        rel: &str,
        bytes: &[u8],
    ) -> Result<(), RecordsError> {
        self.write(harp, rel, bytes)?;
        self.executable
            .lock()
            .unwrap()
            .insert((harp.to_string(), rel.to_string()));
        Ok(())
    }

    fn append(&mut self, harp: &str, rel: &str, bytes: &[u8]) -> Result<(), RecordsError> {
        check_rel(rel)?;
        self.denied(harp, rel)?;
        self.files
            .lock()
            .unwrap()
            .entry((harp.to_string(), rel.to_string()))
            .or_default()
            .extend_from_slice(bytes);
        Ok(())
    }

    fn read(&mut self, harp: &str, rel: &str) -> Result<Option<Vec<u8>>, RecordsError> {
        check_rel(rel)?;
        Ok(self
            .files
            .lock()
            .unwrap()
            .get(&(harp.to_string(), rel.to_string()))
            .cloned())
    }
}

/// The order a one-shot places.
pub fn order(engine: &str) -> Order {
    Order {
        harp: HARP.to_string(),
        engine: engine.to_string(),
        context: "THE-CONTEXT".to_string(),
        prompt: "THE-PROMPT".to_string(),
        env: BTreeMap::from([("PATH".to_string(), "/bin".to_string())]),
        user_home: None,
        cwd: Some("/work/proj".to_string()),
        workspace: Default::default(),
        interactive: false,
        model: String::new(),
        effort: String::new(),
        permissions: None,
        settings: Default::default(),
        dotenv: run_ports::ProjectDotenv::default(),
        owned: Vec::new(),
        git_user: None,
        resume: None,
        surfaces: Default::default(),
    }
}

/// A launcher over `edge` for the run `placed` describes: the edge records
/// that run's plan, the launcher claims it and seals with the test's sealing.
pub fn launcher(
    edge: Arc<TestEdge>,
    runner: ScriptedRunner,
    records: MemoryRecords,
    engines: Vec<Arc<dyn Engine>>,
    placed: Placed,
) -> crate::Launcher<TestEdge, ScriptedRunner, MemoryRecords> {
    *edge.recorded.lock().unwrap() = placed.order;
    crate::Launcher::new(
        edge,
        runner,
        records,
        engines,
        placed.holder,
        Arc::new(TestSealing),
        Limits::new(std::time::Duration::from_secs(5)),
    )
}

/// The lease holder the rig's launcher is, and the one its enqueued run's
/// lease is taken by when the run is the rig's own.
pub const HOLDER: &str = "daemon:1";

/// The order a test's run is of, and the holder the rig's launcher is: its
/// run's lease is its own only when the order is given.
pub struct Placed {
    pub holder: String,
    pub order: Option<Order>,
}

impl Placed {
    /// A rig whose launcher holds no run's lease: every run is another
    /// process's.
    pub fn none() -> Placed {
        Placed {
            holder: HOLDER.to_string(),
            order: None,
        }
    }
}

/// `order` is the plan of the run [`enqueued`] records, which this process
/// enqueued.
pub fn orders_with(order: Order) -> Placed {
    Placed {
        holder: HOLDER.to_string(),
        order: Some(order),
    }
}

/// A workspaces port that answers every prepare as scripted and every
/// removal with `removal`, and keeps what it was asked.
pub struct ScriptedWorkspaces {
    pub answer: fn(
        &isolation_ports::Request,
    ) -> Result<isolation_ports::Checkout, isolation_ports::Failure>,
    pub removal: isolation_ports::Removal,
    pub asked: Mutex<Vec<isolation_ports::Request>>,
    /// Each removal asked: the repository and the checkout.
    pub removed: Mutex<Vec<(String, String)>>,
    /// Every file placed in a checkout, `<checkout>/<rel>`, and every one
    /// taken out (`-<checkout>/<rel>`), in order, beside the removals
    /// (`remove <checkout>`).
    pub files: Mutex<Vec<String>>,
    /// Asked at each removal, its answer kept in `witnessed`: what the
    /// caller's world was then.
    pub witness: Mutex<Option<Witness>>,
    pub witnessed: Mutex<Vec<String>>,
}

/// What a test reads of its world at the instant a checkout is removed.
pub type Witness = Box<dyn Fn() -> String + Send>;

impl ScriptedWorkspaces {
    pub fn new(
        answer: fn(
            &isolation_ports::Request,
        ) -> Result<isolation_ports::Checkout, isolation_ports::Failure>,
    ) -> ScriptedWorkspaces {
        ScriptedWorkspaces {
            answer,
            removal: isolation_ports::Removal::Removed,
            asked: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
            files: Mutex::new(Vec::new()),
            witness: Mutex::new(None),
            witnessed: Mutex::new(Vec::new()),
        }
    }

    /// The same, leaving every checkout it is asked to remove, for `why`.
    // A test double shipped for tests only; its tests are the callers' own.
    #[cfg_attr(test, mutants::skip)]
    pub fn leaving(self, why: &str) -> ScriptedWorkspaces {
        ScriptedWorkspaces {
            removal: isolation_ports::Removal::Left(why.to_string()),
            ..self
        }
    }
}

impl isolation_ports::Workspaces for ScriptedWorkspaces {
    fn prepare(
        &self,
        request: &isolation_ports::Request,
    ) -> Result<isolation_ports::Checkout, isolation_ports::Failure> {
        self.asked.lock().unwrap().push(request.clone());
        (self.answer)(request)
    }
    // Test double; behaviour not under test: no launcher test asks it.
    #[cfg_attr(test, mutants::skip)]
    fn session_known(&self, _: &str) -> Result<bool, isolation_ports::Failure> {
        Ok(false)
    }
    fn place_files(
        &self,
        checkout: &str,
        files: &[isolation_ports::PlacedFile],
    ) -> Result<(), isolation_ports::Failure> {
        let mut placed = self.files.lock().unwrap();
        placed.extend(files.iter().map(|f| {
            let mark = if f.executable { " (executable)" } else { "" };
            format!("{checkout}/{}{mark}", f.rel)
        }));
        Ok(())
    }
    fn remove_files(&self, checkout: &str, rels: &[String]) {
        let mut placed = self.files.lock().unwrap();
        placed.extend(rels.iter().map(|rel| format!("-{checkout}/{rel}")));
    }
    // Test double; equivalent: its mutant `Ok(vec![])` is this same empty list.
    #[cfg_attr(test, mutants::skip)]
    fn scratch(
        &self,
        _: Option<&str>,
    ) -> Result<Vec<isolation_ports::Scratch>, isolation_ports::Failure> {
        Ok(Vec::new())
    }
    fn inspect(&self, _: &str) -> isolation_ports::Standing {
        isolation_ports::Standing::Unresolved(String::new())
    }
    fn remove(&self, repo_dir: &str, path: &str) -> isolation_ports::Removal {
        self.removed
            .lock()
            .unwrap()
            .push((repo_dir.to_string(), path.to_string()));
        self.files.lock().unwrap().push(format!("remove {path}"));
        if let Some(witness) = &*self.witness.lock().unwrap() {
            self.witnessed.lock().unwrap().push(witness());
        }
        self.removal.clone()
    }
}

/// A checkout at `<work_dir>/<agent>`, on the session's branch for it.
pub fn worktree_checkout(
    request: &isolation_ports::Request,
) -> Result<isolation_ports::Checkout, isolation_ports::Failure> {
    Ok(isolation_ports::Checkout {
        path: format!("{}/{}", request.work_dir, request.agent),
        branch: format!("ctxloom/{HARP}/{}", request.agent),
        repo_dir: request.project_dir.clone(),
        reused: false,
    })
}

/// No worktree: the project is not a git repository.
pub fn worktree_unavailable(
    request: &isolation_ports::Request,
) -> Result<isolation_ports::Checkout, isolation_ports::Failure> {
    Err(Box::new(isolation_ports::WorktreeUnavailable {
        project: request.project_dir.clone(),
        why: "it is not a git repository".to_string(),
    }))
}

/// A worktree refused: something at its path it will not adopt.
pub fn worktree_refused(
    _: &isolation_ports::Request,
) -> Result<isolation_ports::Checkout, isolation_ports::Failure> {
    Err(Box::new(RecordsError::BadPath {
        rel: "reviewer".to_string(),
    }))
}

/// The session's checkouts directory the fakes' orders name.
pub const WORK_DIR: &str = "/h/.ctxloom/worktrees/calm-otter/amber-swift-owl";

/// The order a one-shot places asking for a worktree for `agent`.
pub fn worktree_order(engine: &str, agent: &str) -> Order {
    Order {
        workspace: crate::Workspace {
            axis: crate::Axis::Worktree,
            work_dir: WORK_DIR.to_string(),
            agent: agent.to_string(),
        },
        ..order(engine)
    }
}
