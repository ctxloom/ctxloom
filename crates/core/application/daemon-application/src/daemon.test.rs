//! The daemon's one launcher over the real aggregates (run-launcher's
//! `TestEdge`, an in-memory store) and fakes of its ports (T18).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::{event_page, CommandBook, Cover};
use angzarr_embedded::{CommandBookExt, Payload};
use library_application::Previewed;
use run_launcher::fakes::{session_cover, uuid, TestEdge};
use run_ports::{
    ChildEngine, ChildError, ChildObservation, ChildSpec, Edge, Engine, EngineError,
    PrepareRequest, Prepared, StartedChild, TurnCommand, TurnOutcome, TurnOutput, TurnRequest,
};
use runs::RunEvent;
use sessions::{SessionEvent, SessionRef};

use crate::{ChildHomes, ChildPlans, Daemon, Ears, Folds, HostedEngine, Place, Ports, Recording};

const OWNER: &str = "5f0c7a52-1111-5111-8111-000000000001";
const CHILD: &str = "5f0c7a52-2222-5222-8222-000000000002";
const LATER_CHILD: &str = "5f0c7a52-3333-5333-8333-000000000003";
/// This daemon as a lease holder, its start, and how long its leases last.
pub(crate) const HOLDER: &str = "daemon:1";
pub(crate) const LEASE_SECONDS: u32 = 30;
/// A daemon that was killed, and a frontend of another process.
const KILLED: &str = "daemon:9";
const FRONTEND: &str = "frontend:42";

/// An engine of `name` that is never driven here.
struct Named(&'static str);

impl Engine for Named {
    fn name(&self) -> &str {
        self.0
    }

    fn prepare(&self, _: &PrepareRequest) -> Result<Prepared, EngineError> {
        unreachable!("no child is started in these tests")
    }

    fn drive_turn(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a hosted child takes no turn command")
    }

    fn finish_turn(&self, _: &TurnOutput) -> TurnOutcome {
        unreachable!("a hosted child takes no turn command")
    }

    fn drive_interactive(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a hosted child is no terminal")
    }
}

impl ChildEngine for Named {
    fn deliveries(&self) -> &'static [agent_feed_port::MessageDelivery] {
        &[
            agent_feed_port::MessageDelivery::Wake,
            agent_feed_port::MessageDelivery::Steer,
            agent_feed_port::MessageDelivery::Urgent,
            agent_feed_port::MessageDelivery::Interrupt,
        ]
    }
    fn command(&self, _: &ChildSpec) -> Result<TurnCommand, ChildError> {
        unreachable!("no child is started in these tests")
    }

    fn stdio(&self) -> run_ports::Stdio {
        run_ports::Stdio::StreamJson
    }

    fn start(
        &self,
        _: &ChildSpec,
        _: &run_ports::Launch,
        _: &dyn run_ports::RunnerLauncher,
    ) -> Result<StartedChild, ChildError> {
        unreachable!("no child is started in these tests")
    }
}

fn hosted(name: &'static str) -> HostedEngine {
    let named = Arc::new(Named(name));
    HostedEngine {
        engine: named.clone(),
        child: named,
        transcripts: Arc::new(|_| None),
        holds: Arc::new(|_, _| false),
        for_launch: None,
    }
}

/// A plan that fails, recording which engine it was asked for.
#[derive(Clone, Default)]
pub(crate) struct Plans(Arc<Mutex<Vec<String>>>);

impl ChildPlans for Plans {
    fn preview(
        &self,
        engine: &str,
        _agent: &str,
        _: &str,
        _: &BTreeMap<String, String>,
        _trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
        self.0.lock().unwrap().push(engine.to_string());
        Err(coded_diagnostic::Report::new(
            "library-application-no-agent".to_string(),
        ))
    }

    fn git_user(&self, _: &str, _: &BTreeMap<String, String>) -> Option<run_ports::GitUser> {
        None
    }
}

pub(crate) struct NoHomes;

impl ChildHomes for NoHomes {
    fn records(&self, _: &str) -> Box<dyn run_ports::SessionRecords> {
        Box::new(run_launcher::fakes::MemoryRecords::default())
    }
}

pub(crate) struct Deaf;

impl Ears for Deaf {
    fn listen(
        &self,
        _: String,
        _: Box<dyn Iterator<Item = ChildObservation> + Send>,
        _: Box<dyn Recording>,
    ) {
    }
}

/// The ports of a daemon over `edge`, its log `say`.
pub(crate) fn ports(
    edge: &Arc<TestEdge>,
    engines: Vec<HostedEngine>,
    plans: Plans,
    say: Box<dyn FnMut(&str) + Send>,
) -> Ports<TestEdge> {
    Ports {
        edge: Arc::clone(edge),
        engines,
        plans: Box::new(plans),
        sealing: std::sync::Arc::new(run_ports::TestSealing),
        homes: Box::new(NoHomes),
        ears: Box::new(Deaf),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u".to_string(),
            program_dir: None,
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            board: edge.board(),
            ..Folds::default()
        },
        say,
    }
}

fn daemon(edge: &Arc<TestEdge>, engines: Vec<HostedEngine>, plans: Plans) -> Daemon<TestEdge> {
    daemon_saying(edge, engines, plans, Box::new(|_| {}))
}

/// A daemon whose log is `say`.
fn daemon_saying(
    edge: &Arc<TestEdge>,
    engines: Vec<HostedEngine>,
    plans: Plans,
    say: Box<dyn FnMut(&str) + Send>,
) -> Daemon<TestEdge> {
    Daemon::new(ports(edge, engines, plans, say))
}

/// `holder` takes the lease of `session`'s first run, as its enqueue's
/// owner does.
pub(crate) async fn take_lease(edge: &TestEdge, session: &str, holder: &str) {
    edge.record(runs_application::lease_taken_book(
        &runs::run_root(session, 1),
        holder,
        LEASE_SECONDS,
    ))
    .await
    .unwrap();
}

/// The lease of `session`'s first run runs out: the daemon's liveness watch
/// records its holder's lapse, as it does for a holder silent past its time.
pub(crate) async fn lapse(edge: &TestEdge, session: &str) {
    let root = runs::run_root(session, 1);
    let cover = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(root.clone()),
        edition: None,
    };
    let mut holder = None;
    for page in edge.events(&cover, 0).await.unwrap() {
        let Some(event_page::Body::Event(any)) = &page.body else {
            continue;
        };
        if let Ok(RunEvent::LeaseTaken(taken)) = RunEvent::from_any(any) {
            holder = Some(taken.holder);
        }
    }
    // The lease's time passes on the store's clock too: a lapse is only
    // recorded once the record's clock says the holder is overdue.
    edge.advance(LEASE_SECONDS);
    edge.record(runs_application::lease_lapsed_book(
        &root,
        &holder.expect("the run holds a lease"),
        None,
    ))
    .await
    .unwrap();
}

/// Mint `session` in project calm-otter, owned by `owner` when given.
pub(crate) async fn mint(
    edge: &TestEdge,
    session: &str,
    harp: &str,
    engine: &str,
    owner: Option<&str>,
) {
    mint_on(edge, session, harp, engine, owner, "").await;
}

/// The same, on the runtime `runtime` (empty: the host).
pub(crate) async fn mint_on(
    edge: &TestEdge,
    session: &str,
    harp: &str,
    engine: &str,
    owner: Option<&str>,
    runtime: &str,
) {
    let book = CommandBook::command_of(
        session_cover(session),
        &sessions::SessionCommand::from(sessions::MintSession {
            harp: harp.to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work".to_string(),
            output_dir: "/work/out".to_string(),
            engine: engine.to_string(),
            origin: sessions::Origin::Agent,
            started_at: None,
            depth: u32::from(owner.is_some()),
            owner: owner.map(|owner| SessionRef {
                project_id: "calm-otter".to_string(),
                session: owner.to_string(),
            }),
            workspace: String::new(),
            title: None,
            runtime: runtime.to_string(),
        }),
    );
    edge.handle(book).await.unwrap();
}

pub(crate) async fn session_events(edge: &TestEdge, session: &str) -> Vec<SessionEvent> {
    events(edge, &session_cover(session))
        .await
        .into_iter()
        .map(|any| SessionEvent::from_any(&any).unwrap())
        .collect()
}

pub(crate) async fn events(edge: &TestEdge, cover: &Cover) -> Vec<angzarr_embedded::Any> {
    edge.events(cover, 0)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|page| match page.body {
            Some(event_page::Body::Event(any)) => Some(any),
            _ => None,
        })
        .collect()
}

pub(crate) fn ended(events: &[SessionEvent]) -> Vec<(u32, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some((ended.incarnation, ended.cause.clone())),
            _ => None,
        })
        .collect()
}

