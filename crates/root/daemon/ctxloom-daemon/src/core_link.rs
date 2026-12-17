//! The core served in process (S5): the kernel's `App` over a store, the
//! exposure map, and the `embedded-edge` adapter over it, so `Facts`
//! and `Feeds` run against the real
//! `App::serve_in`. No transport: UDS, TCP and gRPC are not here.
//! `core_link.test.rs` runs the wiring.
//!
//! The core keeps its store in an `Arc` of its own ([`CoreStores`]), not
//! angzarr-embedded-host's `OneStore`, so the store can be had back once
//! every holder is let go and closed ([`InProcessCore::close`], rulings
//! 131, 140): a store dropped is closed on the driver's thread whenever that
//! runs, which a process that exits first never lets it do.

use std::sync::Arc;

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::v1::Uuid as WireUuid;
use angzarr_embedded::{
    Catalog, Kernel, ListStreams, OnHandlerFailure, OnRetryable, Processed, Registry, Sampled,
    Store, StoreError, Timestamp,
};
use angzarr_embedded_host::config::Expose;
use angzarr_embedded_host::stores::Stores;
use angzarr_embedded_host::App;
use embedded_edge::EmbeddedEdge;
use library_tree::{library_upcaster, LibraryAggregate};
use projects::{ProjectAggregate, ProjectNameAggregate};
use runs::RunAggregate;
use scheduler::SchedulerAggregate;
use sessions::{session_upcaster, NameClaimAggregate, SessionAggregate};
use station::StationAggregate;
use std::num::NonZeroU32;
use trust::TrustAggregate;

/// How many times the kernel runs a fact that keeps losing its race before it
/// parks it. In process nothing is far away, so no backoff separates the runs.
/// Parking writes the fact's dead letter, itself a store write: a store that
/// refuses every write parks nothing (the write of the letter fails too), and a
/// test that scripts losses scripts exactly this many.
pub(crate) const RACE_RUNS: NonZeroU32 = match NonZeroU32::new(3) {
    Some(runs) => runs,
    None => NonZeroU32::MIN,
};

/// The instant now, the system's: this is the composition root, where the
/// clock lives.
fn system_now() -> Timestamp {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    #[cfg(feature = "test-support")]
    let since = since + skewed_by();
    Timestamp {
        seconds: since.as_secs() as i64,
        nanos: since.subsec_nanos() as i32,
    }
}

/// The daemon's files, whose `test-clock-skew` the kernel's instant is moved on by
/// (test-support): set once, by the daemon's start. The shipped build has neither this nor a
/// reader of the file.
#[cfg(feature = "test-support")]
static CLOCK_SKEW: std::sync::OnceLock<crate::files::DaemonFiles> = std::sync::OnceLock::new();

/// Move the instant every call is recorded at, and every alarm armed by, on by what `files`
/// hold in `test-clock-skew`, read at each reading (test-support).
#[cfg(feature = "test-support")]
pub(crate) fn skew_clock_by(files: &crate::files::DaemonFiles) {
    let _ = CLOCK_SKEW.set(files.clone());
}

#[cfg(feature = "test-support")]
fn skewed_by() -> Duration {
    CLOCK_SKEW
        .get()
        .map_or(Duration::ZERO, |files| files.clock_skew())
}

/// The instant and the fresh command id each call is handled at: this is the
/// composition root, where the clock and the ids live.
fn sample() -> Sampled {
    Sampled {
        now: system_now(),
        command_id: WireUuid::from_bytes(*uuid::Uuid::now_v7().as_bytes()),
    }
}

/// The scheduler's clock (step 8 U5a): the system's, as each call's sample.
pub struct SystemClock;

impl scheduler_ports::Clock for SystemClock {
    fn now(&self) -> Timestamp {
        system_now()
    }
}

/// What registers one domain that arms alarms (step 8 U5a): its aggregate
/// if the core has not, its policy towards the scheduler (arming and
/// cancelling, `ArmAlarm`/`CancelAlarm`) and its delivery policy
/// (`scheduler::delivery!`, which hands it `RecordAlarmReached`).
pub type AlarmConsumer = fn(&mut Registry);

