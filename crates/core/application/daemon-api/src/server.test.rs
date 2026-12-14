//! The daemon's API use cases over the real projects and sessions
//! aggregates, an in-memory store, and the session index caught up from it
//! (the daemon keeps it warm in its kernel; here the test catches it up).

use std::sync::{Arc, Mutex};

use angzarr_embedded::testing::{MemoryStore, Samples};
use angzarr_embedded::v1::{CommandBook, Cover, EventBook, EventPage};
use angzarr_embedded::{
    Answered, Failure, Handled, Kernel, OnRetryable, Registry, Rejected, Sampled, StoreError,
    StreamRef, Timestamp,
};
use daemon_proto::v1;
use prost::Message;
use run_ports::{Edge, Unserved};
use session_index::{SessionIndex, SessionIndexes, State};
use sessions::{MintSession, Origin};

use super::{About, Api, Calls, DaemonLog, Harps, Hosting, Parts, SessionStates};
pub(crate) use crate::destroy::tests::FakePlaces;
use crate::{ApiError, ApiRefusal};

pub(crate) const PROJECT: &str = "calm-quiet-heron";
pub(crate) const ROOT: &str = "/work/calm";
const COMMON: &str = "/work/calm/.git";
pub(crate) const COMMIT: &str = "1111111111111111111111111111111111111111";

/// The kernel over an in-memory store, with the projects and sessions
/// aggregates.
pub(crate) struct World {
    pub(crate) registry: Registry,
    pub(crate) store: MemoryStore,
    samples: Mutex<Samples>,
    /// The library trees as last observed, projected inline (step 10a U2).
    pub(crate) checkouts: library_checkout::LibraryCheckouts,
    /// The pending launches, projected inline as the daemon's kernel does.
    pub(crate) launches: pending_launches::PendingLaunches,
}

impl World {
    /// The kernel with `board` and the pending launches folded inline.
    fn new(board: daemon_board::Boards) -> Arc<World> {
        World::watching((None, None), Some(board))
    }

    /// The kernel with `index` registered as an inline projector, as the
    /// daemon's kernel registers it: it is folded in the call that commits a
    /// book, before the call is answered.
    pub(crate) fn folding(index: Option<SessionIndexes>) -> Arc<World> {
        World::watching((index, None), None)
    }

    /// The kernel with the read models given registered inline, as the daemon's
    /// is: `models` are the session index and the pending messages.
    fn watching(
        models: (
            Option<SessionIndexes>,
            Option<pending_messages::PendingMessages>,
        ),
        board: Option<daemon_board::Boards>,
    ) -> Arc<World> {
        let (index, pending) = models;
        let mut registry = Registry::new();
        let once = "each aggregate registers once";
        sessions::register_session(&mut registry, sessions::SessionAggregate::default).expect(once);
        registry
            .upcast_with(sessions::SESSION_DOMAIN, sessions::session_upcaster())
            .expect(once);
        projects::register_project(&mut registry, projects::ProjectAggregate::default).expect(once);
        projects::register_project_name(&mut registry, projects::ProjectNameAggregate::default)
            .expect(once);
        sessions::register_name_claim(&mut registry, sessions::NameClaimAggregate::default)
            .expect(once);
        runs::register_run(&mut registry, runs::RunAggregate::default).expect(once);
        distill_runs::register_distill_run(
            &mut registry,
            distill_runs::DistillRunAggregate::default,
        )
        .expect(once);
        trust::register_trust(&mut registry, trust::TrustAggregate::default).expect(once);
        user_settings::register_user_settings(
            &mut registry,
            user_settings::SettingsAggregate::default,
        )
        .expect(once);
        approvals::register_approval_name(&mut registry, approvals::ApprovalNameAggregate::default)
            .expect(once);
        library_tree::register_library(&mut registry, library_tree::LibraryAggregate::default)
            .expect(once);
        registry
            .upcast_with(
                library_tree::LIBRARY_DOMAIN,
                library_tree::library_upcaster(),
            )
            .expect(once);
        // interim: projector descriptor built in Rust until the R9 projector declaration is settled
        fn described<H: angzarr_embedded::ProjectorHandler + 'static>(
            registry: &mut Registry,
            handler: H,
            sources: &[&str],
        ) {
            let descriptor = held_projection::descriptor(handler.name(), sources);
            registry
                .described_projector(descriptor, handler)
                .expect("each projector registers once");
        }
        let checkouts = library_checkout::LibraryCheckouts::default();
        registry
            .described_projector(library_checkout::descriptor(&checkouts), checkouts.clone())
            .expect(once);
        if let Some(index) = index {
            described(&mut registry, index, &session_index::SOURCES);
        }
        if let Some(pending) = pending {
            described(&mut registry, pending, &pending_messages::SOURCES);
        }
        let launches = pending_launches::PendingLaunches::default();
        registry
            .described_projector(pending_launches::descriptor(&launches), launches.clone())
            .expect(once);
        if let Some(board) = board {
            described(&mut registry, board, &daemon_board::SOURCES);
        }
        Arc::new(World {
            registry,
            store: MemoryStore::default(),
            samples: Mutex::new(Samples::starting_at(1_000)),
            checkouts,
            launches,
        })
    }
}

impl angzarr_embedded::angzarr_ports::CommitNotify for World {
    fn next_commit(&self) -> angzarr_embedded::angzarr_ports::CommitWait {
        self.store.next_commit()
    }
}