/// A container leg that records each run it is asked of and says it removed
/// what it found.
#[derive(Default)]
struct AskedOf(std::sync::Mutex<Vec<String>>);

impl isolation_ports::ContainerReleases for AskedOf {
    fn release(&self, run: &str) -> isolation_ports::ContainerReleased {
        self.0.lock().unwrap().push(run.to_string());
        isolation_ports::ContainerReleased::Removed
    }
}

/// A child of session CHILD, minted on `runtime`, started by a killed daemon:
/// the daemon that starts over it ends nothing (a restart ends no run); the
/// child's holder is silent past its lease's time, and the daemon `leg`
/// removes containers for what the lapse's follow-up ends.
async fn lapse_of_a_lost_child_on(runtime: &str, leg: Arc<AskedOf>) {
    let edge = Arc::new(TestEdge::new());
    mint_on(&edge, CHILD, "kid", "opencode", None, runtime).await;
    runs_application::Enqueuer::new(Arc::clone(&edge))
        .enqueue(runs_application::EnqueueRequest {
            session: CHILD.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Structured,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    take_lease(&edge, CHILD, KILLED).await;
    let who = runs_application::Identity {
        run: runs::run_root(CHILD, 1),
        session: uuid(CHILD),
        incarnation: 1,
        harp: "kid".to_string(),
        depth: 0,
    };
    runs_application::Facts::new(Arc::clone(&edge))
        .record(
            &who,
            runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "host".to_string(),
                workspace: "/work".to_string(),
                pid: 7,
            }),
        )
        .await
        .unwrap();
    let mut daemon = daemon(&edge, vec![hosted("opencode")], Plans::default()).removing(leg);
    assert!(daemon.start_up().await.unwrap().is_empty());
    lapse(&edge, CHILD).await;
    daemon.tick(&edge.store, edge.catalog(), false).await;
}

/// A lost run whose session id is no UUID is ended by the sweep but cannot be
/// followed up on a session stream: the daemon SAYS it was skipped, naming its
/// session, rather than dropping it silently.
#[tokio::test]
async fn a_swept_run_with_a_bad_session_id_is_said_skipped() {
    let edge = Arc::new(TestEdge::new());
    mint_on(&edge, CHILD, "kid", "opencode", None, "").await;
    runs_application::Enqueuer::new(Arc::clone(&edge))
        .enqueue(runs_application::EnqueueRequest {
            session: CHILD.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Structured,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&said);
    let mut daemon = daemon_saying(
        &edge,
        vec![hosted("opencode")],
        Plans::default(),
        Box::new(move |line| log.lock().unwrap().push(line.to_string())),
    );
    let lost = run_launcher::LostRun {
        run: runs::run_root(CHILD, 1),
        session: "not a uuid".to_string(),
        incarnation: 1,
        harp: "kid".to_string(),
        project_dir: String::new(),
        started: false,
        ended: false,
    };
    let reaped = daemon.reaped(&[lost]).await;
    assert!(reaped.is_ok(), "the sweep of a bad id answers: {reaped:?}");
    let said = said.lock().unwrap();
    assert!(
        said.iter()
            .any(|line| line.starts_with("not a uuid: ") && line.contains("skipped")),
        "the skip is said: {said:?}"
    );
}

/// The session id of a run no session stream can follow: it is no UUID.
const NO_UUID: &str = "not a uuid";

/// A run of `NO_UUID` whose lease has lapsed and whose lapse the board has
/// folded, so the next lapse follow-up finds exactly that one run.
async fn a_lapsed_run_of_no_session(edge: &Arc<TestEdge>, daemon: &mut Daemon<TestEdge>) {
    runs_application::Enqueuer::new(Arc::clone(edge))
        .enqueue(runs_application::EnqueueRequest {
            session: NO_UUID.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Interactive,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    take_lease(edge, NO_UUID, FRONTEND).await;
    lapse(edge, NO_UUID).await;
    daemon
        .board
        .step_if_changed(&edge.store, edge.catalog())
        .await
        .unwrap();
}

/// A lapse pass whose only work was a run it could not follow up (its session
/// id is no UUID, so the run is ended and released but skipped) still did work:
/// it reports busy, so the pump comes back for the next pass promptly.
#[tokio::test]
async fn a_lapse_pass_whose_only_run_was_skipped_reports_busy() {
    let edge = Arc::new(TestEdge::new());
    let mut daemon = daemon(&edge, Vec::new(), Plans::default());
    a_lapsed_run_of_no_session(&edge, &mut daemon).await;
    assert!(
        daemon.follow_up_lapsed().await,
        "a skipped run is ended and released: that is work done"
    );
}

/// A lost run whose session id is no UUID is ended and skipped, yet its
/// checkout is let go like a swept run's, and the daemon SAYS it. (Its
/// container is not reachable here: the container leg is asked only of runs
/// whose session the board holds as minted on a container runtime, and no
/// session with a non-UUID id can be minted.)
#[tokio::test]
async fn a_skipped_runs_checkout_release_is_said() {
    let edge = Arc::new(TestEdge::new());
    runs_application::Enqueuer::new(Arc::clone(&edge))
        .enqueue(runs_application::EnqueueRequest {
            session: NO_UUID.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Structured,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    let checkout = "/home/u/worktrees/calm-otter/kid/dev";
    runs_application::Facts::new(Arc::clone(&edge))
        .record(
            &runs_application::Identity {
                run: runs::run_root(NO_UUID, 1),
                session: uuid(CHILD),
                incarnation: 1,
                harp: "kid".to_string(),
                depth: 0,
            },
            runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "opencode".to_string(),
                workspace: checkout.to_string(),
                pid: 7,
            }),
        )
        .await
        .unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&said);
    let mut daemon = daemon_saying(
        &edge,
        Vec::new(),
        Plans::default(),
        Box::new(move |line| log.lock().unwrap().push(line.to_string())),
    )
    .placing(Arc::new(crate::adopt::tests::AllCheckouts(Arc::default())));
    let lost = run_launcher::LostRun {
        run: runs::run_root(NO_UUID, 1),
        session: NO_UUID.to_string(),
        incarnation: 1,
        harp: "kid".to_string(),
        project_dir: "/work".to_string(),
        started: true,
        ended: false,
    };
    daemon.reaped(&[lost]).await.unwrap();
    let said = said.lock().unwrap();
    let expected = format!("{NO_UUID}: its checkout {checkout} removed");
    assert!(said.contains(&expected), "{expected:?} is said: {said:?}");
}

/// The follow-up of a lapsed run that never ran in a container asks no container engine:
/// a host run's end is not delayed by (or made to touch) the machine's engine.
#[tokio::test]
async fn the_lapse_of_a_host_childs_run_never_asks_the_container_leg() {
    let leg = Arc::new(AskedOf::default());
    lapse_of_a_lost_child_on("", Arc::clone(&leg)).await;
    assert!(leg.0.lock().unwrap().is_empty());
}

/// A lapsed child that ran on a container runtime is released through the
/// container leg, asked by its run id, and reported as removed.
#[tokio::test]
async fn the_lapse_of_a_container_childs_run_asks_the_container_leg_by_its_run() {
    let leg = Arc::new(AskedOf::default());
    lapse_of_a_lost_child_on("container-rootless", Arc::clone(&leg)).await;
    let run = uuid::Uuid::from_slice(&runs::run_root(CHILD, 1).value)
        .unwrap()
        .hyphenated()
        .to_string();
    assert_eq!(*leg.0.lock().unwrap(), [run]);
}

/// A child a killed daemon hosted (started, its lease the dead daemon's) is NOT ended by the
/// next daemon's start: a restart ends no run. Its holder, a daemon with no one to renew its
/// lease, lapses when its time runs out (the same lapse as any holder's), and the run is ended
/// `RecordRunnerLost` and its incarnation closed once.
#[tokio::test]
async fn a_killed_daemons_child_is_not_ended_at_the_start_and_lapses_once() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, CHILD, "kid", "opencode", None).await;
    let enqueued = runs_application::Enqueuer::new(Arc::clone(&edge))
        .enqueue(runs_application::EnqueueRequest {
            session: CHILD.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Structured,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    let who = runs_application::Identity {
        run: runs::run_root(CHILD, 1),
        session: uuid(CHILD),
        incarnation: 1,
        harp: "kid".to_string(),
        depth: 0,
    };
    let _ = enqueued;
    take_lease(&edge, CHILD, KILLED).await;
    runs_application::Facts::new(Arc::clone(&edge))
        .record(
            &who,
            runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "host".to_string(),
                workspace: "/work".to_string(),
                pid: 7,
            }),
        )
        .await
        .unwrap();
    let mut daemon = daemon(&edge, vec![hosted("opencode")], Plans::default());
    assert!(daemon.start_up().await.unwrap().is_empty());
    let run = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(CHILD, 1)),
        edition: None,
    };
    assert!(
        events(&edge, &run)
            .await
            .iter()
            .all(|any| !matches!(RunEvent::from_any(any), Ok(RunEvent::RunEnded(_)))),
        "a restart ends no run"
    );
    lapse(&edge, CHILD).await;
    daemon.tick(&edge.store, edge.catalog(), false).await;
    let causes: Vec<runs::EndCause> = events(&edge, &run)
        .await
        .into_iter()
        .filter_map(|any| match RunEvent::from_any(&any).unwrap() {
            RunEvent::RunEnded(ended) => Some(ended.cause),
            _ => None,
        })
        .collect();
    assert_eq!(causes, [runs::EndCause::RunnerLoss]);
    assert_eq!(
        ended(&session_events(&edge, CHILD).await),
        [(1, "orphaned".to_string())]
    );
    assert!(daemon.start_up().await.unwrap().is_empty());
}