/// Every domain that arms alarms, registered in the daemon's core alone
/// (owner ruling 2026-11-16: the daemon commits every trigger, an ask and
/// its answer or withdrawal alike) and resumed at its start: a run's ask
/// expiry (step 8 U5, D12). A CLI command's core registers none.
pub const ALARM_CONSUMERS: &[AlarmConsumer] = &[ask_expiry, runs_lease, sessions_title_retry];

/// A run's ask expiry: an ask arms `run-ask-expiry:<run>:<request id>` for its
/// time, its answer or withdrawal cancels it, and the alarm reached is
/// delivered to the run (its delivery policy, registered with the ask expiry), whose aggregate expires the ask if it still waits.
fn ask_expiry(registry: &mut Registry) {
    ctxloom_policies::register_ask_expiry(registry);
}

/// A run's lease: no alarm is armed for it (the daemon's liveness watch ends a
/// lapsed run), but the alarms an earlier store armed are still delivered to
/// the run, which settles them.
fn runs_lease(registry: &mut Registry) {
    ctxloom_policies::register_runs_lease(registry);
}

/// A titler's backoff: a retryable failure arms `title-retry:<session>:<attempt>`
/// at its recording plus the backoff, and the alarm reached is delivered to the
/// session, which records the retry due if the failure is still the one held.
fn sessions_title_retry(registry: &mut Registry) {
    ctxloom_policies::register_title_retry(registry);
}

/// The core's one store, as the application resolves it: every call's key
/// is `()`, shared with the core that keeps it, so it can be closed once
/// the application is let go. The daemon's is resumed at start (as
/// `OneStore`); a CLI command's never is (owner ruling 2026-11-16).
pub struct CoreStores<S> {
    store: Arc<S>,
    resumed: Resume,
}

/// Whether a core resumes, at its start, the policy work its store owes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Resume {
    /// The daemon's core: its outbox sent at start; no catch-up.
    AtStart,
    /// A CLI command's core: nothing scanned. It registers no policy and
    /// commits nothing a policy's source holds, so it owes none.
    Never,
}

impl<S: Store + Processed + ListStreams + Send + Sync + 'static> Stores for CoreStores<S> {
    type Key = ();
    type Store = Arc<S>;

    async fn store(&self, _key: &()) -> Result<Arc<S>, StoreError> {
        Ok(Arc::clone(&self.store))
    }

    // The one store the core keeps: angzarr's own name for it, which its
    // health reports and its refusals name.
    fn named(&self, _key: &()) -> String {
        angzarr_embedded_host::ONE_STORE.to_string()
    }

    // The daemon's start sends the outbox each store left unsent and catches nothing up: a
    // handler is handed a stream's events when one commits to it. Policy work owed at a crash
    // (an arming not yet made, an alarm fired and not yet delivered) stays owed until an event
    // lands on its stream, so an idle stream's alarm can be lost after a crash until
    // angzarr's change-feed cursor recovers it (`scheduling.test.rs`, ignored until then).
    fn at_start(&self) -> Vec<()> {
        match self.resumed {
            Resume::AtStart => vec![()],
            Resume::Never => Vec::new(),
        }
    }
}

/// The read models a core registers in its kernel's registry (S32, T16):
/// each a handle on a fold another driver (a catch-up) may share, run inline
/// after every commit of its sources, and what a `HandleSync` names. A core
/// a CLI command runs registers none (its folds would be partial, and it
/// serves no `HandleSync`); the daemon's registers every one.
#[derive(Clone, Default)]
pub struct Projectors {
    pub board: Option<daemon_board::Boards>,
    pub pending: Option<pending_messages::PendingMessages>,
    pub index: Option<session_index::SessionIndexes>,
    /// The projects' trusts (step 8 U1).
    pub trusts: Option<trust_index::TrustIndexes>,
    /// The sites' station attachments (S8b): what the lapse watch and a
    /// command's station evidence read.
    pub stations: Option<station_index::StationIndexes>,
    /// The permission asks (step 8 U4).
    pub approvals: Option<pending_approvals::PendingApprovals>,
    /// Each session's timeline, `ctxloom deck`'s log.
    pub timelines: Option<session_timeline::SessionTimelines>,
    /// The alarms armed, which the daemon's scheduler reads (step 8 U5a).
    pub due: Option<crate::scheduling::SchedulerDues>,
    /// The library trees as last observed (step 10a U0).
    pub checkouts: Option<library_checkout::LibraryCheckouts>,
    /// The runs owed a runner and the runs started.
    pub launches: Option<pending_launches::PendingLaunches>,
    /// What each terminal run owes its client.
    pub run_feed: Option<run_feed::RunFeed>,
}