/// A failure that cannot be a refusal, as one that may.
fn widen(failure: Failure<std::convert::Infallible>) -> Failure<Rejected> {
    match failure {
        Failure::Rejected(never) => match never {},
        Failure::Downstream {
            path,
            error,
            dead_letters,
        } => Failure::Downstream {
            path,
            error,
            dead_letters,
        },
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

impl Edge for World {
    async fn serve(&self, book: CommandBook, _: run_ports::Arrival) -> Result<Answered, Unserved> {
        self.handle(book).await.map_err(Unserved::Failed)
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn handle(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        let sampled: Sampled = self.samples.lock().unwrap().next_sample();
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let cover = book.cover.clone();
        let handled = match kernel.handle_any(&self.store, book, &sampled).await {
            Ok(angzarr_embedded::Answer::Accepted(handled)) => handled,
            Ok(angzarr_embedded::Answer::Refused(rejected)) => {
                return Err(Failure::Rejected(rejected))
            }
            Err(failure) => return Err(widen(failure)),
        };
        Ok(answered(handled, cover))
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn record(
        &self,
        book: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<Answered, Failure<Rejected>> {
        let sampled: Sampled = self.samples.lock().unwrap().next_sample();
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let cover = book.cover.clone();
        let handled = kernel
            .record_any(&self.store, book, &sampled)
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

/// The destroy's purge, announced through the world's kernel as the daemon's
/// is: the tombstone reaches the projectors registered on the stream.
impl sessions_application::Announcing for World {
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn purge(
        &self,
        stream: StreamRef<'_>,
        expected: u64,
    ) -> Result<u64, Failure<std::convert::Infallible>> {
        let sampled: Sampled = self.samples.lock().unwrap().next_sample();
        Kernel::new(&self.registry)
            .purge(&self.store, stream, expected, &sampled)
            .await
    }
}

/// The loop's side, as a test sets it.
#[derive(Default)]
pub(crate) struct Loop {
    hosted: Mutex<Vec<v1::HostedRun>>,
    stopped: Mutex<Vec<bool>>,
    /// How many times it was asked to drain.
    drained: Mutex<u32>,
    /// The timeouts each drain was asked with, in order.
    within: Mutex<Vec<Option<std::time::Duration>>>,
    /// Why its start-up catch-up failed, while it stands (OD-52).
    start_up: Mutex<Option<String>>,
    /// The streams a projector is behind on.
    pub(crate) behind: Mutex<Vec<held_projection::Behind>>,
    /// The daemon's home's ctxloom directory, once a test removed it.
    pub(crate) home_gone: Mutex<Option<String>>,
    /// The locks a status read finds held, while a test holds them.
    pub(crate) busy: Mutex<Vec<&'static str>>,
    /// Whether the daemon is still starting up, as a test sets it.
    pub(crate) starting: Mutex<bool>,
}

impl Hosting for Loop {
    fn glance(&self) -> crate::Glance {
        let mut glance = crate::Glance::of(self);
        let busy = self.busy.lock().unwrap().clone();
        if !busy.is_empty() {
            glance.hosted.clear();
            glance.busy = busy;
        }
        glance
    }

    fn endpoint(&self) -> String {
        "https://127.0.0.1:5000".to_string()
    }

    fn hosted(&self) -> Vec<v1::HostedRun> {
        self.hosted.lock().unwrap().clone()
    }

    fn idle_seconds(&self) -> u64 {
        42
    }

    fn stop(&self, end_hosted: bool) {
        self.stopped.lock().unwrap().push(end_hosted);
    }

    fn drain(&self, within: Option<std::time::Duration>) {
        *self.drained.lock().unwrap() += 1;
        self.within.lock().unwrap().push(within);
    }

    fn draining(&self) -> bool {
        *self.drained.lock().unwrap() > 0
    }

    fn phase(&self) -> v1::daemon::Phase {
        if *self.starting.lock().unwrap() {
            return v1::daemon::Phase::Starting;
        }
        match self.draining() {
            true => v1::daemon::Phase::Draining,
            false => v1::daemon::Phase::Serving,
        }
    }

    fn hand_over_seconds(&self) -> u64 {
        300
    }

    fn start_up_failed(&self) -> Option<String> {
        self.start_up.lock().unwrap().clone()
    }

    fn projections_behind(&self) -> Vec<held_projection::Behind> {
        self.behind.lock().unwrap().clone()
    }

    fn home_gone(&self) -> Option<String> {
        self.home_gone.lock().unwrap().clone()
    }

    fn rounds(&self) -> u32 {
        17
    }
}

/// Every session reads live but `ended-*` ones, unless a test set its
/// lock's state.
#[derive(Default)]
pub(crate) struct Locks(
    pub(crate) Mutex<std::collections::BTreeMap<String, State>>,
    /// The projects each state was asked of, in order.
    pub(crate) Mutex<Vec<String>>,
    /// A session index a test has each probe look at: whether its lock is
    /// free while the lock's state is read (a probe is I/O in the daemon).
    pub(crate) Mutex<Option<session_index::SessionIndexes>>,
    /// What each probe found: the index's lock free (true) or held.
    pub(crate) Mutex<Vec<bool>>,
);

impl SessionStates for Locks {
    fn lock(&self, project_id: &str, harp: &str) -> String {
        format!("/home/u/.ctxloom/projects/{project_id}/locks/{harp}.lock")
    }

    fn state(&self, project_id: &str, harp: &str) -> State {
        self.1.lock().unwrap().push(project_id.to_string());
        if let Some(index) = &*self.2.lock().unwrap() {
            self.3.lock().unwrap().push(index.try_index().is_some());
        }
        if let Some(state) = self.0.lock().unwrap().get(harp) {
            return *state;
        }
        match harp.starts_with("ended") {
            true => State::Ended,
            false => State::Live,
        }
    }
}

/// The harps a test offers, in order.
struct Offered(Vec<&'static str>);

impl Harps for Offered {
    fn fresh(&self) -> Vec<String> {
        self.0.iter().map(|h| h.to_string()).collect()
    }
}

pub(crate) struct Fixture {
    pub(crate) world: Arc<World>,
    pub(crate) index: SessionIndexes,
    pub(crate) board: daemon_board::Boards,
    pub(crate) hosting: Arc<Loop>,
    pub(crate) places: Arc<FakePlaces>,
    pub(crate) locks: Arc<Locks>,
    /// The pending messages the API reads, caught up only by
    /// [`Fixture::catch_up_pending`] (a round's, in the daemon).
    pub(crate) pending: pending_messages::PendingMessages,
    /// The sessions' timelines the watches' logs read, caught up with the
    /// index.
    pub(crate) timelines: session_timeline::SessionTimelines,
    pub(crate) api: Api<World>,
}

pub(crate) fn fixture(harps: Vec<&'static str>) -> Fixture {
    fixture_over(harps, false)
}

/// A fixture whose kernel folds the session index and the pending messages
/// inline, as the daemon's does, so what a destroy's purge announces reaches
/// them.
pub(crate) fn fixture_folding(harps: Vec<&'static str>) -> Fixture {
    fixture_over(harps, true)
}

fn fixture_over(harps: Vec<&'static str>, inline: bool) -> Fixture {
    let board = daemon_board::Boards::default();
    let index = SessionIndexes::default();
    let pending = pending_messages::PendingMessages::default();
    let world = match inline {
        true => World::watching(
            (Some(index.clone()), Some(pending.clone())),
            Some(board.clone()),
        ),
        false => World::new(board.clone()),
    };
    let hosting = Arc::new(Loop::default());
    let places = Arc::new(FakePlaces::default());
    let locks = Arc::new(Locks::default());
    let timelines = session_timeline::SessionTimelines::default();
    let api = Api::new(Parts {
        edge: Arc::clone(&world),
        index: index.clone(),
        pending: pending.clone(),
        board: board.clone(),
        commits: Arc::clone(&world) as Arc<dyn angzarr_embedded::angzarr_ports::CommitNotify>,
        hosting: Arc::clone(&hosting) as Arc<dyn Hosting>,
        states: Arc::clone(&locks) as Arc<dyn SessionStates>,
        harps: Arc::new(Offered(harps)),
        about: About {
            pid: 4242,
            version: "0.1.0+abc".to_string(),
            start_time: Timestamp {
                seconds: 7,
                nanos: 0,
            },
            idle_limit_seconds: 600,
        },
        broker: None,
    })
    .destroying(
        Arc::new(Arc::clone(&places)) as Arc<dyn crate::Places>,
        Arc::clone(&world) as Arc<dyn crate::Purges>,
    )
    .timelining(timelines.clone());
    Fixture {
        world,
        index,
        board,
        hosting,
        places,
        locks,
        pending,
        timelines,
        api,
    }
}

/// A fixture where the project `id`, once resolved, is named `harp`, apart
/// from its id, as a project named before one project, one id was: another
/// project (its id no harp) already holds `id` as its name.
pub(crate) async fn named_apart(id: &'static str, harp: &'static str) -> Fixture {
    let f = fixture(vec![id, harp]);
    f.api
        .resolve_project(v1::ResolveProjectRequest {
            project_id: format!("squatter:{id}"),
            ..resolve(COMMIT, "")
        })
        .await
        .unwrap();
    f
}

impl Fixture {
    /// The index caught up with what the store holds (the kernel does this
    /// inline in the daemon).
    pub(crate) async fn catch_up(&self) {
        let mut caught = SessionIndex::caught_up(self.index.clone());
        caught
            .step(&self.world.store, self.world.registry.catalog())
            .await
            .unwrap();
        let mut board = daemon_board::caught_up(self.board.clone());
        board
            .step(&self.world.store, self.world.registry.catalog())
            .await
            .unwrap();
        self.catch_up_timelines().await;
    }

    /// The timelines alone caught up with what the store holds.
    pub(crate) async fn catch_up_timelines(&self) {
        let mut timelines = session_timeline::caught_up(self.timelines.clone());
        timelines
            .step(&self.world.store, self.world.registry.catalog())
            .await
            .unwrap();
    }

    /// The pending messages caught up with what the store holds: a round.
    pub(crate) async fn catch_up_pending(&self) {
        let mut caught = pending_messages::caught_up(self.pending.clone());
        caught
            .step(&self.world.store, self.world.registry.catalog())
            .await
            .unwrap();
    }

    /// The daemon started again over the same store: a fresh API, its
    /// index caught up from what the store holds, remembering nothing.
    pub(crate) async fn restarted(&self) -> Api<World> {
        let index = SessionIndexes::default();
        let mut caught = SessionIndex::caught_up(index.clone());
        caught
            .step(&self.world.store, self.world.registry.catalog())
            .await
            .unwrap();
        Api::new(Parts {
            edge: Arc::clone(&self.world),
            index,
            pending: pending_messages::PendingMessages::default(),
            board: daemon_board::Boards::default(),
            commits: Arc::clone(&self.world)
                as Arc<dyn angzarr_embedded::angzarr_ports::CommitNotify>,
            hosting: Arc::clone(&self.hosting) as Arc<dyn Hosting>,
            states: Arc::clone(&self.locks) as Arc<dyn SessionStates>,
            harps: Arc::new(Offered(Vec::new())),
            about: About::default(),
            broker: None,
        })
        .destroying(
            Arc::new(Arc::clone(&self.places)) as Arc<dyn crate::Places>,
            Arc::clone(&self.world) as Arc<dyn crate::Purges>,
        )
    }

    /// An API over this fixture's own models whose daemon is linked to a
    /// broker as `links` say.
    pub(crate) fn linked(&self, links: Arc<dyn crate::BrokerLinks>) -> Api<World> {
        Api::new(Parts {
            edge: Arc::clone(&self.world),
            index: self.index.clone(),
            pending: self.pending.clone(),
            board: self.board.clone(),
            commits: Arc::clone(&self.world)
                as Arc<dyn angzarr_embedded::angzarr_ports::CommitNotify>,
            hosting: Arc::clone(&self.hosting) as Arc<dyn Hosting>,
            states: Arc::clone(&self.locks) as Arc<dyn SessionStates>,
            harps: Arc::new(Offered(Vec::new())),
            about: About::default(),
            broker: Some(links),
        })
    }

    /// An API over this fixture's own models, its library reads answered
    /// through `libraries`.
    pub(crate) fn reading(&self, libraries: Arc<dyn crate::Libraries>) -> Api<World> {
        Api::new(Parts {
            edge: Arc::clone(&self.world),
            index: self.index.clone(),
            pending: self.pending.clone(),
            board: self.board.clone(),
            commits: Arc::clone(&self.world)
                as Arc<dyn angzarr_embedded::angzarr_ports::CommitNotify>,
            hosting: Arc::clone(&self.hosting) as Arc<dyn Hosting>,
            states: Arc::clone(&self.locks) as Arc<dyn SessionStates>,
            harps: Arc::new(Offered(Vec::new())),
            about: About::default(),
            broker: None,
        })
        .timelining(self.timelines.clone())
        .reading(libraries)
    }

    /// The run stream of the session `harp`'s first run, which is enqueued
    /// here when it is not yet: what its hooks observe is the run's.
    pub(crate) async fn first_run(&self, harp: &str) -> Cover {
        let name =
            sessions::SessionName::parse(&format!("projects/calm-quiet-heron/sessions/{harp}"))
                .unwrap();
        let cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(&name.uid(), 1)),
            edition: None,
        };
        let enqueue = runs::EnqueueRun {
            face: None,
            session: name.uid(),
            incarnation: 1,
            mode: runs::RunMode::Interactive,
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
            grant: None,
            untrusted_settings: Vec::new(),
            spec: None,
            session_runtime: String::new(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            location: None,
        };
        // A second call finds it enqueued, and refused: no matter.
        use angzarr_embedded::CommandBookExt as _;
        let _ = self
            .world
            .handle(angzarr_embedded::v1::CommandBook::command_of(
                cover.clone(),
                &runs::RunCommand::from(enqueue),
            ))
            .await;
        cover
    }

    /// The session `harp` is told its first prompt, as its hooks tell it.
    pub(crate) async fn prompt(&self, harp: &str) {
        let cover = self.first_run(harp).await;
        let prompt = runs::RecordPromptSubmitted {
            prompt_id: "p1".to_string(),
            prompt: "fix the build".to_string(),
            ..Default::default()
        };
        let book = sessions::fact_book(cover, &prompt, &format!("prompt:{harp}"));
        self.world.record(book).await.unwrap();
    }

    /// Mint the session `harp` of the project.
    pub(crate) async fn mint(&self, harp: &str) {
        self.mint_as(harp, Origin::Session).await;
    }

    /// `harp` minted as `origin`'s.
    pub(crate) async fn mint_as(&self, harp: &str, origin: Origin) {
        self.mint_on(harp, origin, "claude-code").await;
    }

    /// `harp` minted as `origin`'s, on `engine`.
    pub(crate) async fn mint_on(&self, harp: &str, origin: Origin, engine: &str) {
        let name = format!("projects/calm-quiet-heron/sessions/{harp}");
        let root = sessions::SessionName::parse(&name).unwrap().root();
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(root),
            edition: None,
        };
        let mint = MintSession {
            harp: harp.to_string(),
            project_id: PROJECT.to_string(),
            project_dir: ROOT.to_string(),
            output_dir: format!("{ROOT}/ctxloom/{harp}"),
            engine: engine.to_string(),
            origin,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        };
        let book = sessions::keyed_book(cover, &mint, &format!("mint:{harp}"));
        self.world.handle(book).await.unwrap();
    }

    /// The session `harp`'s run records a loadout naming `agent`.
    pub(crate) async fn loadout(&self, harp: &str, agent: &str) {
        self.loaded(
            harp,
            runs::Loadout {
                agent: agent.to_string(),
                ..Default::default()
            },
        )
        .await;
    }

    /// The session `harp`'s first run, enqueued when it was not, records
    /// `loadout`.
    pub(crate) async fn loaded(&self, harp: &str, loadout: runs::Loadout) {
        let name =
            sessions::SessionName::parse(&format!("projects/calm-quiet-heron/sessions/{harp}"))
                .unwrap();
        use angzarr_embedded::CommandBookExt as _;
        let session = name.uid();
        let enqueue = runs::EnqueueRun {
            face: None,
            session: session.clone(),
            incarnation: 1,
            mode: runs::RunMode::Structured,
            prompt_given: true,
            engine: "claude-code".to_string(),
            drivable_engines: vec!["claude-code".to_string()],
            credential: runs::CredentialEvidence::default(),
            fatal_findings: 0,
            fatal: Vec::new(),
            untrusted_settings: Vec::new(),
            grant: None,
            spec: None,
            session_runtime: String::new(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            location: None,
        };
        let run_cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(&session, 1)),
            edition: None,
        };
        // A second loadout of the session finds the run enqueued already.
        let _ = self
            .world
            .handle(angzarr_embedded::v1::CommandBook::command_of(
                run_cover,
                &runs::RunCommand::from(enqueue),
            ))
            .await;
        self.world
            .record(runs::loadout_book(&session, 1, 0, loadout))
            .await
            .unwrap();
    }

    /// The session `harp` is closed: a line of its timeline.
    pub(crate) async fn close(&self, harp: &str) {
        let name = format!("projects/calm-quiet-heron/sessions/{harp}");
        let root = sessions::SessionName::parse(&name).unwrap().root();
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(root),
            edition: None,
        };
        let closed = sessions::CloseSession {
            cause: "done".to_string(),
            requester: None,
        };
        let book = sessions::keyed_book(cover, &closed, &format!("closed:{harp}"));
        self.world.handle(book).await.unwrap();
    }

    /// The session `child` minted under the session `owner`, with a turn in
    /// flight on its run, and `text` sent by it to `owner` as the wake `id`.
    pub(crate) async fn report_while_working(
        &self,
        owner: &str,
        child: &str,
        id: &str,
        text: &str,
    ) {
        use angzarr_embedded::CommandBookExt as _;
        let name = |harp: &str| format!("projects/calm-quiet-heron/sessions/{harp}");
        let child_uid = sessions::SessionName::parse(&name(child)).unwrap().uid();
        let cover = |harp: &str| Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(sessions::SessionName::parse(&name(harp)).unwrap().root()),
            edition: None,
        };
        let mint = MintSession {
            harp: child.to_string(),
            project_id: PROJECT.to_string(),
            project_dir: ROOT.to_string(),
            output_dir: format!("{ROOT}/ctxloom/{child}"),
            engine: "claude-code".to_string(),
            origin: Origin::Session,
            started_at: None,
            depth: 1,
            owner: Some(sessions::SessionRef {
                project_id: PROJECT.to_string(),
                session: sessions::SessionName::parse(&name(owner)).unwrap().uid(),
            }),
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        };
        let book = sessions::keyed_book(cover(child), &mint, &format!("mint:{child}"));
        self.world.handle(book).await.unwrap();
        let run_cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(&child_uid, 1)),
            edition: None,
        };
        let enqueue = runs::EnqueueRun {
            face: None,
            session: child_uid.clone(),
            incarnation: 1,
            mode: runs::RunMode::Structured,
            prompt_given: true,
            engine: "claude-code".to_string(),
            drivable_engines: vec!["claude-code".to_string()],
            credential: runs::CredentialEvidence::default(),
            fatal_findings: 0,
            fatal: Vec::new(),
            untrusted_settings: Vec::new(),
            grant: None,
            spec: None,
            session_runtime: String::new(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            location: None,
        };
        let queue = runs::QueueTurn {
            session: String::new(),
            prompt_ref: String::new(),
            resume: false,
            message_ids: Vec::new(),
            delivery: runs::TurnDelivery::Wake,
            requester: None,
        };
        for command in [
            runs::RunCommand::from(enqueue),
            runs::RunCommand::from(queue),
        ] {
            self.world
                .handle(CommandBook::command_of(run_cover.clone(), &command))
                .await
                .unwrap();
        }
        let send = sessions::SendMessage {
            message_id: id.to_string(),
            delivery: sessions::Delivery::Wake,
            text: text.to_string(),
            requester: Some(sessions::SessionRef {
                project_id: PROJECT.to_string(),
                session: child_uid,
            }),
            in_reply_to: None,
            record_unwakeable: false,
            sender_turn: None,
            notice_of: None,
        };
        let book = sessions::keyed_book(cover(owner), &send, &format!("send:{id}"));
        self.world.handle(book).await.unwrap();
    }

    /// The session `harp`'s first incarnation ended, so none is open.
    pub(crate) async fn end_incarnation(&self, harp: &str) {
        let name = format!("projects/calm-quiet-heron/sessions/{harp}");
        let root = sessions::SessionName::parse(&name).unwrap().root();
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(root),
            edition: None,
        };
        use angzarr_embedded::markup::DomainMessage;
        use angzarr_embedded::v1::FactOrigin;
        let ended = sessions::RecordIncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
            unfinished: Vec::new(),
            unfinished_messages: Vec::new(),
        };
        let book = angzarr_embedded::v1::ReferenceBook {
            cover: Some(cover),
            page: Some(angzarr_embedded::v1::FactPage {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&ended.to_wire()).expect("a fact encodes"),
                ),
                provenance: Some(angzarr_embedded::v1::fact_page::Provenance::External(
                    FactOrigin {
                        external_id: format!("incarnation-ended:{harp}:1"),
                        description: String::new(),
                    },
                )),
                ..Default::default()
            }),
        };
        self.world.record(book).await.unwrap();
    }

    /// The session `harp`'s last run ended: its record's end stamp.
    pub(crate) async fn end(&self, harp: &str) {
        let name = format!("projects/calm-quiet-heron/sessions/{harp}");
        let root = sessions::SessionName::parse(&name).unwrap().root();
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(root),
            edition: None,
        };
        let ended = sessions::RecordEnd {
            at: angzarr_embedded::Timestamp {
                seconds: 1_000,
                nanos: 0,
            },
        };
        let book = sessions::keyed_book(cover, &ended, &format!("ended:{harp}"));
        self.world.handle(book).await.unwrap();
    }
}

