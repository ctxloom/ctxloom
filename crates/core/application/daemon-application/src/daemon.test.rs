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

use crate::{
    ChildHomes, ChildPlans, Daemon, Ears, Folds, HostedEngine, Place, Ports, Recording, Swept,
};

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
    ) -> Result<Previewed, String> {
        self.0.lock().unwrap().push(engine.to_string());
        Err("library-application-no-agent".to_string())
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
            launches: edge.launches(),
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
    edge.handle(runs_application::lease_taken_book(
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
        domain: runs::RUN_DOMAIN.to_string(),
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
    edge.handle(runs_application::lease_lapsed_book(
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

/// A child of session CHILD, minted on `runtime`, started by a killed daemon
/// and lost: the daemon `leg` removes containers for sweeps it at start-up.
async fn sweep_of_a_lost_child_on(runtime: &str, leg: Arc<AskedOf>) -> Vec<Swept> {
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
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap()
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

/// A sweep of a run that never ran in a container asks no container engine:
/// a host run's end is not delayed by (or made to touch) the machine's engine.
#[tokio::test]
async fn the_sweep_of_a_host_childs_run_never_asks_the_container_leg() {
    let leg = Arc::new(AskedOf::default());
    let swept = sweep_of_a_lost_child_on("", Arc::clone(&leg)).await;
    assert_eq!(swept.len(), 1);
    assert_eq!(
        swept[0].container,
        isolation_ports::ContainerReleased::Nothing
    );
    assert!(leg.0.lock().unwrap().is_empty());
}

/// A swept child that ran on a container runtime is released through the
/// container leg, asked by its run id, and reported as removed.
#[tokio::test]
async fn the_sweep_of_a_container_childs_run_asks_the_container_leg_by_its_run() {
    let leg = Arc::new(AskedOf::default());
    let swept = sweep_of_a_lost_child_on("container-rootless", Arc::clone(&leg)).await;
    assert_eq!(
        swept[0].container,
        isolation_ports::ContainerReleased::Removed
    );
    let run = uuid::Uuid::from_slice(&runs::run_root(CHILD, 1).value)
        .unwrap()
        .hyphenated()
        .to_string();
    assert_eq!(*leg.0.lock().unwrap(), [run]);
}

/// T18: the daemon's FIRST step is the sweep. A child a killed daemon hosted
/// (started, its lease the dead daemon's) is ended `RecordRunnerLost` and its
/// incarnation closed, before anything is hosted; a second start ends
/// nothing again.
#[tokio::test]
async fn the_start_sweeps_a_killed_daemons_child_and_ends_it_once() {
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
    let swept = daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
    assert_eq!(
        swept,
        [Swept {
            run: runs::run_root(CHILD, 1),
            session: CHILD.to_string(),
            incarnation: 1,
            started: true,
            project_dir: "/work".to_string(),
            workspace: "/work".to_string(),
            released: run_launcher::Released::Nothing,
            container: isolation_ports::ContainerReleased::Nothing,
        }]
    );
    let run = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(CHILD, 1)),
        edition: None,
    };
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
    assert!(daemon
        .start_up(&edge.store, edge.catalog())
        .await
        .unwrap()
        .is_empty());
}

/// Enqueue `CHILD`'s first run (its lease a frontend's of another process),
/// and start it when `started`.
async fn a_run(edge: &Arc<TestEdge>, started: bool) {
    a_run_in(edge, started, runs::RunMode::Interactive).await;
}

/// `a_run` of the given mode.
async fn a_run_in(edge: &Arc<TestEdge>, started: bool, mode: runs::RunMode) {
    mint(edge, CHILD, "kid", "opencode", None).await;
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
        domain: runs::RUN_DOMAIN.to_string(),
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
async fn folded_by_the_kernel(
    launches: &pending_launches::PendingLaunches,
    edge: &TestEdge,
    cover: Cover,
) {
    use angzarr_embedded::angzarr_router::hpb::ProjectRequest;
    use angzarr_embedded::v1::EventBook;
    use angzarr_embedded::ProjectorHandler as _;
    let pages = edge.events(&cover, 0).await.unwrap();
    let request = ProjectRequest {
        events: Some(EventBook {
            next_sequence: pages.last().map_or(0, |page| page.sequence + 1),
            cover: Some(cover),
            pages,
            snapshot: None,
            ..Default::default()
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
    folded_by_the_kernel(&folds.launches, &edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.launches, &edge, run_cover()).await;
    assert_eq!(daemon.live_run_count(), 1, "seen once the kernel folded it");
    lapse(&edge, CHILD).await;
    assert_eq!(
        daemon.live_run_count(),
        1,
        "the end is not folded yet: no walk finds it"
    );
    folded_by_the_kernel(&folds.launches, &edge, run_cover()).await;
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

/// Each catch-up of the start, and the sweep after them, is said with how long
/// it took on the daemon's clock, in the order they run: what a slow start is
/// read from (the log is the only place a daemon's phases show).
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
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
    let timed: Vec<String> = said
        .lock()
        .unwrap()
        .iter()
        .filter(|line| line.starts_with("start-up: "))
        .cloned()
        .collect();
    assert_eq!(
        timed,
        [
            "start-up: the board's catch-up took 5 ms",
            "start-up: the pending messages' catch-up took 5 ms",
            "start-up: the session index's catch-up took 5 ms",
            "start-up: the trust index's catch-up took 5 ms",
            "start-up: the station index's catch-up took 5 ms",
            "start-up: the pending approvals' catch-up took 5 ms",
            "start-up: the session timelines' catch-up took 5 ms",
            "start-up: the library checkouts' catch-up took 5 ms",
            "start-up: the pending launches' catch-up took 5 ms",
            "start-up: the sweep took 5 ms",
            "start-up: the unrun titles' record took 5 ms",
            "start-up: the owed distills' write took 5 ms",
        ]
    );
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
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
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
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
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

/// How many lease events (taken, renewed, graced, released) `CHILD`'s first
/// run holds beyond its take.
async fn lease_events(edge: &TestEdge) -> usize {
    events(edge, &run_cover())
        .await
        .iter()
        .filter(|any| {
            matches!(
                RunEvent::from_any(any),
                Ok(RunEvent::LeaseRenewed(_)
                    | RunEvent::LeaseGraced(_)
                    | RunEvent::LeaseReleased(_))
            )
        })
        .count()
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
    folded_by_the_kernel(&folds.launches, edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.launches, edge, run_cover()).await;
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
    folded_by_the_kernel(&folds.launches, &edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.launches, &edge, run_cover()).await;
    let before = run_event_count(&edge).await;
    for _ in 0..4 {
        *clock.0.lock().unwrap() += run_ports::renew_every(LEASE_SECONDS) * 3;
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert_eq!(run_event_count(&edge).await, before);
    assert_eq!(lease_events(&edge).await, 0);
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
    assert!(daemon
        .start_up(&edge.store, edge.catalog())
        .await
        .unwrap()
        .is_empty());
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
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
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
    let swept = daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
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

/// A daemon over `OWNER`, which launched `CHILD` (a child on an engine with
/// no child adapter, whose incarnation has ended) with a first task: the
/// task is a WAKE, and such a child takes an inform alone, so the session
/// refuses it each time it is sent. What the daemon logs.
async fn a_refused_first_task(edge: &Arc<TestEdge>) -> (Daemon<TestEdge>, Arc<Mutex<Vec<String>>>) {
    assert!(!session_policies::CHILD_ENGINES.contains(&NO_CHILD_ADAPTER));
    mint(edge, OWNER, "boss", "opencode", None).await;
    mint(edge, CHILD, "kid", NO_CHILD_ADAPTER, Some(OWNER)).await;
    // Its first incarnation over, so none is started; an idle reap, which
    // tells its owner nothing (step 9 tells an owner of every other end).
    runs_application::Facts::new(Arc::clone(edge))
        .incarnation_ended(CHILD, 1, "idle-reaped")
        .await
        .unwrap();
    admitted_with_a_task(edge, CHILD, "kid", NO_CHILD_ADAPTER).await;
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

/// How many times the child's first task was refused.
fn refusals(said: &Mutex<Vec<String>>) -> usize {
    let refused = format!("launch:{CHILD} refused");
    said.lock()
        .unwrap()
        .iter()
        .filter(|line| line.starts_with(&refused))
        .count()
}

/// `OWNER` launches `child` (a child on a claude-code engine, its first
/// incarnation over, so none is started) with a first task.
async fn launched_with_a_task(edge: &Arc<TestEdge>, child: &str, harp: &str) {
    mint(edge, child, harp, "opencode", Some(OWNER)).await;
    runs_application::Facts::new(Arc::clone(edge))
        .incarnation_ended(child, 1, "idle-reaped")
        .await
        .unwrap();
    admitted_with_a_task(edge, child, harp, "opencode").await;
}

/// `child` records its own launch (a first task, its engine), then `OWNER`
/// admits it.
async fn admitted_with_a_task(edge: &Arc<TestEdge>, child: &str, harp: &str, engine: &str) {
    edge.handle(
        sessions::agent_launch_book(
            child,
            sessions::AgentLaunch {
                owner: Some(sessions::SessionRef {
                    project_id: "calm-otter".to_string(),
                    session: OWNER.to_string(),
                }),
                harp: harp.to_string(),
                engine: engine.to_string(),
                prompt: "port the parser".to_string(),
                runtime: "host".to_string(),
                workspace: "none".to_string(),
                ..sessions::AgentLaunch::default()
            },
        )
        .unwrap(),
    )
    .await
    .unwrap();
    command(
        edge,
        OWNER,
        sessions::SessionCommand::from(sessions::LaunchChild {
            child_project_id: "calm-otter".to_string(),
            child_session: child.to_string(),
            child_root: "/work".to_string(),
            trust: sessions::TargetTrust {
                same_project: true,
                trusted: false,
            },
            delegation_limit: 4,
            requester: None,
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            harp: String::new(),
            output_dir: "/work/out/kid".to_string(),
        }),
    )
    .await;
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
/// it holds (the first round of every start used to re-send every notice and
/// first task in the store's history, each a DUPLICATE the kernel answered after
/// loading the owner's stream). What is owed after the restart is still sent.
#[tokio::test]
async fn a_restart_sends_nothing_already_sent_and_still_sends_what_is_owed() {
    let edge = Arc::new(TestEdge::new());
    mint(&edge, OWNER, "boss", "opencode", None).await;
    launched_with_a_task(&edge, CHILD, "kid").await;
    let task = format!("launch:{CHILD}");
    let mut first = daemon(&edge, Vec::new(), Plans::default());
    first.start_up(&edge.store, edge.catalog()).await.unwrap();
    assert!(sends(&first).contains(&task), "owed before it is sent");
    assert!(first.tick(&edge.store, edge.catalog(), false).await, "sent");
    // The daemon restarts: a new one over the same store, nothing remembered.
    let mut second = daemon(&edge, Vec::new(), Plans::default());
    second.start_up(&edge.store, edge.catalog()).await.unwrap();
    assert!(
        !sends(&second).contains(&task),
        "already sent: {:?}",
        sends(&second)
    );
    // A task owed after the restart is sent, once the daemon's models hold it.
    launched_with_a_task(&edge, LATER_CHILD, "later").await;
    let later = format!("launch:{LATER_CHILD}");
    assert!(
        second.tick(&edge.store, edge.catalog(), false).await,
        "the owed task is sent"
    );
    let mut third = daemon(&edge, Vec::new(), Plans::default());
    third.start_up(&edge.store, edge.catalog()).await.unwrap();
    assert!(
        !sends(&third).contains(&later) && !sends(&third).contains(&task),
        "and each is recorded once sent: {:?}",
        sends(&third)
    );
}

/// A step refused is not sent again while the store has not changed: a
/// second round over the same store sends nothing.
#[tokio::test]
async fn a_refused_step_is_not_retried_while_the_store_is_unchanged() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, said) = a_refused_first_task(&edge).await;
    assert!(daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(refusals(&said), 1);
    assert!(!daemon.tick(&edge.store, edge.catalog(), false).await);
    assert_eq!(refusals(&said), 1, "not retried");
}

/// A step refused is sent again once the store changed: a new event on a
/// session the board folds (a watch of the child opened) clears the refusals.
#[tokio::test]
async fn a_refused_step_is_retried_once_the_store_changed() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, said) = a_refused_first_task(&edge).await;
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(refusals(&said), 1);
    // A new event on a session the board folds: a watch of it opened.
    edge.handle(sessions::watch_opened_book(CHILD, "mcp:1").unwrap())
        .await
        .unwrap();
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
        domain: runs::RUN_DOMAIN.to_string(),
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
        domain: trust::TRUST_DOMAIN.to_string(),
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
    let fact = library_tree::RecordTreeObserved {
        name: tree.to_string(),
        kind: library_tree::TreeKind::Checkout,
        base_cause: String::new(),
        head_before: String::new(),
        head_after: "h-0".to_string(),
        tree_after: "t-0".to_string(),
        changes: Vec::new(),
        dirty_after: Vec::new(),
        baseline: true,
    };
    edge.serve(
        library_tree::observation_book(&tree, &fact),
        run_ports::Arrival::Loopback,
    )
    .await
    .unwrap();
    tree
}

/// Step 10a U0: a fresh daemon holds the library trees a previous daemon
/// observed at its start, before its first round.
#[tokio::test]
async fn a_fresh_daemon_holds_the_library_trees_observed_before_its_first_round() {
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
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
    assert!(etag().is_some(), "the tree is held at the start");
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

/// The owner's condition on a FRESH daemon: every read model it plans and
/// answers from (the session index, its transcripts included, the board and
/// the pending messages) is caught up with the store's log at its start,
/// before it serves anything (the root publishes it only after `start_up`):
/// a new daemon over a store a previous daemon wrote answers its first read
/// from those events, with no round (`tick`) run first.
#[tokio::test]
async fn a_fresh_daemon_catches_every_read_model_up_before_its_first_round() {
    let edge = Arc::new(TestEdge::new());
    // What a previous daemon left: a session, a prompt its hook recorded,
    // a message to it, and a project's trust (step 8 U1).
    mint(&edge, CHILD, "kid", "opencode", None).await;
    trusted(&edge, "projects/calm-quiet-heron/trust").await;
    // Its first run (the transcript is the run's), enqueued and never started.
    enqueue_first_run(&edge, CHILD).await;
    let prompt = CommandBook {
        cover: Some(Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(CHILD, 1)),
            edition: None,
        }),
        page: Some(angzarr_embedded::v1::CommandPage {
            body: Some(angzarr_embedded::v1::command_page::Body::Fact(
                angzarr_embedded::v1::Fact {
                    payload: Some(
                        angzarr_embedded::Any::from_msg(
                            &angzarr_embedded::markup::DomainMessage::to_wire(
                                &runs::RecordPromptSubmitted {
                                    prompt_id: "p1".to_string(),
                                    prompt: "left by the previous daemon".to_string(),
                                    ..Default::default()
                                },
                            ),
                        )
                        .unwrap(),
                    ),
                    origin: Some(angzarr_embedded::v1::FactOrigin {
                        external_id: format!("hook:prompt:{CHILD}:p1"),
                        description: String::new(),
                    }),
                },
            )),
            ..angzarr_embedded::v1::CommandPage::default()
        }),
    };
    edge.serve(prompt, run_ports::Arrival::Loopback)
        .await
        .unwrap();
    edge.handle(sessions::watch_opened_book(CHILD, "mcp:1").unwrap())
        .await
        .unwrap();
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
    // The new daemon's folds, as its root hands them in and its API reads
    // them: empty, none of them registered in this kernel.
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
    assert!(
        folds.index.index().records().is_empty(),
        "nothing folded yet"
    );
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
    // No tick has run.
    let index = folds.index.index();
    let record = index
        .records()
        .into_iter()
        .find(|r| r.harp == "kid")
        .expect("the session is indexed at the start");
    assert!(
        index
            .transcript(&record.id)
            .is_some_and(|entries| format!("{entries:?}").contains("left by the previous daemon")),
        "its transcript is folded at the start"
    );
    drop(index);
    assert!(
        folds.board.board().session(CHILD).is_some(),
        "the board holds it at the start"
    );
    // The session is a terminal's, so its message is carried by a turn its run
    // was queued: sent, though no longer pending.
    assert!(
        folds.pending.pending().sent(CHILD, "m1").is_some(),
        "its message is folded at the start"
    );
    assert_eq!(
        folds.trusts.index().trusted_now().len(),
        1,
        "the trust a previous daemon recorded is listed at the start"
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
    daemon.start_up(&edge.store, edge.catalog()).await.unwrap();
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

// ------------------------------------------------------------ station lapse

const SITE: &str = "host-1";
const STATION_TTL: u32 = 30;

fn station_cover() -> Cover {
    Cover {
        domain: station::STATION_DOMAIN.to_string(),
        root: Some(station::station_root(SITE)),
        edition: None,
    }
}

/// The liveness holder of the attachment at `epoch`: `station:<site>:<epoch>`.
fn station_holder(epoch: u32) -> String {
    format!("station:{SITE}:{epoch}")
}

/// A fact on the site's station stream, as a holder delivers one.
fn station_fact(fact: impl angzarr_embedded::markup::DomainMessage, key: &str) -> CommandBook {
    use angzarr_embedded::v1::{command_page, CommandPage, Fact, FactOrigin};
    CommandBook {
        cover: Some(station_cover()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(angzarr_embedded::Any::from_msg(&fact.to_wire()).unwrap()),
                origin: Some(FactOrigin {
                    external_id: key.to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

/// The site's station launched with a bootstrap and attached at epoch 1 for `STATION_TTL`.
async fn a_station_attached(edge: &TestEdge) {
    let digest = vec![7u8; station::DIGEST_LEN];
    edge.handle(station_fact(
        station::RecordStationCredential {
            site: SITE.to_string(),
            kind: station::StationCredentialKind::Bootstrap,
            digest: digest.clone(),
        },
        &station::bootstrap_key(SITE, 1, &[7u8; station::DIGEST_LEN]),
    ))
    .await
    .unwrap();
    edge.handle(CommandBook::command_of(
        station_cover(),
        &station::StationCommand::from(station::AttachStation {
            site: SITE.to_string(),
            proof: digest,
            ttl_seconds: STATION_TTL,
            kind: station::StationKind::Host,
            parent: String::new(),
            seen_epoch: 0,
            holder_silent: false,
            take_over: false,
            daemon_started: None,
            request: String::new(),
        }),
    ))
    .await
    .unwrap();
}

/// The events of the site's station stream.
async fn station_events(edge: &TestEdge) -> Vec<station::StationEvent> {
    events(edge, &station_cover())
        .await
        .iter()
        .map(|any| station::StationEvent::from_any(any).unwrap())
        .collect()
}

/// How many lapses the site's stream records.
async fn station_lapses(edge: &TestEdge) -> usize {
    station_events(edge)
        .await
        .iter()
        .filter(|event| matches!(event, station::StationEvent::StationLapsed(_)))
        .count()
}

/// A daemon over a station attached at epoch 1, its station index the edge's kernel's, its
/// station liveness on a clock the test moves, started `idle` seconds (on the store's clock)
/// after the attach.
async fn watching_a_station(
    edge: &Arc<TestEdge>,
    idle: u32,
) -> (Daemon<TestEdge>, Passing, Arc<crate::Liveness>) {
    a_station_attached(edge).await;
    edge.advance(idle);
    let clock = Passing::default();
    let liveness = Arc::new(crate::Liveness::new(Arc::new(clock.clone())));
    let mut daemon = Daemon::new(Ports {
        folds: Folds {
            stations: edge.stations(),
            ..Folds::default()
        },
        ..ports(edge, Vec::new(), Plans::default(), Box::new(|_| {}))
    })
    .clocked(Arc::new(clock.clone()))
    .dated(Arc::new(StoreClock(Arc::clone(edge))))
    .keeping_liveness(Arc::clone(&liveness));
    // The first sight of the attachment: its time starts here.
    daemon.tick(&edge.store, edge.catalog(), false).await;
    (daemon, clock, liveness)
}

/// A station that renews to the daemon never lapses, however many times its time passes: the
/// rounds record nothing on its stream.
#[tokio::test]
async fn a_station_that_renews_never_lapses() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, liveness) = watching_a_station(&edge, 0).await;
    let before = station_events(&edge).await.len();
    for _ in 0..20 {
        *clock.0.lock().unwrap() += run_ports::renew_every(STATION_TTL);
        edge.advance(run_ports::renew_every(STATION_TTL).as_secs() as u32);
        liveness.renewed(SITE, &station_holder(1));
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert_eq!(station_events(&edge).await.len(), before);
    assert_eq!(station_lapses(&edge).await, 0);
}

/// A station that stops renewing lapses once its time has passed, not before, and exactly once
/// however many rounds follow: the lapse and its credential's revocation are the only events,
/// and the site is no longer live.
#[tokio::test]
async fn a_station_that_stops_renewing_lapses_exactly_once() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, _) = watching_a_station(&edge, 0).await;
    let before = station_events(&edge).await.len();
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(STATION_TTL));
    edge.advance(STATION_TTL);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(station_lapses(&edge).await, 0, "not before its time");
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(1);
    edge.advance(1);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(station_lapses(&edge).await, 1, "once its time has passed");
    for _ in 0..5 {
        *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(STATION_TTL));
        edge.advance(STATION_TTL);
        daemon.tick(&edge.store, edge.catalog(), false).await;
    }
    assert_eq!(station_lapses(&edge).await, 1, "exactly once");
    assert_eq!(
        station_events(&edge).await.len(),
        before + 2,
        "the lapse and the revocation"
    );
    assert!(!edge.stations().index().evidence(SITE).live);
}

/// A restarted daemon gives a holder it has not heard from a full time from its own start: a
/// lapse its liveness finds, stamped on the store's clock before the daemon's start plus the
/// attachment's time, records nothing, though the attachment itself expired long before.
#[tokio::test]
async fn a_lapse_before_the_daemons_start_plus_the_stations_time_records_nothing() {
    let edge = Arc::new(TestEdge::new());
    let (mut daemon, clock, _) = watching_a_station(&edge, 100).await;
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(STATION_TTL) + 1);
    edge.advance(10);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(
        station_lapses(&edge).await,
        0,
        "before the daemon's start plus its time"
    );
    edge.advance(STATION_TTL);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(station_lapses(&edge).await, 1);
}

/// A daemon with no station liveness judges no attachment: a silent holder is left as it is.
#[tokio::test]
async fn a_daemon_with_no_station_liveness_lapses_nothing() {
    let edge = Arc::new(TestEdge::new());
    a_station_attached(&edge).await;
    let clock = Passing::default();
    let mut daemon = Daemon::new(Ports {
        folds: Folds {
            stations: edge.stations(),
            ..Folds::default()
        },
        ..ports(&edge, Vec::new(), Plans::default(), Box::new(|_| {}))
    })
    .clocked(Arc::new(clock.clone()))
    .dated(Arc::new(StoreClock(Arc::clone(&edge))));
    *clock.0.lock().unwrap() += std::time::Duration::from_secs(1_000);
    edge.advance(1_000);
    daemon.tick(&edge.store, edge.catalog(), false).await;
    assert_eq!(station_lapses(&edge).await, 0);
}

/// A frontend's lease and a station's attachment are judged apart by the one `keeping_liveness`:
/// the frontend that renews keeps its run while the silent station lapses, and the lapse of one
/// kind forgets nothing of the other.
#[tokio::test]
async fn a_station_and_a_frontend_are_judged_apart() {
    {
        let edge = Arc::new(TestEdge::new());
        a_run(&edge, true).await;
        a_station_attached(&edge).await;
        let folds = Folds {
            stations: edge.stations(),
            ..Folds::default()
        };
        let clock = Passing::default();
        let liveness = Arc::new(crate::Liveness::new(Arc::new(clock.clone())));
        let mut daemon = Daemon::new(Ports {
            folds: folds.clone(),
            ..ports(&edge, Vec::new(), Plans::default(), Box::new(|_| {}))
        })
        .clocked(Arc::new(clock.clone()))
        .dated(Arc::new(StoreClock(Arc::clone(&edge))))
        .keeping_liveness(Arc::clone(&liveness));
        folded_by_the_kernel(&folds.launches, &edge, session_cover(CHILD)).await;
        folded_by_the_kernel(&folds.launches, &edge, run_cover()).await;
        daemon.tick(&edge.store, edge.catalog(), false).await;
        // The station's renewals reach the station liveness, which the daemon keeps beside the
        // frontends': renew the frontend alone.
        for _ in 0..3 {
            *clock.0.lock().unwrap() += std::time::Duration::from_secs(20);
            edge.advance(20);
            liveness.renewed(&run_text(), FRONTEND);
            daemon.tick(&edge.store, edge.catalog(), false).await;
        }
        assert!(
            run_ends(&edge).await.is_empty(),
            "the renewing frontend's run stands"
        );
        assert_eq!(
            station_lapses(&edge).await,
            1,
            "the station nobody renewed lapsed"
        );
    }
}

// ------------------------------------------------ the holder's open stream

/// A daemon over the `CHILD` run held by `holder`, as [`watching_a_frontend`]'s is.
async fn watching_a_holder(
    edge: &Arc<TestEdge>,
    holder: &str,
) -> (Daemon<TestEdge>, Passing, Arc<crate::Liveness>) {
    a_run(edge, true).await;
    take_lease(edge, CHILD, holder).await;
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
    folded_by_the_kernel(&folds.launches, edge, session_cover(CHILD)).await;
    folded_by_the_kernel(&folds.launches, edge, run_cover()).await;
    daemon.tick(&edge.store, edge.catalog(), false).await;
    (daemon, clock, liveness)
}

/// The holder, and its lease's holder string, of each kind of holder a stream keeps live: a terminal frontend's `WatchRun` and a runner's `Attach`.
fn stream_holders() -> [String; 2] {
    [FRONTEND.to_string(), crate::runner_holder(&run_text())]
}

/// A holder that keeps its stream open is alive however long that is, with nothing renewed: well past the lease's time and the old renewal interval, its lease does not lapse.
#[tokio::test]
async fn a_holder_with_its_stream_open_keeps_its_lease_with_no_renewal() {
    for holder in stream_holders() {
        let edge = Arc::new(TestEdge::new());
        let (mut daemon, clock, liveness) = watching_a_holder(&edge, &holder).await;
        let _stream = liveness.holding(&run_text(), &holder);
        for _ in 0..20 {
            *clock.0.lock().unwrap() += run_ports::renew_every(LEASE_SECONDS) * 3;
            edge.advance(LEASE_SECONDS);
            daemon.tick(&edge.store, edge.catalog(), false).await;
        }
        assert!(run_ends(&edge).await.is_empty(), "{holder}");
    }
}

/// A holder whose stream has ended has its lease lapse once the lease's time has passed from the end: not before, and not measured from when it was opened.
#[tokio::test]
async fn a_holder_whose_stream_ends_has_its_lease_lapse_after_its_time() {
    for holder in stream_holders() {
        let edge = Arc::new(TestEdge::new());
        let (mut daemon, clock, liveness) = watching_a_holder(&edge, &holder).await;
        let stream = liveness.holding(&run_text(), &holder);
        // The stream is open for a long while, so the time since the holder
        // was first seen is far past the lease's.
        for _ in 0..4 {
            *clock.0.lock().unwrap() +=
                std::time::Duration::from_secs(u64::from(LEASE_SECONDS) * 2);
            edge.advance(LEASE_SECONDS * 2);
            daemon.tick(&edge.store, edge.catalog(), false).await;
        }
        assert!(run_ends(&edge).await.is_empty(), "{holder}: open");
        // Some time passes with the stream still open and no round judging it:
        // the lease's time is measured from the end, not from the last round.
        *clock.0.lock().unwrap() += std::time::Duration::from_secs(20);
        edge.advance(20);
        drop(stream);
        *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS));
        edge.advance(LEASE_SECONDS);
        daemon.tick(&edge.store, edge.catalog(), false).await;
        assert!(
            run_ends(&edge).await.is_empty(),
            "{holder}: not before the lease's time has passed from the end"
        );
        *clock.0.lock().unwrap() += std::time::Duration::from_secs(1);
        edge.advance(1);
        daemon.tick(&edge.store, edge.catalog(), false).await;
        assert_eq!(
            run_ends(&edge).await,
            [runs::EndCause::RunnerLoss],
            "{holder}"
        );
    }
}

/// A stream that is opened again within the lease's time keeps the lease: a break the holder mends is no lapse.
#[tokio::test]
async fn a_stream_opened_again_within_the_lease_time_keeps_the_lease() {
    for holder in stream_holders() {
        let edge = Arc::new(TestEdge::new());
        let (mut daemon, clock, liveness) = watching_a_holder(&edge, &holder).await;
        drop(liveness.holding(&run_text(), &holder));
        *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS) - 1);
        edge.advance(LEASE_SECONDS - 1);
        let _again = liveness.holding(&run_text(), &holder);
        for _ in 0..5 {
            *clock.0.lock().unwrap() += std::time::Duration::from_secs(u64::from(LEASE_SECONDS));
            edge.advance(LEASE_SECONDS);
            daemon.tick(&edge.store, edge.catalog(), false).await;
        }
        assert!(run_ends(&edge).await.is_empty(), "{holder}");
    }
}