/// Enqueue `CHILD`'s first run (its lease a frontend's of another process),
/// and start it when `started`.
async fn a_run(edge: &Arc<TestEdge>, started: bool) {
    a_run_in(edge, started, runs::RunMode::Interactive).await;
}

/// `a_run` of the given mode.
async fn a_run_in(edge: &Arc<TestEdge>, started: bool, mode: runs::RunMode) {
    a_run_of(edge, started, mode, None).await;
}

/// `a_run_in`, of a session `owner` (when given) owns: a child.
async fn a_run_of(edge: &Arc<TestEdge>, started: bool, mode: runs::RunMode, owner: Option<&str>) {
    mint(edge, CHILD, "kid", "opencode", owner).await;
    runs_application::Enqueuer::new(Arc::clone(edge))
        .enqueue(runs_application::EnqueueRequest {
            session: CHILD.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    take_lease(edge, CHILD, FRONTEND).await;
    if !started {
        return;
    }
    let who = runs_application::Identity {
        run: runs::run_root(CHILD, 1),
        session: uuid(CHILD),
        incarnation: 1,
        harp: "kid".to_string(),
        depth: 0,
    };
    runs_application::Facts::new(Arc::clone(edge))
        .record(
            &who,
            runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "host".to_string(),
                workspace: "/work".to_string(),
                pid: 7,
            }),
        )
        .await
        .unwrap();
}

/// `CHILD`'s first run's stream.
fn run_cover() -> Cover {
    Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(CHILD, 1)),
        edition: None,
    }
}

/// How `CHILD`'s first run ended, each time.
async fn run_ends(edge: &TestEdge) -> Vec<runs::EndCause> {
    events(edge, &run_cover())
        .await
        .into_iter()
        .filter_map(|any| match RunEvent::from_any(&any).unwrap() {
            RunEvent::RunEnded(ended) => Some(ended.cause),
            _ => None,
        })
        .collect()
}

/// M9: a run started and not ended whose owner lives (an interactive session
/// the CLI runs, not a child the daemon hosts) keeps the daemon busy.
#[tokio::test]
async fn a_run_another_process_started_and_has_not_ended_is_live() {
    let edge = Arc::new(TestEdge::new());
    a_run(&edge, true).await;
    let daemon = daemon(&edge, Vec::new(), Plans::default());
    assert_eq!(daemon.live_run_count(), 1);
    assert!(run_ends(&edge).await.is_empty(), "nothing is ended");
}

/// Hand `launches` the stream at `cover` as the kernel's inline fold does
/// after a commit: its book as the store now holds it (this test kernel
/// registers no projector, so the test plays the kernel's part).
async fn folded_by_the_kernel(launches: &daemon_board::Boards, edge: &TestEdge, cover: Cover) {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::v1::EventBook;
    use angzarr_embedded::ProjectorHandler as _;
    let pages = edge.events(&cover, 0).await.unwrap();
    let request = ProjectRequest {
        resequenced: false,
        events: Some(EventBook {
            next_sequence: Some(angzarr_embedded::v1::Sequence::at(
                pages.last().map_or(0, |page| {
                    page.sequence.as_ref().map_or(0, |at| at.sequence) + 1
                }),
            )),
            cover: Some(cover),
            pages,
            snapshot: None,
        }),
    };
    launches.dispatch(&request).await.unwrap();
}

/// The runner reads the pending launches through a held projection the
/// kernel folds inline (as it reads the board), and walks no store to do it:
/// `live_run_count` takes no store at all. What the store holds and the kernel has
/// not yet folded is not seen, and a commit is seen once the kernel folds it,
/// with no catch-up between: a run started is live, and ended is not.
#[tokio::test]
async fn the_runner_reads_the_launches_the_kernel_folded_and_walks_no_store() {
    let edge = Arc::new(TestEdge::new());
    a_run(&edge, true).await;
    let folds = Folds::default();
    let daemon = Daemon::new(Ports {
        folds: folds.clone(),
        ..ports(&edge, Vec::new(), Plans::default(), Box::new(|_| {}))
    });
    assert_eq!(
        daemon.live_run_count(),
        0,
        "the store holds a run; the fold has none"
    );
    folded_by_the_kernel(&folds.board, &edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.board, &edge, run_cover()).await;
    assert_eq!(daemon.live_run_count(), 1, "seen once the kernel folded it");
    lapse(&edge, CHILD).await;
    assert_eq!(
        daemon.live_run_count(),
        1,
        "the end is not folded yet: no walk finds it"
    );
    folded_by_the_kernel(&folds.board, &edge, run_cover()).await;
    assert_eq!(daemon.live_run_count(), 0);
}

/// A clock that moves on 5 ms each time it is read, so a step timed by two
/// reads took 5 ms.
#[derive(Default)]
struct Ticking(Mutex<std::time::Duration>);

impl crate::Monotonic for Ticking {
    fn now(&self) -> std::time::Duration {
        let mut now = self.0.lock().unwrap();
        *now += std::time::Duration::from_millis(5);
        *now
    }
}

/// The start's one step, the judgement of the runs on their leases (it catches no read model
/// up), is said with how long it took on the daemon's clock: what a slow start is read from (the
/// log is the only place a daemon's phases show).
#[tokio::test]
async fn test_start_up_says_how_long_each_step_took() {
    let edge = Arc::new(TestEdge::new());
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&said);
    let mut daemon = daemon_saying(
        &edge,
        vec![hosted("opencode")],
        Plans::default(),
        Box::new(move |line| log.lock().unwrap().push(line.to_string())),
    )
    .clocked(Arc::new(Ticking::default()));
    daemon.start_up().await.unwrap();
    let timed: Vec<String> = said
        .lock()
        .unwrap()
        .iter()
        .filter(|line| line.starts_with("start-up: "))
        .cloned()
        .collect();
    assert_eq!(timed, ["start-up: the judgement of the runs took 5 ms"]);
}

/// The first round after the start-up is the one that finds what the start left
/// owed (the plan's re-hosts, the owed contexts), so how long it took is said;
/// the rounds after it, every half second, are not.
#[tokio::test]
async fn test_the_first_round_says_how_long_it_took_and_no_other_does() {
    let edge = Arc::new(TestEdge::new());
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&said);
    let mut daemon = daemon_saying(
        &edge,
        vec![hosted("opencode")],
        Plans::default(),
        Box::new(move |line| log.lock().unwrap().push(line.to_string())),
    )
    .clocked(Arc::new(Ticking::default()));
    daemon.start_up().await.unwrap();
    for _ in 0..3 {
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    let rounds: Vec<String> = said
        .lock()
        .unwrap()
        .iter()
        .filter(|line| line.contains("round"))
        .cloned()
        .collect();
    assert_eq!(rounds.len(), 1, "{rounds:?}");
    assert!(
        rounds[0].starts_with("start-up: the launcher's first round took ")
            && rounds[0].ends_with(" ms"),
        "{rounds:?}"
    );
}

/// A daemon with no clock says nothing of how long a step took.
#[tokio::test]
async fn test_start_up_without_a_clock_says_no_timing() {
    let edge = Arc::new(TestEdge::new());
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&said);
    let mut daemon = daemon_saying(
        &edge,
        vec![hosted("opencode")],
        Plans::default(),
        Box::new(move |line| log.lock().unwrap().push(line.to_string())),
    );
    daemon.start_up().await.unwrap();
    assert!(said
        .lock()
        .unwrap()
        .iter()
        .all(|line| !line.starts_with("start-up: ")));
}

/// A clock a test moves by hand.
#[derive(Clone, Default)]
pub(crate) struct Passing(pub(crate) Arc<Mutex<std::time::Duration>>);

impl crate::Monotonic for Passing {
    fn now(&self) -> std::time::Duration {
        *self.0.lock().unwrap()
    }
}

/// How many events `CHILD`'s first run holds.
async fn run_event_count(edge: &TestEdge) -> usize {
    events(edge, &run_cover()).await.len()
}