impl Projectors {
    /// Every read model the daemon registers, each empty, its gaps read from
    /// `store`.
    pub fn filled<S>(store: &Arc<S>) -> Projectors
    where
        S: Store + Send + Sync + 'static,
    {
        let fill =
            || -> Arc<dyn held_projection::Fill> { Arc::new(StoreFill::new(Arc::clone(store))) };
        Projectors {
            board: Some(daemon_board::Boards::filled(fill())),
            pending: Some(pending_messages::PendingMessages::filled(fill())),
            index: Some(session_index::SessionIndexes::filled(fill())),
            trusts: Some(trust_index::TrustIndexes::filled(fill())),
            stations: Some(station_index::StationIndexes::filled(fill())),
            approvals: Some(pending_approvals::PendingApprovals::filled(fill())),
            timelines: Some(session_timeline::SessionTimelines::filled(fill())),
            due: Some(crate::scheduling::SchedulerDues::filled(fill())),
            checkouts: Some(library_checkout::LibraryCheckouts::filled(fill())),
            launches: Some(pending_launches::PendingLaunches::filled(fill())),
            run_feed: Some(run_feed::RunFeed::filled(fill())),
        }
    }

    /// [`Projectors::filled`], with the read models that keep a projection of their own started
    /// over one under `dir` (`<dir>/<name>.db`, one SQLite file per projector, reached through
    /// `fs`): the pending messages and the run feed. A start restores each from its rows and its
    /// catch-up resumes from the marks stored with them, so neither refolds from sequence 0.
    ///
    /// A projection that cannot be opened is DERIVED data, so its model is held in memory as
    /// `filled` holds it, and the reason is returned for the daemon to say: the start goes on and
    /// the model refolds, as it always did.
    pub fn stored<S>(
        store: &Arc<S>,
        fs: &dyn file_system::Fs,
        dir: &std::path::Path,
    ) -> (Projectors, Vec<String>)
    where
        S: Store + Send + Sync + 'static,
    {
        let mut kept = Projectors::filled(store);
        let mut unopened = Vec::new();
        let fill =
            || -> Arc<dyn held_projection::Fill> { Arc::new(StoreFill::new(Arc::clone(store))) };
        match open_projection::<pending_messages::Pending>(fs, dir) {
            Ok(projection) => {
                match pending_messages::PendingMessages::stored(Some(fill()), projection) {
                    Ok(model) => kept.pending = Some(model),
                    Err(failed) => unopened.push(unopened_line(
                        <pending_messages::Pending as held_projection::Model>::NAME,
                        &failed,
                    )),
                }
            }
            Err(failed) => unopened.push(unopened_line(
                <pending_messages::Pending as held_projection::Model>::NAME,
                &failed,
            )),
        }
        match open_projection::<run_feed::Feed>(fs, dir) {
            Ok(projection) => match run_feed::RunFeed::stored(Some(fill()), projection) {
                Ok(model) => kept.run_feed = Some(model),
                Err(failed) => unopened.push(unopened_line(
                    <run_feed::Feed as held_projection::Model>::NAME,
                    &failed,
                )),
            },
            Err(failed) => unopened.push(unopened_line(
                <run_feed::Feed as held_projection::Model>::NAME,
                &failed,
            )),
        }
        (kept, unopened)
    }