pub(crate) fn resolve(commit: &str, name: &str) -> v1::ResolveProjectRequest {
    v1::ResolveProjectRequest {
        name: name.to_string(),
        caller: Some(v1::Caller {
            cwd: ROOT.to_string(),
            env: None,
            ..v1::Caller::default()
        }),
        project_id: PROJECT.to_string(),
        root: ROOT.to_string(),
        git_common_dir: COMMON.to_string(),
        root_commit: commit.to_string(),
    }
}

/// The typed refusal of an error, decoded as `T`, and its code.
/// The refusal's status and message, held to be of type `T`: a refusal of
/// another type fails the test, never decoded as `T` by accident.
pub(crate) fn refused<T: Message + Default + prost::Name>(
    result: Result<impl std::fmt::Debug, ApiError>,
) -> (i32, T) {
    match result {
        Err(ApiError::Refused(ApiRefusal { code, refusal })) => {
            assert_eq!(refusal.type_url, T::type_url(), "the refusal's type");
            (
                code,
                T::decode(refusal.value.as_ref()).expect("the refusal's bytes"),
            )
        }
        other => panic!("not refused: {other:?}"),
    }
}

/// GetDaemon: what the daemon says of itself, what it hosts, its idle time.
#[tokio::test]
async fn get_daemon_says_what_it_hosts_and_how_long_it_has_been_idle() {
    let f = fixture(vec![]);
    f.hosting.hosted.lock().unwrap().push(v1::HostedRun {
        session: "projects/calm-quiet-heron/sessions/brisk-copper-moth".to_string(),
        harp: "brisk-copper-moth".to_string(),
        run: String::new(),
        kind: v1::hosted_run::Kind::Child as i32,
    });
    let daemon = f.api.get_daemon().await.unwrap();
    assert_eq!(daemon.name, "daemon");
    assert_eq!(daemon.pid, 4242);
    assert_eq!(daemon.endpoint, "https://127.0.0.1:5000");
    assert_eq!(daemon.version, "0.1.0+abc");
    assert_eq!(daemon.start_time.map(|t| t.seconds), Some(7));
    assert_eq!(daemon.runs.len(), 1);
    assert_eq!(daemon.runs[0].harp, "brisk-copper-moth");
    assert_eq!((daemon.idle_seconds, daemon.idle_limit_seconds), (42, 600));
    // The rounds its loop has finished (step 10c U13, G5(b)).
    assert_eq!(daemon.rounds, 17);
    // A hosting that names no frontends says none.
    assert!(daemon.frontends.is_empty());
    // A client learns the packages the daemon admits.
    assert_eq!(daemon.accepts, daemon_api_contract::accepts());
    // The edge names the same release on every answer.
    assert_eq!(Calls::version(&f.api), daemon.version);
}