/// The root of `CHILD`'s first run, as text: what liveness names it by.
fn run_text() -> String {
    uuid::Uuid::from_slice(&runs::run_root(CHILD, 1).value)
        .unwrap()
        .hyphenated()
        .to_string()
}

/// A daemon over a frontend-held `CHILD` run (started when `started`), its
/// fold handed what the kernel folded, its liveness on a clock the test
/// moves.
async fn watching_a_frontend(
    edge: &Arc<TestEdge>,
    started: bool,
) -> (Daemon<TestEdge>, Passing, Arc<crate::Liveness>) {
    watching_a_frontend_started_after(edge, started, 0).await
}

/// The store's clock, as the daemon's wall clock: a test moves it with
/// [`TestEdge::advance`].
pub(crate) struct StoreClock(pub(crate) Arc<TestEdge>);

impl crate::WallClock for StoreClock {
    fn now(&self) -> angzarr_embedded::Timestamp {
        self.0.now()
    }
}

/// As [`watching_a_frontend`], its daemon started `idle` seconds (on the
/// store's clock) after the frontend took its lease.
async fn watching_a_frontend_started_after(
    edge: &Arc<TestEdge>,
    started: bool,
    idle: u32,
) -> (Daemon<TestEdge>, Passing, Arc<crate::Liveness>) {
    a_run(edge, started).await;
    edge.advance(idle);
    let folds = Folds::default();
    let clock = Passing::default();
    let liveness = Arc::new(crate::Liveness::new(Arc::new(clock.clone())));
    let mut daemon = Daemon::new(Ports {
        folds: folds.clone(),
        ..ports(edge, Vec::new(), Plans::default(), Box::new(|_| {}))
    })
    .clocked(Arc::new(clock.clone()))
    .dated(Arc::new(StoreClock(Arc::clone(edge))))
    .keeping_liveness(Arc::clone(&liveness));
    folded_by_the_kernel(&folds.board, edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.board, edge, run_cover()).await;
    daemon.tick(&edge.store, edge.catalog(), false).await;
    (daemon, clock, liveness)
}

/// An idle session adds no events: rounds across many lease times, a frontend
/// that renews to the daemon each third of its time, record nothing.
#[tokio::test]
async fn a_live_frontends_renewals_add_no_events() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, liveness) = watching_a_frontend(&edge, true).await;
    let before = run_event_count(&edge).await;
    for _ in 0..20 {
        *clock.0.lock().unwrap() += run_ports::renew_every(LEASE_SECONDS);
        liveness.renewed(&run_text(), FRONTEND);
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert_eq!(run_event_count(&edge).await, before);
    assert!(run_ends(&edge).await.is_empty());
}

/// A wall clock held at one instant (seconds).
struct HeldWall(i64);

impl crate::WallClock for HeldWall {
    fn now(&self) -> angzarr_embedded::Timestamp {
        angzarr_embedded::Timestamp {
            seconds: self.0,
            nanos: 0,
        }
    }
}

/// Every `DrainRequested` the run `CHILD` holds, as (deadline seconds, text).
async fn drains_requested(edge: &TestEdge) -> Vec<(i64, String)> {
    events(edge, &run_cover())
        .await
        .into_iter()
        .filter_map(|any| match RunEvent::from_any(&any).unwrap() {
            RunEvent::DrainRequested(drain) => Some((drain.deadline.seconds, drain.text)),
            _ => None,
        })
        .collect()
}

/// A drain tells each live frontend when its run will be stopped: one `DrainRequested` at the
/// deadline (the daemon's wall clock plus what is left), once per deadline (a resend is a
/// duplicate), another for a moved deadline, and none for a run that has ended.
#[tokio::test]
async fn a_drain_is_requested_of_a_live_frontend_once_per_deadline() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, _) = watching_a_frontend(&edge, true).await;
    // The store's clock moves with every command it stamps; a request's deadline is the
    // daemon's wall clock's, held still here.
    let now = 5_000;
    daemon.dated = Some(Arc::new(HeldWall(now)));
    let left = std::time::Duration::from_secs(30);

    assert_eq!(daemon.notify_frontends("stops in 30 s", left).await, [42]);
    assert_eq!(
        drains_requested(&edge).await,
        [(now + 30, "stops in 30 s".to_string())]
    );

    daemon.notify_frontends("stops in 30 s", left).await;
    assert_eq!(
        drains_requested(&edge).await.len(),
        1,
        "the same deadline is the same request"
    );

    daemon
        .notify_frontends("stops in 60 s", std::time::Duration::from_secs(60))
        .await;
    assert_eq!(
        drains_requested(&edge).await,
        [
            (now + 30, "stops in 30 s".to_string()),
            (now + 60, "stops in 60 s".to_string())
        ]
    );

    *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS) + 1);
    edge.advance(LEASE_SECONDS + 1);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(run_ends(&edge).await, [runs::EndCause::RunnerLoss]);
    let before = run_event_count(&edge).await;
    daemon
        .notify_frontends("too late", std::time::Duration::from_secs(5))
        .await;
    assert_eq!(
        run_event_count(&edge).await,
        before,
        "refused after the end"
    );
}

/// The daemon renews no lease of its own: it needs no proof of itself, and a
/// lease it holds is never ended by a lapse.
#[tokio::test]
async fn the_daemon_renews_no_lease_it_holds() {
    let edge = Arc::new(TestEdge::new());
    a_run(&edge, false).await;
    take_lease(&edge, CHILD, HOLDER).await;
    let folds = Folds::default();
    let clock = Passing::default();
    let mut daemon = Daemon::new(Ports {
        folds: folds.clone(),
        ..ports(&edge, Vec::new(), Plans::default(), Box::new(|_| {}))
    })
    .clocked(Arc::new(clock.clone()))
    .keeping_liveness(Arc::new(crate::Liveness::new(Arc::new(clock.clone()))));
    folded_by_the_kernel(&folds.board, &edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.board, &edge, run_cover()).await;
    let before = run_event_count(&edge).await;
    for _ in 0..4 {
        *clock.0.lock().unwrap() += run_ports::renew_every(LEASE_SECONDS) * 3;
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert_eq!(run_event_count(&edge).await, before);
}

/// A dead holder is still declared dead on time: a frontend that stops
/// renewing has its run ended once its lease's time has passed, not before.
#[tokio::test]
async fn a_silent_frontends_run_is_ended_once_its_time_has_passed() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, _) = watching_a_frontend(&edge, true).await;
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS));
    edge.advance(LEASE_SECONDS);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert!(run_ends(&edge).await.is_empty(), "not before its time");
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(1);
    edge.advance(1);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(run_ends(&edge).await, [runs::EndCause::RunnerLoss]);
}

/// A restarted daemon gives a holder it has not heard from a full lease time
/// from its own start: a lapse its liveness finds, stamped on the store's clock
/// before the daemon's start plus the lease's time, records nothing, though the
/// lease itself expired long before.
#[tokio::test]
async fn a_lapse_before_the_daemons_start_plus_the_lease_time_records_nothing() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, _) = watching_a_frontend_started_after(&edge, true, 100).await;
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS) + 1);
    edge.advance(10);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert!(
        run_ends(&edge).await.is_empty(),
        "before the daemon's start plus the lease's time"
    );
    edge.advance(LEASE_SECONDS);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(run_ends(&edge).await, [runs::EndCause::RunnerLoss]);
}

/// A daemon started `idle` seconds (on the store's clock) after its runner took the lease of
/// `CHILD`'s started run as `runner:<run>`: the daemon that restarted over a live runner's run.
async fn watching_a_runner_after_a_restart(
    edge: &Arc<TestEdge>,
    idle: u32,
) -> (Daemon<TestEdge>, Passing, Arc<crate::Liveness>, String) {
    watching_a_runner_told_by(edge, idle, None).await
}

/// What the runners attached to a daemon were told, in order, by run; and whether they have
/// redialled yet (a runner that outlived the daemon before has not, until it attaches).
#[derive(Default)]
struct Told(
    Mutex<Vec<(String, crate::Down)>>,
    std::sync::atomic::AtomicBool,
);

impl Told {
    /// The runners as they are before they redial: a tell is refused, `runner-detached`.
    fn detached() -> Arc<Told> {
        let told = Told::default();
        told.1.store(true, std::sync::atomic::Ordering::SeqCst);
        Arc::new(told)
    }