    /// Every read model held, asked where it is behind.
    pub fn behindness(&self) -> Vec<Arc<dyn held_projection::Behindness>> {
        fn each<T: held_projection::Behindness + Clone + 'static>(
            model: &Option<T>,
        ) -> Option<Arc<dyn held_projection::Behindness>> {
            model
                .as_ref()
                .map(|model| Arc::new(model.clone()) as Arc<dyn held_projection::Behindness>)
        }
        [
            each(&self.board),
            each(&self.pending),
            each(&self.index),
            each(&self.trusts),
            each(&self.stations),
            each(&self.approvals),
            each(&self.timelines),
            each(&self.due),
            each(&self.checkouts),
            each(&self.launches),
            each(&self.run_feed),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Register each read model in `registry`, on its sources.
    fn register(self, registry: &mut Registry) {
        // The registrations are fixed here, so a failure is a bug of this
        // function, found by the first start.
        if let Some(board) = self.board {
            register_projector(
                registry,
                daemon_board::descriptor(),
                board,
                "the board registers",
            );
        }
        if let Some(pending) = self.pending {
            register_projector(
                registry,
                pending_messages::descriptor(),
                pending,
                "the pending messages register",
            );
        }
        if let Some(index) = self.index {
            register_projector(
                registry,
                session_index::descriptor(),
                index,
                "the session index registers",
            );
        }
        if let Some(trusts) = self.trusts {
            register_projector(
                registry,
                trust_index::descriptor(),
                trusts,
                "the trust index registers",
            );
        }
        if let Some(stations) = self.stations {
            register_projector(
                registry,
                station_index::descriptor(),
                stations,
                "the station index registers",
            );
        }
        if let Some(approvals) = self.approvals {
            register_projector(
                registry,
                pending_approvals::descriptor(),
                approvals,
                "the pending approvals register",
            );
        }
        if let Some(timelines) = self.timelines {
            register_projector(
                registry,
                session_timeline::descriptor(),
                timelines,
                "the session timelines register",
            );
        }
        if let Some(due) = self.due {
            register_projector(
                registry,
                held_projection::declared(scheduler_due::NAME),
                due,
                "the due alarms register",
            );
        }
        if let Some(launches) = self.launches {
            register_projector(
                registry,
                pending_launches::descriptor(),
                launches,
                "the pending launches register",
            );
        }
        if let Some(run_feed) = self.run_feed {
            register_projector(
                registry,
                run_feed::descriptor(),
                run_feed,
                "the run feed registers",
            );
        }
        if let Some(checkouts) = self.checkouts {
            register_projector(
                registry,
                library_checkout::descriptor(),
                checkouts,
                "the library checkouts register",
            );
        }
    }
}

/// The projection of the read model `M`, a SQLite file of its own under `dir`.
fn open_projection<M: held_projection::Model>(
    fs: &dyn file_system::Fs,
    dir: &std::path::Path,
) -> Result<Arc<dyn projection_ports::Projection>, projection_ports::ProjectionError> {
    let shape = M::SHAPE.ok_or_else(|| projection_ports::ProjectionError::Malformed {
        projection: M::NAME.to_string(),
        collection: String::new(),
        ext_err_txt: "the model declares no shape".to_string(),
    })?;
    let opened = projection_sqlite::SqliteProjection::open(fs, dir, M::NAME, shape)?;
    Ok(Arc::new(opened))
}

/// What the daemon says of a projection it could not keep.
fn unopened_line(name: &str, failed: &projection_ports::ProjectionError) -> String {
    format!("the projection of {name} is not kept, so it refolds from the store as it always did: {failed}")
}

/// `handler` registered on `registry` against its generated `descriptor`
/// (`proto/ctxloom/readmodels`). The registrations are fixed, so a failure is a bug found by the
/// first start.
fn register_projector(
    registry: &mut Registry,
    descriptor: angzarr_embedded::v1::ComponentDescriptor,
    handler: impl angzarr_embedded::ProjectorHandler + 'static,
    what: &str,
) {
    registry
        .described_projector(descriptor, handler)
        .unwrap_or_else(|failure| panic!("{what}: {failure:?}"));
}

/// The code of the cause a gap's upcast failure is reported under.
const FILL_UPCAST_FAILED: &str = "fill-upcast-failed";

/// A read model's gaps, read from the core's store and upcast as every other
/// reader of a stored stream is handed it: a gap fill is a main read path, so
/// an old-shape payload must reach the fold in its current shape.
struct StoreFill<S> {
    store: Arc<S>,
    /// Each upcasting domain's rules, the same constructors the core registers in
    /// [`InProcessCore::begin`]: the fill runs while the kernel resumes, before the
    /// registry's catalog can be reached, so it holds the rules rather than the
    /// catalog. A new upcaster belongs in both.
    upcasters: Vec<angzarr_embedded::Upcaster>,
}

impl<S> StoreFill<S> {
    fn new(store: Arc<S>) -> Self {
        StoreFill {
            store,
            upcasters: vec![session_upcaster(), library_upcaster()],
        }
    }
}

impl<S: Store + Send + Sync> held_projection::Fill for StoreFill<S> {
    fn pages<'a>(
        &'a self,
        cover: &'a angzarr_embedded::v1::Cover,
        from: u64,
        to: u64,
    ) -> angzarr_embedded::angzarr_ports::BoxFuture<
        'a,
        Result<Vec<angzarr_embedded::v1::EventPage>, StoreError>,
    > {
        Box::pin(async move {
            let stream = angzarr_embedded::StreamRef::try_from(cover)?;
            let pages = self.store.read(stream, from, Some(to)).await?.pages;
            let Some(upcaster) = self
                .upcasters
                .iter()
                .find(|upcaster| upcaster.aggregate() == cover.aggregate)
            else {
                return Ok(pages);
            };
            pages
                .into_iter()
                .map(|mut page| {
                    let Some(angzarr_embedded::v1::event_page::Body::Event(event)) = &page.body
                    else {
                        return Ok(page);
                    };
                    let upcast = upcaster.upcast_event(event).map_err(|error| {
                        StoreError::unreadable(
                            cover.clone(),
                            page.sequence.map_or(0, |at| at.sequence),
                            angzarr_embedded::angzarr_ports::Cause::new(
                                FILL_UPCAST_FAILED,
                                [(
                                    "error",
                                    angzarr_embedded::angzarr_ports::Arg::Str(error.to_string()),
                                )],
                            ),
                        )
                    })?;
                    page.body = Some(angzarr_embedded::v1::event_page::Body::Event(upcast));
                    Ok(page)
                })
                .collect()
        })
    }
}