/// A status read never queues behind a lock the loop holds: with one held, it
/// answers at once with what it could read, and says which it left out.
#[tokio::test]
async fn get_daemon_answers_without_a_busy_lock_and_says_which_it_left_out() {
    let f = fixture(vec![]);
    f.hosting.hosted.lock().unwrap().push(v1::HostedRun {
        session: "projects/calm-quiet-heron/sessions/brisk-copper-moth".to_string(),
        harp: "brisk-copper-moth".to_string(),
        run: String::new(),
        kind: v1::hosted_run::Kind::Child as i32,
    });
    *f.hosting.busy.lock().unwrap() = vec!["board"];
    let daemon = f.api.get_daemon().await.unwrap();
    assert!(
        daemon.runs.is_empty(),
        "what the busy lock guards is left out"
    );
    assert_eq!(daemon.pid, 4242, "what needs no lock is answered");
    let marker = daemon
        .warnings
        .iter()
        .find(|w| w.code == "daemon-api-locks-busy")
        .unwrap_or_else(|| panic!("the busy marker: {:?}", daemon.warnings));
    assert_eq!(marker.args[0].value, "board");
    // The warnings every answer carries say it too.
    assert!(f
        .api
        .warnings()
        .iter()
        .any(|w| w.code == "daemon-api-locks-busy"));
}

/// With nothing busy there is no marker.
#[tokio::test]
async fn get_daemon_has_no_busy_marker_when_no_lock_is_held() {
    let f = fixture(vec![]);
    let daemon = f.api.get_daemon().await.unwrap();
    assert!(daemon
        .warnings
        .iter()
        .all(|w| w.code != "daemon-api-locks-busy"));
}

/// GetDaemon tells the daemon's lifecycle phase from its hosting, so a
/// starting daemon and a draining one are told apart (owner ruling
/// 2026-12-04: health NOT_SERVING plus a phase).
#[tokio::test]
async fn get_daemon_says_its_lifecycle_phase() {
    let f = fixture(vec![]);
    let phase = |daemon: v1::Daemon| v1::daemon::Phase::try_from(daemon.phase);
    assert_eq!(
        phase(f.api.get_daemon().await.unwrap()),
        Ok(v1::daemon::Phase::Serving)
    );
    f.hosting.drain(None);
    assert_eq!(
        phase(f.api.get_daemon().await.unwrap()),
        Ok(v1::daemon::Phase::Draining)
    );
}

/// OD-52: a daemon whose start-up catch-up failed says so in GetDaemon, as
/// the notice `daemon-api-start-up-incomplete` naming why; one whole says
/// nothing.
#[tokio::test]
async fn get_daemon_warns_while_its_start_up_catch_up_has_failed() {
    let f = fixture(vec![]);
    assert!(f.api.get_daemon().await.unwrap().warnings.is_empty());
    let why = "the board's catch-up: the store is locked".to_string();
    *f.hosting.start_up.lock().unwrap() = Some(why.clone());
    let daemon = f.api.get_daemon().await.unwrap();
    assert_eq!(daemon.warnings, [crate::StartUpIncomplete { why }.notice()]);
    assert_eq!(daemon.warnings[0].code, "daemon-api-start-up-incomplete");
    // Cleared once a later catch-up succeeded.
    *f.hosting.start_up.lock().unwrap() = None;
    assert!(f.api.get_daemon().await.unwrap().warnings.is_empty());
}

/// OD-55: what the edge attaches to every answer is the daemon's standing
/// warnings as GetDaemon says them: the start-up's and the hand-over's, in
/// that order, and none once neither stands.
#[tokio::test]
async fn the_calls_warnings_are_the_daemons_standing_ones() {
    let f = hosting_a_child();
    assert!(Calls::warnings(&f.api).is_empty());
    let why = "the board's catch-up: the store is locked".to_string();
    *f.hosting.start_up.lock().unwrap() = Some(why.clone());
    f.api.stop_daemon(drain_asked()).await.unwrap();
    let standing = Calls::warnings(&f.api);
    assert_eq!(standing, f.api.get_daemon().await.unwrap().warnings);
    let codes: Vec<&str> = standing.iter().map(|n| n.code.as_str()).collect();
    assert_eq!(
        codes,
        ["daemon-api-start-up-incomplete", "daemon-api-handing-over"]
    );
    *f.hosting.start_up.lock().unwrap() = None;
    f.hosting.hosted.lock().unwrap().clear();
    assert!(Calls::warnings(&f.api).is_empty());
}

/// A projector behind (a gap fill failed, no fold has passed it) is a standing
/// warning: GetDaemon says it, so does what the edge attaches to every other
/// answer, and both stop saying it once the projector has caught up.
#[tokio::test]
async fn a_projection_behind_is_a_standing_warning_until_it_catches_up() {
    let f = fixture(vec![]);
    assert!(Calls::warnings(&f.api).is_empty());
    let behind = held_projection::Behind {
        projector: "session-index",
        domain: "sessions".to_string(),
        root: "0123456789abcdef0123456789abcdef".to_string(),
        from: 3,
        to: 7,
        as_of: None,
    };
    *f.hosting.behind.lock().unwrap() = vec![behind.clone()];
    let expected = crate::ProjectionBehind::from(behind).notice();
    let daemon = f.api.get_daemon().await.unwrap();
    assert_eq!(daemon.warnings, std::slice::from_ref(&expected));
    assert_eq!(daemon.warnings[0].code, "daemon-api-projection-behind");
    assert_eq!(Calls::warnings(&f.api), [expected]);
    f.hosting.behind.lock().unwrap().clear();
    assert!(Calls::warnings(&f.api).is_empty());
    assert!(f.api.get_daemon().await.unwrap().warnings.is_empty());
}

/// A plain read of a session says when its stream last changed as the index
/// folded it, in the session's existing `state_change_time`; a listing and a
/// search say it for each session they list.
#[tokio::test]
async fn a_sessions_reads_say_when_its_stream_last_changed_as_folded() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.catch_up().await;
    let name = "projects/calm-quiet-heron/sessions/amber-swift-owl";
    let got = f
        .api
        .get_session(v1::GetSessionRequest {
            name: name.to_string(),
            detail: false,
        })
        .await
        .unwrap();
    let folded = f
        .index
        .last_recorded(&got.uid)
        .expect("the index folded it");
    assert_eq!(got.state_change_time, Some(folded.into()));
    let listed = f
        .api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(listed.sessions.len(), 1);
    assert_eq!(listed.sessions[0].state_change_time, got.state_change_time);
    let searched = f
        .api
        .search_sessions(v1::SearchSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            words: vec!["amber".to_string()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        searched.sessions[0].state_change_time,
        got.state_change_time
    );
}

/// The as-of notice is the edge's for a read of a projection that is behind,
/// and only then: nothing behind, nothing; behind, the newest instant folded.
#[tokio::test]
async fn a_read_carries_its_as_of_notice_only_while_its_projection_is_behind() {
    let f = fixture(vec![]);
    assert!(Calls::as_of(&f.api, &["session-index"]).is_empty());
    *f.hosting.behind.lock().unwrap() = vec![held_projection::Behind {
        projector: "session-index",
        domain: "sessions".to_string(),
        root: "00".to_string(),
        from: 1,
        to: 4,
        as_of: Some(Timestamp {
            seconds: 300,
            nanos: 0,
        }),
    }];
    let said = Calls::as_of(&f.api, &["session-index"]);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].code, "daemon-api-as-of");
    assert!(
        Calls::as_of(&f.api, &["trust-index"]).is_empty(),
        "not its read"
    );
    f.hosting.behind.lock().unwrap().clear();
    assert!(Calls::as_of(&f.api, &["session-index"]).is_empty());
}

/// StopDaemon with nothing hosted: asked to drain.
#[tokio::test]
async fn stop_daemon_hosting_nothing_stops_it() {
    let f = fixture(vec![]);
    let daemon = f
        .api
        .stop_daemon(v1::StopDaemonRequest::default())
        .await
        .unwrap();
    assert_eq!(daemon.pid, 4242);
    assert_eq!(*f.hosting.stopped.lock().unwrap(), [false]);
}