    /// The runner redials: what is told it from now on is taken.
    fn attach(&self) {
        self.1.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

impl crate::RunnerStreams for Told {
    fn tell(&self, run: &str, down: crate::Down) -> Result<(), agent_feed_port::FeedError> {
        if self.1.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(agent_feed_port::FeedError::RunnerDetached {
                run: run.to_string(),
            });
        }
        self.0.lock().unwrap().push((run.to_string(), down));
        Ok(())
    }
}

/// The runners of a restarted daemon: they spawn none (every runner it has is one that outlived
/// the daemon before it), and their streams are `Told`.
struct Outlived(Arc<Told>);

impl crate::RunnerHosts for Outlived {
    fn spawn(&self, _: crate::RunnerLaunch<'_>) -> Result<u32, ChildError> {
        unreachable!("a restarted daemon spawns no runner for a run that outlived it")
    }

    fn streams(&self) -> Arc<dyn crate::RunnerStreams> {
        Arc::clone(&self.0) as Arc<dyn crate::RunnerStreams>
    }
}

struct NoTokens;

impl run_ports::TokenSource for NoTokens {
    fn mint(&self) -> run_ports::Token {
        unreachable!("a restarted daemon mints no bootstrap token")
    }
}

/// [`watching_a_runner_after_a_restart`], its daemon hosting under runners whose streams are
/// `told` when given.
async fn watching_a_runner_told_by(
    edge: &Arc<TestEdge>,
    idle: u32,
    told: Option<Arc<Told>>,
) -> (Daemon<TestEdge>, Passing, Arc<crate::Liveness>, String) {
    let owner = told.as_ref().map(|_| OWNER);
    a_run_of(edge, true, runs::RunMode::Interactive, owner).await;
    let holder = crate::runner_holder(&run_text());
    take_lease(edge, CHILD, &holder).await;
    edge.advance(idle);
    let folds = Folds::default();
    let clock = Passing::default();
    let liveness = Arc::new(crate::Liveness::new(Arc::new(clock.clone())));
    let mut daemon = Daemon::new(Ports {
        folds: folds.clone(),
        ..ports(edge, Vec::new(), Plans::default(), Box::new(|_| {}))
    })
    .clocked(Arc::new(clock.clone()))
    .dated(Arc::new(StoreClock(Arc::clone(edge))))
    .keeping_liveness(Arc::clone(&liveness));
    if let Some(told) = told {
        daemon = daemon.hosting_runners(Arc::new(Outlived(told)), Arc::new(NoTokens));
        // The board a daemon restarts over is persistent: it holds the session the run belongs
        // to, as the store's log gave it before the restart. A board that knew nothing of it
        // would say the run's session was destroyed, and a hosted run of a destroyed session is
        // ended.
        daemon
            .board
            .step(&edge.store, edge.catalog())
            .await
            .unwrap();
    }
    folded_by_the_kernel(&folds.board, edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.board, edge, run_cover()).await;
    daemon.start_up().await.unwrap();
    daemon.tick(&edge.store, edge.catalog(), false).await;
    (daemon, clock, liveness, holder)
}

/// A restart ends no run: the runner of a run that outlived its daemon redials the next, attaches
/// under the same holder (`runner:<run>`, derived from the run) and holds its stream open. The
/// next daemon judges that lease from its first sight, and the stream is what keeps it: across
/// many lease times the run is not ended and nothing is recorded.
#[tokio::test]
async fn a_runner_that_redials_the_next_daemon_keeps_its_run_across_many_lease_times() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, liveness, holder) = watching_a_runner_after_a_restart(&edge, 100).await;
    let _attached = liveness.holding(&run_text(), &holder);
    let before = run_event_count(&edge).await;
    for _ in 0..6 {
        *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS) * 2);
        edge.advance(LEASE_SECONDS * 2);
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert!(run_ends(&edge).await.is_empty(), "the run never ends");
    assert_eq!(
        run_event_count(&edge).await,
        before,
        "and nothing is recorded"
    );
}

/// A run adopted over a runner that outlived its daemon is HOSTED by the new daemon: it counts in
/// `hosting()` and is named by `hosted_runs()`, so a stop, a close and a drain act on it.
#[tokio::test]
async fn a_run_adopted_over_a_surviving_runner_is_hosted() {
    let edge = Arc::new(TestEdge::new());
    let told = Arc::new(Told::default());
    let (daemon, _, _, _) = watching_a_runner_told_by(&edge, 100, Some(told)).await;
    assert_eq!(daemon.hosting(), 1);
    assert_eq!(daemon.hosted_runs(), [(CHILD.to_string(), run_text())]);
}

/// A run asked to stop, adopted after a restart, has its runner told to close: the stop reaches
/// the runner that outlived the daemon that was asked.
#[tokio::test]
async fn a_run_adopted_after_a_restart_is_stopped_through_its_runner() {
    let edge = Arc::new(TestEdge::new());
    let told = Arc::new(Told::default());
    let (mut daemon, _, _, _) =
        watching_a_runner_told_by(&edge, 100, Some(Arc::clone(&told))).await;
    edge.handle(CommandBook::command_of(
        run_cover(),
        &runs::RunCommand::from(runs::RequestStop {
            reason: "stop".to_string(),
            requester: None,
            cause: String::new(),
        }),
    ))
    .await
    .unwrap();
    daemon.tick(&edge.store, edge.catalog(), false).await;
    daemon.tick(&edge.store, edge.catalog(), false).await;
    let told = told.0.lock().unwrap();
    assert!(
        matches!(told.as_slice(), [(run, crate::Down::Close { .. })] if *run == run_text()),
        "its runner was told to close, once: {:?}",
        told.iter().map(|(run, _)| run).collect::<Vec<_>>()
    );
}

/// A stop asked of a run adopted over a runner that has not yet redialled is not lost: the tell
/// is refused (`runner-detached`), the step stays owed, and the runner told to close the round
/// after it attaches, once.
#[tokio::test]
async fn a_stop_sent_before_the_runner_redials_is_applied_when_it_attaches() {
    let edge = Arc::new(TestEdge::new());
    let told = Told::detached();
    let (mut daemon, _, _, _) =
        watching_a_runner_told_by(&edge, 100, Some(Arc::clone(&told))).await;
    edge.handle(CommandBook::command_of(
        run_cover(),
        &runs::RunCommand::from(runs::RequestStop {
            reason: "stop".to_string(),
            requester: None,
            cause: String::new(),
        }),
    ))
    .await
    .unwrap();
    for _ in 0..3 {
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert!(told.0.lock().unwrap().is_empty(), "no runner to tell yet");
    told.attach();
    for _ in 0..3 {
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    let told = told.0.lock().unwrap();
    assert!(
        matches!(told.as_slice(), [(run, crate::Down::Close { .. })] if *run == run_text()),
        "its runner was told to close, once: {:?}",
        told.iter().map(|(run, _)| run).collect::<Vec<_>>()
    );
}

/// A close of a run adopted over a runner that has not yet redialled is not lost either.
#[tokio::test]
async fn a_close_sent_before_the_runner_redials_is_applied_when_it_attaches() {
    let edge = Arc::new(TestEdge::new());
    let told = Told::detached();
    let (mut daemon, _, _, _) =
        watching_a_runner_told_by(&edge, 100, Some(Arc::clone(&told))).await;
    edge.handle(CommandBook::command_of(
        session_cover(CHILD),
        &sessions::SessionCommand::from(sessions::CloseSession {
            cause: "done".to_string(),
            requester: None,
            idle: None,
        }),
    ))
    .await
    .unwrap();
    for _ in 0..3 {
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert!(told.0.lock().unwrap().is_empty(), "no runner to tell yet");
    told.attach();
    for _ in 0..3 {
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    let told = told.0.lock().unwrap();
    assert!(
        matches!(told.as_slice(), [(run, crate::Down::Close { .. })] if *run == run_text()),
        "its runner was told to close, once: {:?}",
        told.iter().map(|(run, _)| run).collect::<Vec<_>>()
    );
}

/// A runner that never calls back lapses after the grace: the next daemon gives it a full lease
/// time from ITS first sight (the lease itself expired long before), and the run ends runner
/// loss once that time has passed, not before.
#[tokio::test]
async fn a_runner_that_never_calls_back_lapses_after_the_next_daemons_grace() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, _, _) = watching_a_runner_after_a_restart(&edge, 100).await;
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS));
    edge.advance(LEASE_SECONDS);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert!(run_ends(&edge).await.is_empty(), "not before its grace");
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(1);
    edge.advance(1);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(run_ends(&edge).await, [runs::EndCause::RunnerLoss]);
}

/// A renewal reaches the daemon only: it holds the run alive past its time.
#[tokio::test]
async fn a_renewed_frontends_run_outlives_its_first_lease_time() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, liveness) = watching_a_frontend(&edge, true).await;
    for _ in 0..3 {
        *clock.0.lock().unwrap() += std::time::Duration::from_secs(20);
        liveness.renewed(&run_text(), FRONTEND);
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert!(run_ends(&edge).await.is_empty());
}