/// The in-process core over one store.
pub struct InProcessCore<S>
where
    S: Store + Processed + ListStreams + Send + Sync + 'static,
{
    app: Arc<App<CoreStores<S>>>,
    edge: Arc<EmbeddedEdge<CoreStores<S>>>,
    store: Arc<S>,
}

/// Why a core's store was not closed: either is an error the run reports.
#[derive(Debug)]
pub enum Unclosed {
    /// Something outside the core still holds the store at the close: an
    /// edge leaked past the run's end, or a task still running with one.
    /// Never expected: everything the run made is consumed or joined before
    /// the close (see [`InProcessCore::close`]).
    StillHeld { holders: usize },
    /// The close failed.
    Failed(StoreError),
}

impl std::fmt::Display for Unclosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unclosed::StillHeld { holders } => write!(
                f,
                "the run's store is still held ({holders} holders past the run's end) and was not closed"
            ),
            Unclosed::Failed(e) => write!(f, "the run's store did not close: {e}"),
        }
    }
}

impl std::error::Error for Unclosed {}

impl InProcessCore<SqliteStore> {
    /// Close the core's store, once nothing else can hold it (ruling 131),
    /// and wait for it: when this returns its file holds every commit with
    /// no log beside it.
    ///
    /// The holders are let go first, each by a move: the edges the use
    /// cases took (`Runs::into_core`), and the hook listener's, whose stop
    /// (`HookListener::stop`, angzarr's `Running::shutdown_within`, ruling
    /// 140) ends every connection and returns only once every copy of its
    /// service, and so of the edge, is released; the read models a caller
    /// kept of those registered (`start_with`), each holding the store
    /// through its gap fill; then the core's own
    /// application and edge (the core is consumed). Only then is the store
    /// taken by value and closed. The runtime the core served on is not
    /// shut down for it: nothing it runs may still hold the store. A holder
    /// that does is [`Unclosed::StillHeld`], an error.
    pub async fn close(self) -> Result<(), Unclosed> {
        let InProcessCore { app, edge, store } = self;
        drop(edge);
        drop(app);
        let store = Arc::try_unwrap(store).map_err(|still| Unclosed::StillHeld {
            holders: Arc::strong_count(&still),
        })?;
        store.close().await.map_err(Unclosed::Failed)
    }
}