/// S12: refused while it hosts a live run, naming it; --even-if-live ends
/// them first.
#[tokio::test]
async fn stop_daemon_hosting_a_live_run_is_refused_unless_even_if_live() {
    let f = fixture(vec![]);
    f.hosting.hosted.lock().unwrap().push(v1::HostedRun {
        harp: "brisk-copper-moth".to_string(),
        ..v1::HostedRun::default()
    });
    let (code, hosting): (_, v1::DaemonHosting) =
        refused(f.api.stop_daemon(v1::StopDaemonRequest::default()).await);
    assert_eq!(
        code,
        <v1::DaemonHosting as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(hosting.runs, 1);
    assert_eq!(hosting.harps, ["brisk-copper-moth"]);
    assert!(f.hosting.stopped.lock().unwrap().is_empty());
    f.api
        .stop_daemon(v1::StopDaemonRequest {
            even_if_live: true,
            ..v1::StopDaemonRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(*f.hosting.stopped.lock().unwrap(), [true]);
}

/// The fixture's daemon hosting the child `brisk-copper-moth`.
fn hosting_a_child() -> Fixture {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.hosting.hosted.lock().unwrap().push(v1::HostedRun {
        harp: "brisk-copper-moth".to_string(),
        ..v1::HostedRun::default()
    });
    f
}

/// A drain asked (`daemon stop --drain`).
fn drain_asked() -> v1::StopDaemonRequest {
    v1::StopDaemonRequest {
        drain: true,
        ..v1::StopDaemonRequest::default()
    }
}

/// OD-54: asked to drain, a daemon that hosts live runs is not refused, and
/// ends none of them: it answers itself draining, with what it still hosts.
#[tokio::test]
async fn stop_daemon_asked_to_drain_hands_over_what_it_hosts_and_ends_none() {
    let f = hosting_a_child();
    let daemon = f.api.stop_daemon(drain_asked()).await.unwrap();
    assert_eq!(*f.hosting.drained.lock().unwrap(), 1);
    assert!(
        f.hosting.stopped.lock().unwrap().is_empty(),
        "nothing ended"
    );
    assert_eq!(daemon.phase, v1::daemon::Phase::Draining as i32);
    assert_eq!(daemon.runs.len(), 1, "it still hosts its child");
    assert_eq!(
        *f.hosting.within.lock().unwrap(),
        [None],
        "the configured timeout"
    );
}

/// Owner, 2026-11-15 (`ctxloom daemon stop <duration>`): a drain asked with a
/// timeout hands it to the loop, which waits that long for what it hosts.
#[tokio::test]
async fn a_drain_asked_with_a_timeout_hands_it_to_the_loop() {
    let f = hosting_a_child();
    let asked = v1::StopDaemonRequest {
        drain_timeout_seconds: Some(900),
        ..drain_asked()
    };
    f.api.stop_daemon(asked).await.unwrap();
    assert_eq!(
        *f.hosting.within.lock().unwrap(),
        [Some(std::time::Duration::from_secs(900))]
    );
}

/// OD-54 (2): the drain warns AT ONCE: its answer (and GetDaemon's, while it
/// drains) carries the notice `daemon-api-handing-over`, naming its stamp,
/// what it hands over and the period a busy child is waited for.
#[tokio::test]
async fn a_drain_of_a_daemon_hosting_children_warns_at_once() {
    let f = hosting_a_child();
    let expected = crate::HandingOver {
        daemon: "0.1.0+abc".to_string(),
        harps: vec!["brisk-copper-moth".to_string()],
        seconds: 300,
    }
    .notice();
    let daemon = f.api.stop_daemon(drain_asked()).await.unwrap();
    assert_eq!(daemon.warnings, std::slice::from_ref(&expected));
    assert_eq!(f.api.get_daemon().await.unwrap().warnings, [expected]);
}

/// OD-54: a drain with nothing hosted (it exits at once) warns of nothing,
/// and a daemon not draining says no hand-over.
#[tokio::test]
async fn a_drain_hosting_nothing_warns_of_nothing() {
    let f = hosting_a_child();
    assert!(f.api.get_daemon().await.unwrap().warnings.is_empty());
    let f = fixture(vec![]);
    let daemon = f.api.stop_daemon(drain_asked()).await.unwrap();
    assert!(daemon.warnings.is_empty(), "{:?}", daemon.warnings);
}

/// `even_if_live` wins over a drain: what it hosts is ended, not handed over.
#[tokio::test]
async fn stop_daemon_even_if_live_wins_over_a_drain() {
    let f = hosting_a_child();
    f.api
        .stop_daemon(v1::StopDaemonRequest {
            even_if_live: true,
            ..drain_asked()
        })
        .await
        .unwrap();
    assert_eq!(*f.hosting.stopped.lock().unwrap(), [true]);
    assert_eq!(*f.hosting.drained.lock().unwrap(), 0);
}

/// s4-Q4: once asked to drain, every new call but GetDaemon, StopDaemon and
/// the project's names is refused `DaemonDraining` (a precondition), naming
/// the daemon's stamp and the sessions it still hosts; GetDaemon
/// answers, and StopDaemon judges as it always does (an escalation's
/// `even_if_live` still reaches it). The names (ResolveProject, GetProject)
/// are served (owner, 2026-11-15: a config change lands while it drains), as
/// are the calls on work already started (`WatchRun`: runs' tests).
#[tokio::test]
async fn a_draining_daemon_refuses_every_new_call_but_its_own_two_and_the_names() {
    use crate::Calls;
    let f = hosting_a_child();
    let calls: &dyn Calls = &f.api;
    assert!(
        calls.resolve_project(resolve(COMMIT, "")).await.is_ok(),
        "open"
    );
    calls.stop_daemon(drain_asked()).await.unwrap();
    let expected = v1::DaemonDraining {
        version: "0.1.0+abc".to_string(),
        harps: vec!["brisk-copper-moth".to_string()],
    };
    assert!(
        calls.resolve_project(resolve(COMMIT, "")).await.is_ok(),
        "the project's names are served while it drains"
    );
    let listed = calls
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/-".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await;
    let (code, draining): (_, v1::DaemonDraining) = refused(listed);
    assert_eq!(
        code,
        <v1::DaemonDraining as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(draining, expected);
    let created = calls.create_run(v1::CreateRunRequest::default()).await;
    assert_eq!(refused::<v1::DaemonDraining>(created).1, expected);
    let handed = calls
        .create_hand_off(v1::CreateHandOffRequest::default())
        .await;
    assert_eq!(refused::<v1::DaemonDraining>(handed).1, expected);
    let about = calls.get_daemon().await.unwrap();
    assert_eq!(about.phase, v1::daemon::Phase::Draining as i32);
    let (_, hosting): (_, v1::DaemonHosting) =
        refused(calls.stop_daemon(v1::StopDaemonRequest::default()).await);
    assert_eq!(hosting.harps, ["brisk-copper-moth"]);
}

/// The owner's ruling of 2026-11-17: once the daemon's home is gone, a call
/// that would create files there (`CreateRun`, `CreateHandOff`) is refused
/// `DaemonHomeGone` (a precondition), naming the home; a read is served.
#[tokio::test]
async fn a_daemon_whose_home_is_gone_refuses_every_call_that_would_create_there() {
    use crate::Calls;
    let f = hosting_a_child();
    let calls: &dyn Calls = &f.api;
    *f.hosting.home_gone.lock().unwrap() = Some("/home/u/.ctxloom".to_string());
    let expected = v1::DaemonHomeGone {
        home: "/home/u/.ctxloom".to_string(),
    };
    let created = calls.create_run(v1::CreateRunRequest::default()).await;
    let (code, gone): (_, v1::DaemonHomeGone) = refused(created);
    assert_eq!(
        code,
        <v1::DaemonHomeGone as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(gone, expected);
    let handed = calls
        .create_hand_off(v1::CreateHandOffRequest::default())
        .await;
    assert_eq!(refused::<v1::DaemonHomeGone>(handed).1, expected);
    assert!(calls.get_daemon().await.is_ok(), "a read is served");
}

/// A refusal for a gone home is told in this crate's words
/// (`daemon-api-contract-home-gone`), a decline.
#[test]
fn a_home_gone_refusal_is_told_in_its_words() {
    let refusal = ApiRefusal::of(&v1::DaemonHomeGone {
        home: "/home/u/.ctxloom".to_string(),
    });
    let rejection = crate::rejection_of(&refusal.refusal).expect("known");
    assert_eq!(
        rejection,
        crate::Rejection::Api(crate::ApiRejection::HomeGone {
            home: "/home/u/.ctxloom".to_string(),
        })
    );
    assert_eq!(
        rejection.report().to_string(),
        "daemon-api-contract-home-gone home=/home/u/.ctxloom"
    );
}

/// A daemon's refusal of a call while it drains is told in this crate's
/// words (`daemon-api-contract-draining`), a decline.
#[test]
fn a_draining_refusal_is_told_in_its_words() {
    let refusal = ApiRefusal::of(&v1::DaemonDraining {
        version: "v0.1.0-a".to_string(),
        harps: vec!["brisk-copper-moth".to_string()],
    });
    let rejection = crate::rejection_of(&refusal.refusal).expect("known");
    assert_eq!(
        rejection,
        crate::Rejection::Api(crate::ApiRejection::Draining {
            daemon: "v0.1.0-a".to_string(),
            harps: vec!["brisk-copper-moth".to_string()],
        })
    );
    assert_eq!(
        rejection.report().to_string(),
        "daemon-api-contract-draining daemon=v0.1.0-a harps=brisk-copper-moth"
    );
}

/// Project registration: the first resolution names the project with the
/// first free harp offered and registers its identity; it answers the
/// project's resource name.
#[tokio::test]
async fn resolve_project_names_and_registers_on_first_sight() {
    let f = fixture(vec!["calm-quiet-heron", "far-heron"]);
    let project = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    assert_eq!(
        project,
        v1::Project {
            name: "projects/calm-quiet-heron".to_string(),
            root: ROOT.to_string(),
            uid: PROJECT.to_string(),
            git_common_dir: COMMON.to_string(),
            root_commit: COMMIT.to_string(),
        }
    );
    // Again, from a worktree and expecting its harp: the same project.
    let again = v1::ResolveProjectRequest {
        root: "/work/calm-wt".to_string(),
        caller: Some(v1::Caller {
            cwd: "/work/calm-wt".to_string(),
            ..v1::Caller::default()
        }),
        ..resolve(COMMIT, "projects/calm-quiet-heron")
    };
    assert_eq!(f.api.resolve_project(again).await.unwrap(), project);
}

/// One project, one id (owner ruling 2026-12-08): a new
/// project is named by its own id where that id is free, so its session
/// names and its marker (which keys its homes, locks, worktrees and task
/// log) say the same project.
#[tokio::test]
async fn resolve_project_names_a_new_project_by_its_own_id() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let project = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    assert_eq!(project.name, format!("projects/{PROJECT}"));
    assert_eq!(project.uid, PROJECT);
}

/// A harp another project holds is passed over for the next: an id that is
/// no harp takes the first harp offered, and a project whose own id another
/// project holds as its name takes the next.
#[tokio::test]
async fn resolve_project_passes_over_a_taken_harp() {
    let f = fixture(vec![PROJECT, "far-heron"]);
    let other = f
        .api
        .resolve_project(v1::ResolveProjectRequest {
            project_id: "other:project".to_string(),
            ..resolve(COMMIT, "")
        })
        .await
        .unwrap();
    assert_eq!(other.name, format!("projects/{PROJECT}"));
    let project = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    assert_eq!(project.name, "projects/far-heron");
}

/// The uid a project was registered under before one project, one id: not
/// itself a harp, so it was named with the first harp offered.
const OLD_UID: &str = "old:marker";

/// A fixture where the project `OLD_UID` is named `PROJECT` (the id its
/// checkout's marker now holds), its directories moved to that harp when
/// `moved`.
async fn split_project(moved: bool) -> Fixture {
    let f = fixture(vec![PROJECT, "far-heron"]);
    let old = f
        .api
        .resolve_project(v1::ResolveProjectRequest {
            project_id: OLD_UID.to_string(),
            ..resolve(COMMIT, "")
        })
        .await
        .unwrap();
    assert_eq!(old.name, format!("projects/{PROJECT}"));
    if moved {
        f.api
            .record_project_id_moved(OLD_UID, PROJECT)
            .await
            .unwrap();
    }
    f
}

/// One project, one id (owner rulings 2026-12-08 and 2026-12-09): once a
/// split project's directories and marker have moved to its harp, its
/// client names it by the harp, and that is the project registered under its
/// old uid, its stream's root: named as before, nothing minted.
#[tokio::test]
async fn resolve_project_by_a_moved_projects_harp_is_that_project() {
    let f = split_project(true).await;
    let project = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    assert_eq!(project.name, format!("projects/{PROJECT}"));
    assert_eq!(project.uid, OLD_UID);
    let again = f
        .api
        .resolve_project(resolve(COMMIT, &format!("projects/{PROJECT}")))
        .await
        .unwrap();
    assert_eq!(again, project);
}

/// A harp another project holds is that project only when its move is
/// recorded: until then the id is a project of its own, passed over to the
/// next harp, as `resolve_project_passes_over_a_taken_harp` pins.
#[tokio::test]
async fn resolve_project_by_a_harp_held_by_a_project_not_moved_is_another_project() {
    let f = split_project(false).await;
    let project = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    assert_eq!(project.uid, PROJECT);
    assert_eq!(project.name, "projects/far-heron");
}

/// Recording a move twice, or for a harp the project is not named with,
/// changes nothing: the project resolves by its own harp alone.
#[tokio::test]
async fn record_project_id_moved_is_idempotent_and_only_for_its_own_harp() {
    let f = split_project(true).await;
    f.api
        .record_project_id_moved(OLD_UID, PROJECT)
        .await
        .unwrap();
    f.api
        .record_project_id_moved(OLD_UID, "far-heron")
        .await
        .unwrap();
    assert!(f.api.project(OLD_UID).await.unwrap().id_moved);
    let project = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    assert_eq!(project.uid, OLD_UID);
}

/// A changed root commit is refused, naming the registered project.
#[tokio::test]
async fn resolve_project_with_another_root_commit_is_refused() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    let other = "2222222222222222222222222222222222222222";
    let (_, changed): (_, projects_proto::v1::ProjectIdentityMismatch) =
        refused(f.api.resolve_project(resolve(other, "")).await);
    assert_eq!(changed.project, "projects/calm-quiet-heron");
    assert_eq!(changed.found_commit, other);
}

/// Owner, 2026-11-12 (after step 5): a project first resolved outside git
/// adopts the identity it is next resolved with inside git, and is strict
/// after: its empty identity again is refused, as is another commit.
#[tokio::test]
async fn resolve_project_outside_git_adopts_its_first_identity_then_is_strict() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let outside = v1::ResolveProjectRequest {
        git_common_dir: String::new(),
        ..resolve("", "")
    };
    let first = f.api.resolve_project(outside.clone()).await.unwrap();
    assert_eq!(
        (first.git_common_dir.as_str(), first.root_commit.as_str()),
        ("", "")
    );
    let adopted = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    assert_eq!(
        (
            adopted.git_common_dir.as_str(),
            adopted.root_commit.as_str()
        ),
        (COMMON, COMMIT)
    );
    assert_eq!(adopted.name, first.name);
    let (_, changed): (_, projects_proto::v1::ProjectIdentityMismatch) =
        refused(f.api.resolve_project(outside).await);
    assert_eq!(changed.project, "projects/calm-quiet-heron");
    assert_eq!(changed.registered_commit, COMMIT);
    assert_eq!(changed.found_commit, "");
    let other = "2222222222222222222222222222222222222222";
    let (_, changed): (_, projects_proto::v1::ProjectIdentityMismatch) =
        refused(f.api.resolve_project(resolve(other, "")).await);
    assert_eq!(changed.found_commit, other);
}

/// A client that expected another project is refused, naming the registered.
#[tokio::test]
async fn resolve_project_expecting_another_harp_is_refused() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    let (_, mismatch): (_, projects_proto::v1::ProjectHarpMismatch) = refused(
        f.api
            .resolve_project(resolve(COMMIT, "projects/far-heron"))
            .await,
    );
    assert_eq!(mismatch.project, "projects/calm-quiet-heron");
    assert_eq!(mismatch.expected, "far-heron");
}

/// A directory in no project, and a malformed expected name, are refused.
#[tokio::test]
async fn resolve_project_with_no_project_or_a_bad_name_is_refused() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let none = v1::ResolveProjectRequest {
        project_id: String::new(),
        ..resolve(COMMIT, "")
    };
    let (code, unknown): (_, v1::ProjectUnknown) = refused(f.api.resolve_project(none).await);
    assert_eq!(
        code,
        <v1::ProjectUnknown as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(unknown.cwd, ROOT);
    let (code, invalid): (_, v1::NameInvalid) =
        refused(f.api.resolve_project(resolve(COMMIT, "calm/x")).await);
    assert_eq!(
        code,
        <v1::NameInvalid as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(invalid.name, "calm/x");
}

/// GetProject reads the warm index: the project by its harp, its
/// registration with it; one nothing holds is not found.
#[tokio::test]
async fn get_project_answers_the_registered_project() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let resolved = f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.catch_up().await;
    let got = f
        .api
        .get_project(v1::GetProjectRequest {
            name: "projects/calm-quiet-heron".to_string(),
        })
        .await
        .unwrap();
    assert_eq!(got, resolved);
    let (code, missing): (_, v1::ProjectNotFound) = refused(
        f.api
            .get_project(v1::GetProjectRequest {
                name: "projects/far-heron".to_string(),
            })
            .await,
    );
    assert_eq!(
        code,
        <v1::ProjectNotFound as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(missing.name, "projects/far-heron");
}

/// GetSession: a session by its name, from the warm index, its state its
/// lock's; one nothing holds is not found; a name that is none, invalid.
#[tokio::test]
async fn get_session_answers_the_session_by_its_name() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.catch_up().await;
    let name = "projects/calm-quiet-heron/sessions/amber-swift-owl";
    let session = f
        .api
        .get_session(v1::GetSessionRequest {
            name: name.to_string(),
            detail: false,
        })
        .await
        .unwrap();
    assert_eq!(session.name, name);
    assert_eq!(session.state, v1::session::State::Live as i32);
    assert_eq!(session.engine, "claude-code");
    let (_, missing): (_, v1::SessionNotFound) = refused(
        f.api
            .get_session(v1::GetSessionRequest {
                name: "projects/calm-quiet-heron/sessions/far-heron".to_string(),
                detail: false,
            })
            .await,
    );
    assert_eq!(missing.name, "projects/calm-quiet-heron/sessions/far-heron");
    let (_, invalid): (_, v1::NameInvalid) = refused(
        f.api
            .get_session(v1::GetSessionRequest {
                name: "amber-swift-owl".to_string(),
                detail: false,
            })
            .await,
    );
    assert_eq!(invalid.reason, "shape");
}

/// Append `events` to the run of `session` (its id text) for `incarnation`,
/// from its stream's start.
async fn a_run(f: &Fixture, session: &str, incarnation: u32, events: Vec<runs::RunEvent>) {
    use angzarr_embedded::{Payload, Write};
    let root = runs::run_root(session, incarnation);
    let pages: Vec<EventPage> = (0..)
        .zip(events)
        .map(|(sequence, event)| EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
            body: Some(angzarr_embedded::v1::event_page::Body::Event(
                event.to_any(),
            )),
            meta: None,
        })
        .collect();
    let stream = angzarr_embedded::StreamRef::main(
        runs::RUN_DOMAIN,
        uuid::Uuid::from_slice(&root.value).unwrap(),
    );
    angzarr_embedded::EventStore::write(
        &f.world.store,
        Write::append(stream.aggregate, stream, 0, &pages),
    )
    .await
    .unwrap();
}