/// M9: one whose lease lapsed is ended by its recorded lapse, its incarnation
/// ended once the daemon follows it up, and keeps nobody busy.
#[tokio::test]
async fn test_a_run_whose_lease_lapsed_is_ended_and_is_not_live() {
    let edge = Arc::new(TestEdge::new());
    a_run(&edge, true).await;
    let mut daemon = daemon(&edge, Vec::new(), Plans::default());
    assert_eq!(daemon.live_run_count(), 1);
    lapse(&edge, CHILD).await;
    assert_eq!(run_ends(&edge).await, [runs::EndCause::RunnerLoss]);
    assert_eq!(daemon.live_run_count(), 0);
    assert!(daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(
        ended(&session_events(&edge, CHILD).await),
        [(1, "orphaned".to_string())],
        "what follows the lapse"
    );
    assert!(!daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(ended(&session_events(&edge, CHILD).await).len(), 1, "once");
}

/// M9: a run still owed a runner has not started: it is not live yet.
#[tokio::test]
async fn a_run_not_started_is_not_live() {
    let edge = Arc::new(TestEdge::new());
    a_run(&edge, false).await;
    let daemon = daemon(&edge, Vec::new(), Plans::default());
    assert_eq!(daemon.live_run_count(), 0);
}

/// A run a live frontend holds the lease of is not lost at the start: it is
/// adopted, and records nothing (its time starts at the daemon's first sight,
/// and its next renewal keeps it).
#[tokio::test]
async fn test_the_start_adopts_a_frontends_run_and_records_nothing() {
    let edge = Arc::new(TestEdge::new());
    a_run(&edge, false).await;
    let before = run_event_count(&edge).await;
    let mut daemon = daemon(&edge, Vec::new(), Plans::default());
    assert!(daemon.start_up().await.unwrap().is_empty());
    assert!(run_ends(&edge).await.is_empty());
    assert_eq!(run_event_count(&edge).await, before);
}

/// The daemon swap: a new daemon adopts a started frontend run at its start,
/// and the frontend's renewals (every third of the lease's time, to the new
/// daemon's own liveness) keep the run alive across many lease times, still
/// counted live so the daemon does not idle out under it.
#[tokio::test]
async fn test_a_renewing_frontend_stays_live_across_a_daemon_swap() {
    let edge = Arc::new(TestEdge::new());
    a_run(&edge, true).await;
    let clock = Passing::default();
    let liveness = Arc::new(crate::Liveness::new(Arc::new(clock.clone())));
    let mut daemon = Daemon::new(ports(&edge, Vec::new(), Plans::default(), Box::new(|_| {})))
        .clocked(Arc::new(clock.clone()))
        .keeping_liveness(Arc::clone(&liveness));
    daemon.start_up().await.unwrap();
    for _ in 0..30 {
        *clock.0.lock().unwrap() += run_ports::renew_every(LEASE_SECONDS);
        liveness.renewed(&run_text(), FRONTEND);
        daemon.tick(&edge.store, edge.catalog(), false).await;
        assert_eq!(
            daemon.live_run_count(),
            1,
            "it keeps the daemon from idling"
        );
    }
    assert!(run_ends(&edge).await.is_empty());
}

/// A run that holds no lease has no holder to say it is looked after: the
/// start ends it (the daemon's lock proves any earlier daemon dead).
#[tokio::test]
async fn test_the_start_ends_a_run_that_holds_no_lease() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, CHILD, "kid", "opencode", None).await;
    runs_application::Enqueuer::new(Arc::clone(&edge))
        .enqueue(runs_application::EnqueueRequest {
            session: CHILD.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Structured,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    let mut daemon = daemon(&edge, Vec::new(), Plans::default());
    let swept = daemon.start_up().await.unwrap();
    assert_eq!(swept.len(), 1);
    assert_eq!(run_ends(&edge).await, [runs::EndCause::LaunchOrphaned]);
}

/// T18: a child's engine is resolved by NAME through the registry the root
/// composes, never one adapter named in code: an opencode child is planned
/// on opencode, and, its plan failing, its incarnation ends `launch-failed`
/// so nothing is left owed.
#[tokio::test]
async fn a_child_is_planned_on_its_own_engine_by_name() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    mint(&edge, CHILD, "kid", "opencode", Some(OWNER)).await;
    let plans = Plans::default();
    let mut daemon = daemon(
        &edge,
        vec![hosted("opencode"), hosted("opencode")],
        plans.clone(),
    );
    assert_eq!(daemon.engines(), ["opencode", "opencode"]);
    assert!(daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(*plans.0.lock().unwrap(), ["opencode"]);
    assert_eq!(
        ended(&session_events(&edge, CHILD).await),
        [(1, "launch-failed".to_string())]
    );
    assert_eq!(daemon.hosting(), 0);
}

/// A child on an engine the registry hosts none of is not planned: its
/// incarnation ends `launch-failed`.
#[tokio::test]
async fn a_child_on_an_engine_with_no_child_engine_ends_its_incarnation() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    mint(&edge, CHILD, "kid", "mock", Some(OWNER)).await;
    let plans = Plans::default();
    let mut daemon = daemon(&edge, vec![hosted("opencode")], plans.clone());
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert!(plans.0.lock().unwrap().is_empty(), "not planned");
    assert_eq!(
        ended(&session_events(&edge, CHILD).await),
        [(1, "launch-failed".to_string())]
    );
}

/// While draining (a stop asked), no child is started: nothing is planned.
#[tokio::test]
async fn a_draining_daemon_starts_no_child() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    mint(&edge, CHILD, "kid", "opencode", Some(OWNER)).await;
    let plans = Plans::default();
    let mut daemon = daemon(&edge, vec![hosted("opencode")], plans.clone());
    daemon.tick(&edge.store, edge.catalog(), true).await;
    assert!(plans.0.lock().unwrap().is_empty());
    assert!(ended(&session_events(&edge, CHILD).await).is_empty());
}

/// Send `command` to `session`'s stream.
async fn command(edge: &TestEdge, session: &str, command: sessions::SessionCommand) {
    let book = CommandBook::command_of(session_cover(session), &command);
    edge.handle(book).await.unwrap();
}

/// An engine with no child adapter (not in `CHILD_ENGINES`, OD-58).
const NO_CHILD_ADAPTER: &str = "mock";

/// The owner of `OWNER`: `OWNER` is itself a driven child.
const GRANDPARENT: &str = "5f0c7a52-4444-5444-8444-000000000004";

/// `child`, launched by `OWNER`, whose title failed once (retitle `retitle`),
/// its first incarnation over (an idle reap, which tells its owner nothing),
/// so none is started and the owner is owed the title notice alone.
async fn titleless(edge: &Arc<TestEdge>, child: &str, harp: &str, retitle: &str) {
    mint(edge, child, harp, "opencode", Some(OWNER)).await;
    runs_application::Facts::new(Arc::clone(edge))
        .incarnation_ended(child, 1, "idle-reaped")
        .await
        .unwrap();
    let purpose = runs::TitlePurpose {
        session: child.to_string(),
        project_id: "calm-otter".to_string(),
        retitle: retitle.to_string(),
        attempt: 1,
        inputs: String::new(),
    };
    let failure = session_policies::TitleFailure {
        reason: "no answer".to_string(),
        kind: sessions::TitleFailureKind::Retryable,
        inputs: String::new(),
    };
    let failed = session_policies::title_failed(&purpose, &failure).expect("a session id");
    edge.record(failed.book()).await.unwrap();
}

/// The key of the notice that `child`'s title failed for `retitle`.
fn title_notice(child: &str, retitle: &str) -> String {
    format!("{}{child}:title:{retitle}", session_policies::NOTICE_PREFIX)
}

/// A daemon over `OWNER`, a driven child on an engine with no child adapter
/// (it takes no delivery, so the session refuses each notice it is sent), and
/// `CHILD`, whose title failed: the notice to `OWNER` is refused each time it
/// is sent. What the daemon logs.
async fn a_refused_notice(edge: &Arc<TestEdge>) -> (Daemon<TestEdge>, Arc<Mutex<Vec<String>>>) {
    assert!(!session_policies::CHILD_ENGINES.contains(&NO_CHILD_ADAPTER));
    mint(edge, GRANDPARENT, "root", "opencode", None).await;
    mint(edge, OWNER, "boss", NO_CHILD_ADAPTER, Some(GRANDPARENT)).await;
    runs_application::Facts::new(Arc::clone(edge))
        .incarnation_ended(OWNER, 1, "idle-reaped")
        .await
        .unwrap();
    titleless(edge, CHILD, "kid", "t1").await;
    let said = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&said);
    let daemon = daemon_saying(
        edge,
        Vec::new(),
        Plans::default(),
        Box::new(move |line| log.lock().unwrap().push(line.to_string())),
    );
    (daemon, said)
}