impl<S> InProcessCore<S>
where
    S: Store + Processed + ListStreams + Send + Sync + 'static,
{
    /// A CLI command's core over `store`: the sessions, runs, trust,
    /// library, approvals and scheduler aggregates registered; sessions and
    /// runs exposed to the network (the container bridge reaches them) and
    /// trust, library and approvals to loopback; the kernel's retries off, so
    /// a fact at the race cap is parked at once. No read model, no policy
    /// (no alarm consumer), and no resume at start (owner ruling
    /// 2026-11-16): the daemon's core alone pays for owed policy work.
    pub async fn start(store: S) -> InProcessCore<S> {
        InProcessCore::begin(store, |_| Projectors::default(), &[], Resume::Never).await
    }

    /// The daemon's core: [`InProcessCore::start`]'s, with the read models
    /// `projectors` builds (given the store it will keep) registered in its
    /// kernel (S32), every domain that arms alarms ([`ALARM_CONSUMERS`]),
    /// and the policy work its store owes resumed at start.
    pub async fn start_with(
        store: S,
        projectors: impl FnOnce(&Arc<S>) -> Projectors,
    ) -> InProcessCore<S> {
        InProcessCore::start_consuming(store, projectors, ALARM_CONSUMERS).await
    }

    /// [`InProcessCore::start_with`], `consumers` the domains that arm
    /// alarms (production's are [`ALARM_CONSUMERS`]; a test's its own).
    pub(crate) async fn start_consuming(
        store: S,
        projectors: impl FnOnce(&Arc<S>) -> Projectors,
        consumers: &[AlarmConsumer],
    ) -> InProcessCore<S> {
        InProcessCore::begin(store, projectors, consumers, Resume::AtStart).await
    }

    #[expect(clippy::disallowed_methods, reason = "the daemon is the one writer")]
    async fn begin(
        store: S,
        projectors: impl FnOnce(&Arc<S>) -> Projectors,
        consumers: &[AlarmConsumer],
        resumed: Resume,
    ) -> InProcessCore<S> {
        let store = Arc::new(store);
        let mut registry = Registry::new();
        projectors(&store).register(&mut registry);
        // The registrations are fixed here, so a failure is a bug of this
        // function, found by the first start.
        // Stored events are permanent: nothing rewrites a stream a past build
        // recorded, so each shape the domain has left is read through an
        // upcaster, by every reader of the stream at once (the aggregate's
        // load, each projector, each policy: angzarr applies a domain's
        // upcaster on all of them). The rules are `sessions::session_upcaster`'s;
        // this registration is where the next one belongs, never a decode
        // tolerance in a reader.
        sessions::register_session(&mut registry, SessionAggregate::default)
            .expect("the sessions aggregate registers");
        registry
            .upcast_with(sessions::SESSION_DOMAIN, session_upcaster())
            .expect("the sessions upcaster registers");
        sessions::register_name_claim(&mut registry, NameClaimAggregate::default)
            .expect("the session names aggregate registers");
        runs::register_run(&mut registry, RunAggregate::default)
            .expect("the runs aggregate registers");
        // A project's harp (S54): the project and its harp's claim.
        projects::register_project(&mut registry, ProjectAggregate::default)
            .expect("the projects aggregate registers");
        projects::register_project_name(&mut registry, ProjectNameAggregate::default)
            .expect("the project-names aggregate registers");
        // A project's trust (step 8 U1): the user's, on loopback alone.
        trust::register_trust(&mut registry, TrustAggregate::default)
            .expect("the trust aggregate registers");
        // A site's station attachment (S8b): epoch-fenced, lapsing like a run's
        // lease; written by the daemon's own edge, so it is exposed to nobody
        // until the gate admits a station (S7).
        station::register_station(&mut registry, StationAggregate::default)
            .expect("the station aggregate registers");
        // A library tree (step 10a U0): what the daemon observed of it, and
        // what it intends to change there; the daemon's and the user's, on
        // loopback alone.
        library_tree::register_library(&mut registry, LibraryAggregate::default)
            .expect("the library aggregate registers");
        registry
            .upcast_with(library_tree::LIBRARY_DOMAIN, library_upcaster())
            .expect("the library upcaster registers");
        // The user's own engine settings (P3): one stream, written by the
        // daemon's own edge alone, so it is exposed to nobody.
        user_settings::register_user_settings(
            &mut registry,
            user_settings::SettingsAggregate::default,
        )
        .expect("the user-settings aggregate registers");
        // The distillers' launches handed (rule 6, D28): one stream per
        // request id, written by the daemon's own edge alone, so it is
        // exposed to nobody.
        distill_runs::register_distill_run(
            &mut registry,
            distill_runs::DistillRunAggregate::default,
        )
        .expect("the distill-run aggregate registers");
        // Who views a library tree: written by the policies on the runs' and
        // the library's events alone, so it is exposed to nobody.
        tree_viewers::register_tree_viewers(
            &mut registry,
            tree_viewers::TreeViewersAggregate::default,
        )
        .expect("the tree-viewers aggregate registers");
        // The permission asks are held by their run; what is the core's own
        // here is the claim of an ask's name (step 8 U4, Q7).
        approvals::register_approval_name(&mut registry, approvals::ApprovalNameAggregate::default)
            .expect("the approval names aggregate registers");
        // The scheduler (step 8 U5a): its streams are written by policies
        // and the daemon's clock loop alone, so it is exposed to nobody.
        scheduler::register_scheduler(&mut registry, SchedulerAggregate::default)
            .expect("the scheduler aggregate registers");
        // The cross-domain policies, registered in one place.
        ctxloom_policies::register(&mut registry);
        for consumer in consumers {
            consumer(&mut registry);
        }
        let exposed = BTreeMap::from([
            (sessions::SESSION_DOMAIN.to_string(), Expose::Ip),
            (runs::RUN_DOMAIN.to_string(), Expose::Ip),
            (trust::TRUST_DOMAIN.to_string(), Expose::Loopback),
            (library_tree::LIBRARY_DOMAIN.to_string(), Expose::Loopback),
        ]);
        let retries = OnRetryable {
            max_retries: 0,
            max_race_runs: RACE_RUNS,
            initial_backoff: Duration::ZERO,
            multiplier: 1.0,
            max_backoff: Duration::ZERO,
            jitter: 0.0,
        };
        let stores = CoreStores {
            store: Arc::clone(&store),
            resumed,
        };
        let app = App::builder(stores, registry)
            .exposed(exposed.clone())
            .on_retryable(retries)
            // Captain ruling 2026-12-15, "Skip now, park later": a handler's own failure is
            // dead-lettered and its position moves on, as before angzarr's per-handler failure
            // settings. Angzarr's default is PARK, which would hold a stream at the failed event
            // and stall every ctxloom view of it; do not drop this line until parking is
            // adopted on purpose.
            .on_handler_failure(OnHandlerFailure::Skip)
            .spawn_on(Arc::new(angzarr_embedded_host::TokioSpawn::current()))
            .start()
            .await
            .expect("the application starts");
        let app = Arc::new(app);
        InProcessCore {
            edge: Arc::new(EmbeddedEdge::new(Arc::clone(&app), sample).exposed(exposed)),
            app,
            store,
        }
    }

    /// The application's own runtime conditions (shared): what the daemon
    /// watches for a store lost for good or a wedged writer.
    pub(crate) fn runtime_conditions(
        &self,
    ) -> angzarr_embedded::angzarr_ports::runtime_readiness::RuntimeConditions {
        self.app.runtime_conditions()
    }

    /// The edge the use cases take.
    pub fn edge(&self) -> Arc<EmbeddedEdge<CoreStores<S>>> {
        Arc::clone(&self.edge)
    }

    /// The store the application keeps its streams in: what a projector
    /// catches up from.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// The store, shared: a holder (the daemon's destroy, which purges
    /// it) that lets it go before the core is closed (ruling 131).
    pub fn store_handle(&self) -> Arc<S> {
        Arc::clone(&self.store)
    }

    /// How many hold the core's edge: the core itself, and every use case,
    /// listener or task still reaching the store through it (ruling 131's
    /// tests force a holder past the run's end and look).
    #[cfg(test)]
    pub(crate) fn edge_holders(&self) -> usize {
        Arc::strong_count(&self.edge)
    }

    /// The catalog of the registered domains, which a catch-up upcasts by.
    pub fn catalog(&self) -> &Catalog {
        self.app.registry().catalog()
    }

    /// The core, shared: what a one-shot the daemon hosts runs over (U4),
    /// on a thread of its own, beside the daemon's own use of it. Each copy
    /// holds the store, so every one is let go before the core is closed
    /// (ruling 131: the daemon waits for its one-shots to end first).
    pub fn share(&self) -> SharedCore<S> {
        SharedCore {
            app: Arc::clone(&self.app),
            edge: Arc::clone(&self.edge),
            store: Arc::clone(&self.store),
        }
    }
}