/// Step 9 (owner ruling 2026-11-17): GetSession says what the session's
/// latest run was launched with, as its enqueue journaled it, and how its
/// last turn failed.
#[tokio::test]
async fn get_session_says_what_its_latest_run_was_given_and_how_its_last_turn_failed() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.catch_up().await;
    let name = "projects/calm-quiet-heron/sessions/amber-swift-owl";
    let get = || {
        f.api.get_session(v1::GetSessionRequest {
            name: name.to_string(),
            detail: false,
        })
    };
    let before = get().await.unwrap();
    assert_eq!(before.grant, None, "no run yet");
    assert_eq!(before.last_failure, None);
    a_run(
        &f,
        &before.uid,
        1,
        vec![
            runs::RunEvent::RunEnqueued(runs::RunEnqueued {
                face: None,
                session: before.uid.clone(),
                incarnation: 1,
                mode: runs::RunMode::Structured,
                grant: Some(runs::Grant {
                    mcp_servers: vec!["ctxloom".to_string(), "review-tools".to_string()],
                    permissions: r#"{"defaultMode":"plan"}"#.to_string(),
                    footprint: None,
                    ..Default::default()
                }),
                spec: None,
                harp: String::new(),
                owner: None,
                engine: String::new(),
                location: None,
            }),
            runs::RunEvent::TurnQueued(runs::TurnQueued {
                session: String::new(),
                prompt_ref: String::new(),
                resume: true,
                message_ids: vec!["m1".to_string()],
                delivery: runs::TurnDelivery::Wake,

                requester: None,
            }),
            runs::RunEvent::TurnFailedRecorded(runs::TurnFailedRecorded {
                turn: 1,
                class: runs::TurnFailureClass::RateLimited,
                detail: "429".to_string(),
                message_ids: vec!["m1".to_string()],
                harp: String::new(),
                owner: None,
                session: String::new(),
                engine: String::new(),
                incarnation: 0,
            }),
        ],
    )
    .await;
    f.catch_up().await;
    let shown = get().await.unwrap();
    assert_eq!(
        shown.grant.map(|g| g.mcp_servers),
        Some(vec!["ctxloom".to_string(), "review-tools".to_string()])
    );
    let failure = shown.last_failure.expect("its last turn failed");
    assert_eq!(failure.kind, "rate-limited");
    assert_eq!(failure.detail, "429");
}