/// How many times the child's title notice was refused.
fn refusals(said: &Mutex<Vec<String>>) -> usize {
    let refused = format!("{} refused", title_notice(CHILD, "t1"));
    said.lock()
        .unwrap()
        .iter()
        .filter(|line| line.starts_with(&refused))
        .count()
}

/// `daemon`'s board and pending messages, as a persistent model holds them when its daemon
/// starts: current with the store's log (the test's folds are in memory, so it steps them).
async fn caught_up(daemon: &mut Daemon<TestEdge>, edge: &Arc<TestEdge>) {
    daemon
        .board
        .step(&edge.store, edge.catalog())
        .await
        .unwrap();
    daemon
        .delivery
        .step(&edge.store, edge.catalog())
        .await
        .unwrap();
}

/// The keys of the plan's sends, as the daemon would take them now.
fn sends(daemon: &Daemon<TestEdge>) -> Vec<String> {
    daemon
        .plan()
        .into_iter()
        .filter_map(|(_, step)| match step {
            session_policies::Step::Send(sent) => Some(sent.key),
            _ => None,
        })
        .collect()
}

/// A daemon started over a store whose messages were sent before it did not
/// send them again: the plan owes a message the store does not hold, never one
/// it holds (the first round of every start used to re-send every notice in
/// the store's history, each a DUPLICATE the kernel answered after loading the
/// owner's stream). What is owed after the restart is still sent.
#[tokio::test]
async fn a_restart_sends_nothing_already_sent_and_still_sends_what_is_owed() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    titleless(&edge, CHILD, "kid", "t1").await;
    let notice = title_notice(CHILD, "t1");
    let mut first = daemon(&edge, Vec::new(), Plans::default());
    caught_up(&mut first, &edge).await;
    assert!(sends(&first).contains(&notice), "owed before it is sent");
    assert!(first.tick(&edge.store, edge.catalog(), false).await, "sent");
    // The daemon restarts: a new one over the same store, nothing remembered.
    let mut second = daemon(&edge, Vec::new(), Plans::default());
    caught_up(&mut second, &edge).await;
    assert!(
        !sends(&second).contains(&notice),
        "already sent: {:?}",
        sends(&second)
    );
    // A notice owed after the restart is sent, once the daemon's models hold it.
    titleless(&edge, LATER_CHILD, "later", "t2").await;
    let later = title_notice(LATER_CHILD, "t2");
    assert!(
        second.tick(&edge.store, edge.catalog(), false).await,
        "the owed notice is sent"
    );
    let mut third = daemon(&edge, Vec::new(), Plans::default());
    caught_up(&mut third, &edge).await;
    assert!(
        !sends(&third).contains(&later) && !sends(&third).contains(&notice),
        "and each is recorded once sent: {:?}",
        sends(&third)
    );
}

/// A step refused is not sent again while the store has not changed: a
/// second round over the same store sends nothing.
#[tokio::test]
async fn a_refused_step_is_not_retried_while_the_store_is_unchanged() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, said) = a_refused_notice(&edge).await;
    assert!(daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(refusals(&said), 1);
    assert!(!daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(refusals(&said), 1, "not retried");
}

/// A step refused is sent again once the store changed: a new event on a
/// session the board folds (the child kept) clears the refusals.
#[tokio::test]
async fn a_refused_step_is_retried_once_the_store_changed() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, said) = a_refused_notice(&edge).await;
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(refusals(&said), 1);
    // A new event on a session the board folds: the child kept.
    command(
        &edge,
        CHILD,
        sessions::SessionCommand::from(sessions::SetKept { kept: true }),
    )
    .await;
    assert!(daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(refusals(&said), 2, "retried");
}

/// `CHILD`'s first run's root, as text.
fn child_run() -> String {
    uuid::Uuid::from_slice(&runs::run_root(CHILD, 1).value)
        .unwrap()
        .to_string()
}