/// A copy of an [`InProcessCore`]: its application, edge and store, shared.
pub struct SharedCore<S>
where
    S: Store + Processed + ListStreams + Send + Sync + 'static,
{
    app: Arc<App<CoreStores<S>>>,
    edge: Arc<EmbeddedEdge<CoreStores<S>>>,
    store: Arc<S>,
}

impl<S> Clone for SharedCore<S>
where
    S: Store + Processed + ListStreams + Send + Sync + 'static,
{
    fn clone(&self) -> SharedCore<S> {
        SharedCore {
            app: Arc::clone(&self.app),
            edge: Arc::clone(&self.edge),
            store: Arc::clone(&self.store),
        }
    }
}

impl<S> SharedCore<S>
where
    S: Store + Processed + ListStreams + Send + Sync + 'static,
{
    pub fn edge(&self) -> Arc<EmbeddedEdge<CoreStores<S>>> {
        Arc::clone(&self.edge)
    }

    /// The store, shared: a holder that outlives a borrow of the core (a
    /// hosted session's wait on its commit signal).
    pub fn store_handle(&self) -> Arc<S> {
        Arc::clone(&self.store)
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn catalog(&self) -> &Catalog {
        self.app.registry().catalog()
    }

    /// The kernel the application runs, its settings the application's:
    /// what the daemon's scheduler sends its clock facts through.
    pub(crate) fn kernel(&self) -> Kernel<'_> {
        self.app.kernel()
    }
}

/// The destroy's purge, announced: `App::purge` runs the kernel's purge, which
/// folds the tombstone into every projector registered on the stream before
/// the call answers, as a commit's events are. Nothing else purges a stream
/// of this core: a store's own `Purge::purge` is heard by no projector.
#[cfg(feature = "purge")]
impl<S> sessions_application::Announcing for SharedCore<S>
where
    S: Store + Processed + ListStreams + angzarr_embedded::Purge + Send + Sync + 'static,
{
    async fn purge(
        &self,
        stream: angzarr_embedded::StreamRef<'_>,
        expected: u64,
    ) -> Result<u64, angzarr_embedded::Failure<std::convert::Infallible>> {
        self.app
            .purge(&stream.to_cover(), expected, &sample())
            .await
    }
}

#[cfg(test)]
#[path = "core_link.test.rs"]
mod tests;