/// ListSessions: a project's sessions (or every project's), by state.
/// An internal one-shot's session (a titler's, a distill's) is left out of a
/// listing unless the request asks for it; a person's own one-shot run is not
/// internal and is listed.
#[tokio::test]
async fn list_sessions_leaves_out_the_internal_oneshots_unless_asked() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint_as("title-copper-moth", Origin::Internal).await;
    f.mint_as("quick-silver-fox", Origin::Oneshot).await;
    f.catch_up().await;
    let listed = |oneshots: bool| {
        let api = &f.api;
        async move {
            let mut names: Vec<String> = api
                .list_sessions(v1::ListSessionsRequest {
                    parent: "projects/calm-quiet-heron".to_string(),
                    oneshots,
                    ..v1::ListSessionsRequest::default()
                })
                .await
                .unwrap()
                .sessions
                .into_iter()
                .map(|s| s.name)
                .collect();
            names.sort();
            names
        }
    };
    assert_eq!(
        listed(false).await,
        [
            "projects/calm-quiet-heron/sessions/amber-swift-owl",
            "projects/calm-quiet-heron/sessions/quick-silver-fox",
        ]
    );
    assert_eq!(listed(true).await.len(), 3);
}

/// A listing asks each session's lock state by the project's id, since the lock lives in the ctxloom home, found by id rather than by directory.
#[tokio::test]
async fn a_sessions_state_is_asked_of_its_project_by_id() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.catch_up().await;
    f.api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    let asked = f.locks.1.lock().unwrap().clone();
    assert!(!asked.is_empty(), "the listing asked each state");
    assert!(
        asked.iter().all(|project| project == PROJECT),
        "the lock is in the ctxloom home, found by project id, not by directory: {asked:?}"
    );
}

/// A session whose lock proves it ended is left out of a listing unless the
/// request asks for it (`ended`) or names the state (`state: ENDED`); the live
/// and the unknown stay. `ended` and `oneshots` are independent filters.
#[tokio::test]
async fn list_sessions_leaves_out_the_ended_unless_asked() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("ended-copper-moth").await;
    f.mint("unknown-quiet-wren").await;
    f.locks
        .0
        .lock()
        .unwrap()
        .insert("unknown-quiet-wren".to_string(), State::Unknown);
    f.mint_as("ended-title-moth", Origin::Internal).await;
    f.catch_up().await;
    let listed = |ended: bool, oneshots: bool, state: v1::session::State| {
        let api = &f.api;
        async move {
            let mut names: Vec<String> = api
                .list_sessions(v1::ListSessionsRequest {
                    parent: "projects/calm-quiet-heron".to_string(),
                    ended,
                    oneshots,
                    state: state as i32,
                    ..v1::ListSessionsRequest::default()
                })
                .await
                .unwrap()
                .sessions
                .into_iter()
                .map(|s| s.name.rsplit('/').next().unwrap().to_string())
                .collect();
            names.sort();
            names
        }
    };
    use v1::session::State as S;
    assert_eq!(
        listed(false, false, S::Unspecified).await,
        ["amber-swift-owl", "unknown-quiet-wren"]
    );
    assert_eq!(
        listed(true, false, S::Unspecified).await,
        ["amber-swift-owl", "ended-copper-moth", "unknown-quiet-wren"]
    );
    // Independent: the internal one-shot (ended by its name) needs both.
    assert_eq!(listed(false, true, S::Unspecified).await.len(), 2);
    assert_eq!(listed(true, true, S::Unspecified).await.len(), 4);
    // Naming the state is asking for it.
    assert_eq!(listed(false, false, S::Ended).await, ["ended-copper-moth"]);
}

/// SearchSessions follows the listing's rule for ended sessions.
#[tokio::test]
async fn search_sessions_leaves_out_the_ended_unless_asked() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("ended-copper-moth").await;
    f.catch_up().await;
    let found = |ended: bool, state: v1::session::State| {
        let api = &f.api;
        async move {
            let mut names: Vec<String> = api
                .search_sessions(v1::SearchSessionsRequest {
                    parent: "projects/-".to_string(),
                    ended,
                    state: state as i32,
                    ..v1::SearchSessionsRequest::default()
                })
                .await
                .unwrap()
                .sessions
                .into_iter()
                .map(|s| s.name.rsplit('/').next().unwrap().to_string())
                .collect();
            names.sort();
            names
        }
    };
    use v1::session::State as S;
    assert_eq!(found(false, S::Unspecified).await, ["amber-swift-owl"]);
    assert_eq!(
        found(true, S::Unspecified).await,
        ["amber-swift-owl", "ended-copper-moth"]
    );
    assert_eq!(found(false, S::Ended).await, ["ended-copper-moth"]);
}

/// A listing names a project's sessions, filtered by state, scoped to one project or every project, and empty for a project with none.
#[tokio::test]
async fn list_sessions_lists_a_projects_sessions_by_state() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("ended-copper-moth").await;
    f.catch_up().await;
    let names = |response: v1::ListSessionsResponse| {
        let mut names: Vec<String> = response.sessions.into_iter().map(|s| s.name).collect();
        names.sort();
        names
    };
    let all = f
        .api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            ended: true,
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(
        names(all),
        [
            "projects/calm-quiet-heron/sessions/amber-swift-owl",
            "projects/calm-quiet-heron/sessions/ended-copper-moth"
        ]
    );
    let live = f
        .api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/-".to_string(),
            state: v1::session::State::Live as i32,
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(
        names(live),
        ["projects/calm-quiet-heron/sessions/amber-swift-owl"]
    );
    let other = f
        .api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/far-heron".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    assert!(other.sessions.is_empty());
}

/// SearchSessions: every word, case-insensitively, in a session's harp or
/// title.
#[tokio::test]
async fn search_sessions_matches_every_word() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("quiet-copper-moth").await;
    f.catch_up().await;
    let found = f
        .api
        .search_sessions(v1::SearchSessionsRequest {
            parent: "projects/-".to_string(),
            words: vec!["COPPER".to_string(), "moth".to_string()],
            ..v1::SearchSessionsRequest::default()
        })
        .await
        .unwrap();
    let names: Vec<String> = found.sessions.into_iter().map(|s| s.name).collect();
    assert_eq!(
        names,
        ["projects/calm-quiet-heron/sessions/quiet-copper-moth"]
    );
}

/// SearchSessions follows the listing's rule: an internal one-shot's session
/// (a titler's, a distill's) is left out unless the request asks for it; a
/// person's own one-shot run is searched.
#[tokio::test]
async fn search_sessions_leaves_out_the_internal_oneshots_unless_asked() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint_as("title-copper-moth", Origin::Internal).await;
    f.mint_as("quick-silver-fox", Origin::Oneshot).await;
    f.catch_up().await;
    let found = |oneshots: bool| {
        let api = &f.api;
        async move {
            let mut names: Vec<String> = api
                .search_sessions(v1::SearchSessionsRequest {
                    parent: "projects/-".to_string(),
                    oneshots,
                    ..v1::SearchSessionsRequest::default()
                })
                .await
                .unwrap()
                .sessions
                .into_iter()
                .map(|s| s.name)
                .collect();
            names.sort();
            names
        }
    };
    assert_eq!(found(false).await.len(), 2);
    let all = found(true).await;
    assert_eq!(all.len(), 3);
    assert!(all.iter().any(|name| name.ends_with("title-copper-moth")));
    assert!(!found(false)
        .await
        .iter()
        .any(|name| name.ends_with("title-copper-moth")));
}

/// GetSession answers what the session's own record says (its native id,
/// its project's root, its output folder), its pending messages, and reads
/// what was committed before it with no catch-up of its own: the session is
/// minted on a kernel that folds inline, and the read after the commit finds it, as
/// ListSessions does.
#[tokio::test]
async fn get_session_answers_its_record_and_reads_fresh() {
    let f = fixture_folding(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    let name = "projects/calm-quiet-heron/sessions/amber-swift-owl";
    let session = f
        .api
        .get_session(v1::GetSessionRequest {
            name: name.to_string(),
            detail: false,
        })
        .await
        .unwrap();
    assert_eq!(session.project_root, ROOT);
    assert_eq!(
        session.output_dir,
        format!("{ROOT}/ctxloom/amber-swift-owl")
    );
    assert!(session.pending.is_empty());
    let listed = f
        .api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/-".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(
        listed
            .sessions
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        [name],
        "the list holds the session the get answered"
    );
}

/// A live session's end is blank, whatever its record's last end stamp.
#[tokio::test]
async fn a_live_sessions_end_is_blank() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("ended-copper-moth").await;
    f.end("amber-swift-owl").await;
    f.end("ended-copper-moth").await;
    f.catch_up().await;
    let listed = f
        .api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/-".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    for session in listed.sessions {
        match session.state == v1::session::State::Live as i32 {
            true => assert_eq!(session.end_time, None, "{}", session.name),
            // An ended session's end is its record's.
            false => assert!(session.end_time.is_some(), "{}", session.name),
        }
    }
}

/// A name whose segment is no harp is refused with the harp grammar's
/// reason, not merely its shape.
#[tokio::test]
async fn a_name_whose_segment_is_no_harp_says_why() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let name = "projects/calm-quiet-heron/sessions/ amber";
    let (_, invalid): (_, v1::NameInvalid) = refused(
        f.api
            .get_session(v1::GetSessionRequest {
                name: name.to_string(),
                detail: false,
            })
            .await,
    );
    assert_eq!(invalid.name, name);
    assert_eq!(invalid.reason, "whitespace");
}