/// The reasons `CHILD`'s first run's stream holds a `StopRequested` for.
async fn stops_asked(edge: &Arc<TestEdge>) -> Vec<String> {
    use angzarr_embedded::Payload as _;
    let run = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(CHILD, 1)),
        edition: None,
    };
    edge.events(&run, 0)
        .await
        .unwrap()
        .iter()
        .filter_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                match runs::RunEvent::from_any(any) {
                    Ok(runs::RunEvent::StopRequested(stop)) => Some(stop.reason),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// A one-shot the daemon hosts is what the record says is live: a run of the
/// one-shot mode enqueued and not ended, as the board folds it; a terminal
/// run is not one.
#[tokio::test]
async fn the_one_shots_a_daemon_hosts_are_the_live_one_shot_runs_of_its_record() {
    let edge = Arc::new(TestEdge::new());
    a_run_in(&edge, true, runs::RunMode::OneShot).await;
    let mut hosting = daemon(&edge, Vec::new(), Plans::default());
    hosting.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(
        hosting.hosted_one_shots(),
        vec![(CHILD.to_string(), child_run())]
    );

    let other = Arc::new(TestEdge::new());
    a_run(&other, true).await;
    let mut terminal = daemon(&other, Vec::new(), Plans::default());
    terminal.tick(&other.store, other.catalog(), false).await;
    assert!(
        terminal.hosted_one_shots().is_empty(),
        "a terminal run is no one-shot"
    );
}

/// The daemon's end asks every one-shot it hosts to stop: `RequestStop` on its
/// run's stream, once, which its hosting thread follows.
#[tokio::test]
async fn the_daemons_end_asks_its_one_shots_to_stop_on_their_streams() {
    let edge = Arc::new(TestEdge::new());
    a_run_in(&edge, true, runs::RunMode::OneShot).await;
    let mut daemon = daemon(&edge, Vec::new(), Plans::default());
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert!(stops_asked(&edge).await.is_empty(), "not asked");
    daemon.end_all().await;
    assert_eq!(stops_asked(&edge).await, vec!["SIGTERM".to_string()]);
    daemon.end_all().await;
    assert_eq!(
        stops_asked(&edge).await.len(),
        1,
        "once: the stop is keyed by the run"
    );
}

/// The trust named `name`, granted by the user through `edge` (step 8 U1).
async fn trusted(edge: &TestEdge, name: &str) {
    let grant = trust::GrantTrust {
        name: name.to_string(),
        project_id: "calm-otter".to_string(),
        etag: "e".to_string(),
        current_etag: "e".to_string(),
        actor: trust::Actor {
            user: "alice".to_string(),
        },
    };
    let cover = angzarr_embedded::v1::Cover {
        aggregate: trust::TRUST_DOMAIN.to_string(),
        root: Some(trust::trust_root(name)),
        edition: None,
    };
    edge.serve(
        sessions::keyed_book(cover, &grant, "grant"),
        run_ports::Arrival::Loopback,
    )
    .await
    .unwrap();
}

/// A library tree's baseline, as a previous daemon's read recorded it
/// (step 10a U0): the tree.
async fn observed(edge: &TestEdge) -> library_tree::TreeName {
    let project = sessions::ProjectName::parse("projects/calm-quiet-heron").unwrap();
    let tree = library_tree::TreeName::checkout(project, "brisk-copper-moth").unwrap();
    let fact = library_tree::RecordTreeListed {
        name: tree.to_string(),
        base_cause: String::new(),
        files: Vec::new(),
    };
    edge.record(library_tree::listing_book(&tree, &fact))
        .await
        .unwrap();
    tree
}

/// Step 10a U0, after the Captain's ruling that no read model is caught up at the start: the
/// library checkouts are the one fold not yet persisted, so a fresh daemon holds the trees a
/// previous daemon observed once its FIRST ROUND has caught the model up (its first scan reads
/// every stream), never at its start.
#[tokio::test]
async fn a_fresh_daemon_holds_the_library_trees_observed_once_its_first_round_has_run() {
    let edge = Arc::new(TestEdge::new());
    let tree = observed(&edge).await;
    let folds = Folds::default();
    let mut daemon = Daemon::new(Ports {
        folds: folds.clone(),
        ..ports(
            &edge,
            vec![hosted("opencode")],
            Plans::default(),
            Box::new(|_| {}),
        )
    });
    let etag = || {
        folds
            .checkouts
            .checkouts()
            .etag(&tree.root(), "config.yaml")
    };
    assert_eq!(etag(), None, "nothing folded yet");
    daemon.start_up().await.unwrap();
    assert_eq!(etag(), None, "the start catches no model up");
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert!(etag().is_some(), "the first round holds the tree");
}

/// `session`'s first run, enqueued and never started.
async fn enqueue_first_run(edge: &Arc<TestEdge>, session: &str) {
    runs_application::Enqueuer::new(Arc::clone(edge))
        .enqueue(runs_application::EnqueueRequest {
            session: session.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Structured,
            evidence: runs_application::Evidence::passing("claude-code"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
}

/// Captain ruling 2026-12-17: "the read models should be persistent and we do not do catch up on
/// start. The aggregate roots will get new messages as they need them and those will trigger
/// catch ups." A fresh daemon over a store a previous daemon wrote reads NONE of that log at its
/// start: a model that was persistent holds its rows already, and a stream is caught up when a
/// message reaches it. The folds here are the ones this daemon's root would hand it empty and no
/// kernel registered, so what the start read shows: nothing.
#[tokio::test]
async fn a_fresh_daemon_catches_no_read_model_up_at_its_start() {
    let edge = Arc::new(TestEdge::new());
    // What a previous daemon left: a session, a prompt its hook recorded,
    // a message to it, a project's trust (step 8 U1) and a turn queued on a
    // terminal run, never fed.
    mint(&edge, CHILD, "kid", "opencode", None).await;
    trusted(&edge, "projects/calm-quiet-heron/trust").await;
    enqueue_first_run(&edge, CHILD).await;
    command(
        &edge,
        CHILD,
        sessions::SessionCommand::from(sessions::SendMessage {
            message_id: "m1".to_string(),
            delivery: sessions::Delivery::Wake,
            text: "a wake".to_string(),
            requester: None,
            in_reply_to: None,
            record_unwakeable: false,
            sender_turn: None,
            notice_of: None,
        }),
    )
    .await;
    let folds = Folds::default();
    let mut daemon = Daemon::new(Ports {
        folds: folds.clone(),
        ..ports(
            &edge,
            vec![hosted("opencode")],
            Plans::default(),
            Box::new(|_| {}),
        )
    });
    daemon.start_up().await.unwrap();
    assert!(
        folds.index.index().records().is_empty(),
        "the session index read nothing"
    );
    assert!(
        folds.board.board().session(CHILD).is_none(),
        "the board read nothing"
    );
    assert!(
        folds.delivery.delivery().sent(CHILD, "m1").is_none(),
        "the delivery model read nothing"
    );
    assert!(
        folds.trusts.index().trusted_now().is_empty(),
        "the trust index read nothing"
    );
}

/// A run's stream is the one its id names: an id that is no UUID names none, and
/// is refused rather than addressed as the nil UUID's stream, where the lease,
/// the stop and the holder's notice of every such run would meet.
#[test]
fn a_run_id_that_is_no_uuid_has_no_stream_root() {
    use crate::lease::root_of;
    for text in ["not a uuid", "", "00000000-0000-0000-0000-000000000000"] {
        assert!(root_of(text).is_err(), "{text:?}");
    }
    let id = "0195f0a4-7b1e-7000-8000-000000000001";
    assert_eq!(
        root_of(id).unwrap().value,
        uuid::Uuid::parse_str(id).unwrap().as_bytes().to_vec()
    );
}

/// A run enqueued and never started, whose daemon is gone, is ended launch-orphaned by the
/// start-up sweep.
#[tokio::test]
async fn the_sweep_ends_a_run_enqueued_and_never_started_launch_orphaned() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, CHILD, "kid", "opencode", None).await;
    runs_application::Enqueuer::new(Arc::clone(&edge))
        .enqueue(runs_application::EnqueueRequest {
            session: CHILD.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Structured,
            evidence: runs_application::Evidence::passing("opencode"),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    let mut daemon = Daemon::new(ports(&edge, Vec::new(), Plans::default(), Box::new(|_| {})));
    daemon.start_up().await.unwrap();
    assert_eq!(run_ends(&edge).await, [runs::EndCause::LaunchOrphaned]);
}

/// A child whose plan fails ends its incarnation launch-failed, so its session reads ended.
#[tokio::test]
async fn a_launch_whose_plan_fails_ends_its_incarnation_launch_failed() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    mint(&edge, CHILD, "kid", "opencode", Some(OWNER)).await;
    let ports = ports(
        &edge,
        vec![hosted("opencode"), hosted("opencode")],
        Plans::default(),
        Box::new(|_| {}),
    );
    let mut daemon = Daemon::new(ports);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(
        ended(&session_events(&edge, CHILD).await),
        [(1, "launch-failed".to_string())]
    );
}

/// A child whose engine no registered adapter hosts is refused like a failed plan: its
/// incarnation ends launch-failed.
#[tokio::test]
async fn a_launch_no_engine_hosts_ends_its_incarnation_launch_failed() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    mint(&edge, CHILD, "kid", "mock", Some(OWNER)).await;
    let ports = ports(
        &edge,
        vec![hosted("opencode")],
        Plans::default(),
        Box::new(|_| {}),
    );
    let mut daemon = Daemon::new(ports);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(
        ended(&session_events(&edge, CHILD).await),
        [(1, "launch-failed".to_string())]
    );
}

/// A source of dead letters the test sets, and counts the surveys of.
#[derive(Default)]
struct Letters {
    kept: Mutex<Vec<session_policies::StuckLetter>>,
    surveys: Mutex<u32>,
}

impl crate::StuckLetters for Letters {
    fn survey(
        &self,
    ) -> run_ports::BoxFuture<'_, Result<Vec<session_policies::StuckLetter>, String>> {
        Box::pin(async move {
            *self.surveys.lock().unwrap() += 1;
            Ok(self.kept.lock().unwrap().clone())
        })
    }
}

/// A clock the test sets.
#[derive(Default)]
struct Moved(Mutex<std::time::Duration>);

impl crate::Monotonic for Moved {
    fn now(&self) -> std::time::Duration {
        *self.0.lock().unwrap()
    }
}

/// A dead letter about `CHILD`'s session stream.
fn a_letter_on_the_child() -> session_policies::StuckLetter {
    session_policies::StuckLetter {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: CHILD.to_string(),
        at: "seq:3".to_string(),
        component: "session-index".to_string(),
        why: "ANGZARR_REASON_UNHANDLED_HANDLER_ERROR".to_string(),
    }
}

/// The ids of the dead-letter notices `session`'s stream holds.
async fn messages_held(edge: &Arc<TestEdge>, session: &str) -> Vec<String> {
    edge.events(&session_cover(session), 0)
        .await
        .unwrap()
        .iter()
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) => match SessionEvent::from_any(any) {
                Ok(SessionEvent::MessageSent(sent)) if sent.message_id.contains(":stuck:") => {
                    Some(sent.message_id)
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A dead letter on a child's stream is told to its owner exactly once (rule 6): a daemon that
/// restarts, and a context clear on the owner, send it no second time.
#[tokio::test]
async fn a_dead_letter_is_told_to_the_owner_once_whatever_restarts_or_clears_follow() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    mint(&edge, CHILD, "kid", "opencode", Some(OWNER)).await;
    let letters = Arc::new(Letters::default());
    letters.kept.lock().unwrap().push(a_letter_on_the_child());
    let key = format!("notice:stuck:letter:sessions/{CHILD}:seq:3:session-index");
    let started = |letters: &Arc<Letters>| {
        daemon(&edge, Vec::new(), Plans::default()).surveying_letters(Arc::clone(letters) as _)
    };
    let mut first = started(&letters);
    first.start_up().await.unwrap();
    assert!(first.tick(&edge.store, edge.catalog(), false).await, "told");
    assert_eq!(
        messages_held(&edge, OWNER).await,
        std::slice::from_ref(&key)
    );
    // The owner's context is cleared, and the daemon restarts, twice.
    edge.record(runs_application::clear_handed_book(
        &uuid(OWNER),
        OWNER,
        "clear-1",
    ))
    .await
    .unwrap();
    for _ in 0..2 {
        let mut again = started(&letters);
        again.start_up().await.unwrap();
        again.tick(&edge.store, edge.catalog(), false).await;
        assert!(!sends(&again).contains(&key), "{:?}", sends(&again));
    }
    assert_eq!(
        messages_held(&edge, OWNER).await,
        std::slice::from_ref(&key),
        "told once"
    );
}

/// The store is surveyed at start-up and then once per interval, not on every round.
#[tokio::test]
async fn the_dead_letters_are_surveyed_at_start_and_once_per_interval() {
    let edge = Arc::new(TestEdge::new());
    let letters = Arc::new(Letters::default());
    let clock = Arc::new(Moved::default());
    let mut daemon = daemon(&edge, Vec::new(), Plans::default())
        .surveying_letters(Arc::clone(&letters) as _)
        .clocked(Arc::clone(&clock) as _);
    daemon.start_up().await.unwrap();
    for _ in 0..3 {
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert_eq!(*letters.surveys.lock().unwrap(), 1, "the first round only");
    *clock.0.lock().unwrap() = crate::STUCK_SURVEY_INTERVAL;
    for _ in 0..3 {
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert_eq!(*letters.surveys.lock().unwrap(), 2, "then one per interval");
}