/// Slice 3 step 5: GetTranscript of a session whose hooks delivered nothing
/// is refused `TranscriptEmpty`; one nothing holds, not found; a name that is
/// no session's transcript, invalid.
#[tokio::test]
async fn get_transcript_refuses_what_has_no_lines() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.catch_up().await;
    let name = "projects/calm-quiet-heron/sessions/amber-swift-owl";
    let (code, empty): (_, v1::TranscriptEmpty) = refused(
        f.api
            .get_transcript(v1::GetTranscriptRequest {
                name: format!("{name}/transcript"),
            })
            .await,
    );
    assert_eq!(
        code,
        <v1::TranscriptEmpty as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(empty.name, name);
    let (_, missing): (_, v1::SessionNotFound) = refused(
        f.api
            .get_transcript(v1::GetTranscriptRequest {
                name: "projects/calm-quiet-heron/sessions/far-heron/transcript".to_string(),
            })
            .await,
    );
    assert_eq!(missing.name, "projects/calm-quiet-heron/sessions/far-heron");
    let (_, invalid): (_, v1::NameInvalid) = refused(
        f.api
            .get_transcript(v1::GetTranscriptRequest {
                name: "amber-swift-owl/transcript".to_string(),
            })
            .await,
    );
    assert_eq!(invalid.reason, "shape");
}

/// The prompt `prompt` the session `harp`'s hooks delivered: a capture fact
/// on its stream, keyed as a hook keys it.
async fn prompted(f: &Fixture, harp: &str, prompt_id: &str, prompt: &str) {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::v1::FactOrigin;
    let cover = f.first_run(harp).await;
    let fact = runs::RecordPromptSubmitted {
        prompt_id: prompt_id.to_string(),
        prompt: prompt.to_string(),
        ..Default::default()
    };
    let book = angzarr_embedded::v1::ReferenceBook {
        cover: Some(cover),
        page: Some(angzarr_embedded::v1::FactPage {
            payload: Some(angzarr_embedded::Any::from_msg(&fact.to_wire()).unwrap()),
            provenance: Some(angzarr_embedded::v1::fact_page::Provenance::External(
                FactOrigin {
                    external_id: format!("hook:prompt:{harp}:{prompt_id}"),
                    description: String::new(),
                },
            )),
            ..Default::default()
        }),
    };
    f.world.record(book).await.unwrap();
}

/// GetTranscript answers each entry the session's hooks delivered, and no
/// blank one.
#[tokio::test]
async fn get_transcript_answers_each_captured_line() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    prompted(&f, "amber-swift-owl", "p1", "first words").await;
    prompted(&f, "amber-swift-owl", "p2", "second words").await;
    f.catch_up().await;
    let name = "projects/calm-quiet-heron/sessions/amber-swift-owl";
    let transcript = f
        .api
        .get_transcript(v1::GetTranscriptRequest {
            name: format!("{name}/transcript"),
        })
        .await
        .unwrap();
    assert_eq!(transcript.name, format!("{name}/transcript"));
    let prompts: Vec<&str> = transcript
        .entries
        .iter()
        .filter_map(|entry| match &entry.entry {
            Some(v1::log_entry::Entry::Prompt(prompt)) => Some(prompt.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(prompts, ["first words", "second words"]);
    assert_eq!(transcript.entries.len(), 2, "{:?}", transcript.entries);
}

/// The trees a read sees, from a table: no files, each scan counted.
#[derive(Default)]
pub(crate) struct Gits {
    /// How many times its scanner scanned a tree.
    pub(crate) scans: Arc<std::sync::atomic::AtomicU32>,
    /// How many times its scanner was told to forget what it saw.
    pub(crate) forgot: Arc<std::sync::atomic::AtomicU32>,
}

impl library_station::Observers for Gits {
    fn scanner(&self) -> Arc<dyn ctxloom_ports::LibraryScanner> {
        Arc::new(NoFiles {
            scans: Arc::clone(&self.scans),
            forgot: Arc::clone(&self.forgot),
        })
    }

    fn home_tree(&self) -> Option<String> {
        None
    }
}

/// A scanner that finds no file (these tests' trees are empty), counting
/// each scan and each time it is told to forget.
struct NoFiles {
    scans: Arc<std::sync::atomic::AtomicU32>,
    forgot: Arc<std::sync::atomic::AtomicU32>,
}

impl ctxloom_ports::LibraryScanner for NoFiles {
    fn scan(
        &self,
        _: &str,
    ) -> Result<std::collections::BTreeMap<String, String>, ctxloom_ports::Failure> {
        self.scans.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Default::default())
    }
    fn content_ids(
        &self,
        _: &str,
        _: &[&str],
    ) -> Result<std::collections::BTreeMap<String, String>, ctxloom_ports::Failure> {
        Ok(Default::default())
    }
    fn forget(&self) {
        self.forgot
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

pub(crate) struct OneHarp;

impl library_station::CheckoutHarps for OneHarp {
    fn harp(&self, _: &str) -> Result<String, ctxloom_ports::Failure> {
        Ok("brisk-copper-moth".to_string())
    }

    fn fresh(&self) -> String {
        "brisk-copper-moth".to_string()
    }
}

pub(crate) fn observing(world: &World, gits: &Arc<Gits>) -> crate::Observing {
    crate::Observing {
        checkouts: world.checkouts.clone(),
        harps: Arc::new(OneHarp),
        observers: Arc::clone(gits) as Arc<dyn library_station::Observers>,
        operations: Arc::new(NoOperations),
        versioning: None,
        clock: Arc::new(|| 0),
        caches: Arc::new(NoCaches),
    }
}

/// No cache anywhere: these tests' cleans find nothing to take.
pub(crate) struct NoCaches;

impl crate::Caches for NoCaches {
    fn cache(&self, tree: &str) -> Arc<dyn ctxloom_ports::ProjectCache> {
        Arc::new(NoCache(tree.to_string()))
    }
}

struct NoCache(String);

impl ctxloom_ports::ProjectCache for NoCache {
    fn app_dir(&self) -> String {
        self.0.clone()
    }

    fn measure(&self, _: &str) -> Result<Option<u64>, ctxloom_ports::Failure> {
        Ok(None)
    }

    fn identify(&self, _: &str) -> Result<Vec<ctxloom_ports::Base>, ctxloom_ports::Failure> {
        Ok(Vec::new())
    }

    fn remove(&self, _: &str) -> Result<(), ctxloom_ports::Failure> {
        Ok(())
    }
}

/// Operations that make nothing and sweep nothing: these tests' writes
/// are never carried out.
struct NoOperations;

impl ctxloom_ports::Operations for NoOperations {
    fn operate(
        &self,
        _: &str,
        _: &str,
        _: &ctxloom_ports::Operation,
        _: &dyn Fn(ctxloom_ports::Point),
    ) -> Result<ctxloom_ports::Operated, ctxloom_ports::Failure> {
        Ok(ctxloom_ports::Operated::Done)
    }

    fn sweep_staging(&self, _: &str) -> Result<(), ctxloom_ports::Failure> {
        Ok(())
    }

    fn purge_slot(&self, _: &str, _: &str) -> Result<(), ctxloom_ports::Failure> {
        Ok(())
    }
}

/// Step 10c U13 rework (`context refresh`): an assembly asked to refresh
/// has the daemon forget what it saw of the trees before its read observes
/// them; a plain one forgets nothing.
#[tokio::test]
async fn test_an_assembly_asked_to_refresh_forgets_what_was_seen_first() {
    let f = fixture(vec![]);
    let gits = Arc::new(Gits::default());
    let api = f.api.observing(observing(&f.world, &gits));
    let forgot = || gits.forgot.load(std::sync::atomic::Ordering::SeqCst);
    let _ = api
        .assemble_context(v1::AssembleContextRequest {
            name: "projects/calm-quiet-heron".to_string(),
            ..v1::AssembleContextRequest::default()
        })
        .await;
    assert_eq!(forgot(), 0);
    let _ = api
        .assemble_context(v1::AssembleContextRequest {
            name: "projects/calm-quiet-heron".to_string(),
            refresh: true,
            ..v1::AssembleContextRequest::default()
        })
        .await;
    assert_eq!(forgot(), 1);
}

/// A daemon's log, kept.
#[derive(Default)]
struct Kept(std::sync::Mutex<Vec<String>>);

impl DaemonLog for Kept {
    fn say(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }
}

/// An offer below the daemon's current is lifted, and the daemon's log says
/// so; an offer of its current revision says nothing.
#[test]
fn the_api_says_each_lifted_offer_in_its_log_and_an_own_offer_nothing() {
    let log = Arc::new(Kept::default());
    let api = fixture(vec![])
        .api
        .logging(Arc::clone(&log) as Arc<dyn DaemonLog>);
    let own = daemon_api_contract::negotiate(
        &daemon_api_contract::accepts(),
        Some(&daemon_api_contract::offer().text()),
    )
    .unwrap();
    Calls::agreed(&api, &own);
    assert!(log.0.lock().unwrap().is_empty());
    let older = daemon_api_contract::Agreed {
        packages: daemon_proto::Packages::of(["ctxloom.v1"]),
        lifted: vec!["ctxloom.sessions.v1".to_string()],
    };
    Calls::agreed(&api, &older);
    let said = log.0.lock().unwrap().clone();
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("ctxloom.sessions.v1"), "{said:?}");
}

struct FakeLink(Option<v1::BrokerLink>);

impl crate::BrokerLinks for FakeLink {
    fn link(&self) -> Option<v1::BrokerLink> {
        self.0.clone()
    }
}

/// GetDaemon carries the daemon's link to its broker as the link says it, and none where the daemon has none.
#[tokio::test]
async fn get_daemon_carries_the_daemons_link_to_its_broker() {
    let fixture = fixture_over(Vec::new(), false);
    let link = v1::BrokerLink {
        url: "nats://127.0.0.1:4222".to_string(),
        connected: true,
        stream: "CTXLOOM".to_string(),
        prefix: "ctxloom".to_string(),
        ..v1::BrokerLink::default()
    };
    let api = fixture.linked(Arc::new(FakeLink(Some(link.clone()))));
    assert_eq!(api.get_daemon().await.unwrap().broker, Some(link));
    let none = fixture.linked(Arc::new(FakeLink(None)));
    assert_eq!(none.get_daemon().await.unwrap().broker, None);
    assert_eq!(fixture.api.get_daemon().await.unwrap().broker, None);
}
