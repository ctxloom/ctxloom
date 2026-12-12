//! The launcher itself: the sweep at its start, then one round at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use agent_feed_port::{Gate, Recorded};
use angzarr_embedded::angzarr_ports::Changes;
use angzarr_embedded::v1::{Cover, DeliveryOutcome, Uuid};
use angzarr_embedded::{Catalog, CatchUp, Failure, Payload, Processed, ReadStore, Store};
use daemon_board::{run_text, Boards};
use pending_launches::{PendingLaunch, PendingLaunches, StartedRun};
use pending_messages::PendingMessages;
use run_ports::{ChildControl, Edge, RunnerLauncher};

use crate::lease::root_of;
use crate::unlaunched::Unlaunched;
use runs::{RunEvent, RunMode};
use runs_application::{EnqueueError, EnqueueRequest, Enqueuer, Facts, Identity, RunnerFact};
use session_index::SessionIndexes;
use session_policies::{plan, RunAt, Scene, Sent, Step};
use sessions::{Delivery, SessionEvent};

use crate::one_shot::{OneShots, STOP_SIGNAL};
use crate::ports::{
    ChildHomes, ChildInputs, ChildPlans, ChildWorkspaces, Ears, HostedEngine, Monotonic,
};
use run_launcher::{LostRun, Released, Releases, Swept};

/// How long an ended child has to exit before its tree is stopped.
const END_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Why a hosted child's incarnation ends when its run was asked to stop
/// (S19's `session stop`): told to its owner as the run's end.
const STOPPED: &str = "stopped";

use daemon_api_contract::HAND_OVER_PERIOD;

/// Where the daemon is, as a child it hosts is told: ctxloom's home, the
/// directory of the running program (its engine's `PATH` leads with it, so
/// a hook's bare `ctxloom` resolves), the operating system's name (how that
/// `PATH` is joined) and the user's own home (what a `session_home: host`
/// engine is given). A child is told no listener: its hooks find the daemon
/// by its discovery file and present the user bearer (slice 4 U7).
#[derive(Clone, Debug)]
pub struct Place {
    pub home: String,
    pub program_dir: Option<String>,
    pub os: String,
    pub user_home: Option<String>,
}

/// The read models the daemon plans from, each the same fold its kernel
/// runs inline (S32): handed in by the root, which registered them.
#[derive(Clone, Default)]
pub struct Folds {
    pub board: Boards,
    pub pending: PendingMessages,
    pub index: SessionIndexes,
    /// The trusts given (step 8 U1): what `GetTrust` and `ListTrusts`
    /// read.
    pub trusts: trust_index::TrustIndexes,
    /// The permission asks (step 8 U4): what the approvals calls read.
    pub approvals: pending_approvals::PendingApprovals,
    /// Each session's timeline: what `ctxloom top`'s log reads.
    pub timelines: session_timeline::SessionTimelines,
    /// The library trees as last observed (step 10a U0): what a read
    /// reconciles against and answers each resource's etag from (U2).
    pub checkouts: library_checkout::LibraryCheckouts,
    /// The runs owed a runner and the runs started and not ended: what the
    /// runner reads for the leases, the sweep, the adoption and its idle
    /// count.
    pub launches: pending_launches::PendingLaunches,
    /// The sites' station attachments: what the station lapse watch reads.
    pub stations: station_index::StationIndexes,
}

/// A child the daemon hosts: its run, the runner's identity and its control.
/// Its run is held by the daemon's lease, which the daemon renews each round.
pub(crate) struct Hosted {
    pub(crate) at: RunAt,
    who: Identity,
    pub(crate) control: Box<dyn ChildControl>,
    /// The checkout it works in, let go WIP-safe once it exits (s4-Q11).
    checkout: Option<Placed>,
    /// The ids its engine took and only HELD behind a turn in flight: not
    /// fed (no fed record), and not sent again while held. The engine
    /// writing one says so itself (its turn starts); the engine exiting with
    /// one held leaves it unfed, so the run's end gives it back. Each by the
    /// done key of the buffered turn it was held in, which its runner's
    /// refusal undoes.
    pub(crate) held: BTreeMap<String, String>,
    /// Its runner records what its engine takes, so the daemon's feed
    /// records nothing for it; a child the daemon hosts itself is recorded
    /// fed by the feed, before each send.
    pub(crate) runner: bool,
    /// What the feed recorded fed and its engine refused, as entries of the
    /// messages left to send: the buffer no longer holds them, so the next
    /// round sends them first.
    pub(crate) owed: Vec<pending_messages::Unfed>,
}

/// A hosted child's checkout: where the launch placed it, what it wrote
/// there, and the workspaces that let it go.
struct Placed {
    checkout: isolation_ports::Checkout,
    files: Vec<String>,
    workspaces: Arc<dyn isolation_ports::Workspaces + Send + Sync>,
}

impl Placed {
    /// Let the checkout go WIP-safe (owner ruling 2026-11-12, Q2): the
    /// files the launch placed taken out, then a clean one removed (its
    /// branch with it when merged), one holding work left, never forced.
    fn release(&self) -> isolation_ports::Removal {
        self.workspaces
            .remove_files(&self.checkout.path, &self.files);
        self.workspaces
            .remove(&self.checkout.repo_dir, &self.checkout.path)
    }
}

/// Why a titler's hand-off could not be opened: the code its failure is
/// recorded under.
const HAND_OFF_UNREADABLE: &str = "title-hand-off-unreadable";
/// The reason of a failed titler attempt whose run was lost with no answer.
const TITLE_RUN_LOST: &str = "title-run-lost";
/// The reason of a failed titler attempt handed and never launched.
const TITLE_LAUNCH_LOST: &str = "title-launch-lost";

/// What a step came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// It took effect: not again in this process.
    Done,
    /// It was refused: again once the store changed.
    Refused,
    /// It could not be taken now: again next round.
    Again,
}

/// The child a start hosts: its name, its engine, its project and the
/// engine's own session it resumes (none: a new conversation).
pub(crate) struct Child<'a> {
    pub(crate) harp: &'a str,
    pub(crate) engine: &'a str,
    pub(crate) project_dir: &'a str,
    pub(crate) resume: Option<String>,
}

/// What a child's spawn is told beside its plan.
struct Spawn<'a> {
    project_id: &'a str,
    at: &'a RunAt,
    harp: &'a str,
    name: &'a str,
    project_dir: &'a str,
    resume: Option<String>,
    workspace: run_launcher::Workspace,
    workspaces: Option<&'a dyn isolation_ports::Workspaces>,
}

/// A child's plan: what it is hosted with, the workspace axis its agent
/// works on, and the agent it was planned for (its checkout's name).
struct Planned {
    hosted: run_application::HostedChild,
    axis: String,
    agent: String,
    /// What its plan draws on (step 10c U13): recorded on its session once
    /// its run is enqueued.
    loadout: runs::Loadout,
}

impl std::ops::Deref for Planned {
    type Target = run_application::HostedChild;

    fn deref(&self) -> &run_application::HostedChild {
        &self.hosted
    }
}

/// A child enqueued, to start: its engine, its plan, its hand-off and the
/// locks it holds.
struct Ready {
    engine: HostedEngine,
    child: Planned,
    handed: ChildInputs,
}

/// What a hosted child holds for its life.
struct Locks {
    checkout: Option<Placed>,
}

/// The release of a lost run's checkout (OD-19): only one under ctxloom's
/// own `worktrees` (a scratch checkout of a session's), never the project
/// or anything else; WIP-safe through the project's workspaces.
struct LostCheckouts {
    workspaces: Arc<dyn ChildWorkspaces>,
    /// ctxloom's home: a checkout of its own names its project
    /// (`isolation_ports::checkout_project`).
    home: std::path::PathBuf,
}

impl Releases for LostCheckouts {
    fn release(&self, swept: &Swept) -> Released {
        let path = std::path::Path::new(&swept.workspace);
        let project = isolation_ports::checkout_project(&self.home, path);
        let (Some(project_id), false) = (project, swept.project_dir.is_empty()) else {
            return Released::Nothing;
        };
        let workspaces = self.workspaces.of(&project_id, &swept.project_dir, None);
        match workspaces.remove(&swept.project_dir, &swept.workspace) {
            isolation_ports::Removal::Removed => Released::Removed(swept.workspace.clone()),
            isolation_ports::Removal::Left(why) => Released::Left {
                path: swept.workspace.clone(),
                why,
            },
        }
    }
}

/// Why a child is not started.
pub(crate) mod errmsg {
    pub const NO_CONTAINER_LAUNCHER: &str =
        "its session runs in a container and this daemon starts none";
    pub const BOOTSTRAP_UNRECORDED: &str =
        "its runner's bootstrap token could not be recorded on its run";
}

/// Mint a bootstrap token for `run`, its digest recorded on the run first so
/// the runner gate admits its holder's exchange whenever it dials. The one
/// mechanism a driven child's runner and a terminal run's client both take
/// their token from.
pub async fn record_bootstrap<E: Edge>(
    edge: &E,
    tokens: &dyn run_ports::TokenSource,
    run: &angzarr_embedded::v1::Uuid,
) -> Result<run_ports::Token, String> {
    let token = tokens.mint();
    let book = runs_application::credential_book(
        run,
        runs::CredentialKind::Bootstrap,
        token.digest().as_bytes(),
    );
    match edge.handle(book).await {
        Ok(_) | Err(Failure::Projection { .. } | Failure::Downstream { .. }) => Ok(token),
        Err(other) => Err(format!("{}: {other:?}", errmsg::BOOTSTRAP_UNRECORDED)),
    }
}

/// A child's start: its engine, started in this process, or the runner
/// spawned to host it.
enum Spawned {
    Engine(run_ports::StartedChild),
    /// A runner, told what the daemon has for its child down `streams`.
    Runner {
        pid: u32,
        streams: Arc<dyn crate::RunnerStreams>,
    },
}

impl Spawned {
    /// The process its engine runs under.
    fn pid(&self) -> u32 {
        match self {
            Spawned::Engine(started) => started.control.pid(),
            Spawned::Runner { pid, .. } => *pid,
        }
    }
}

/// A child that was not started: its words, and the cause as a code and args
/// when it has one (a launch that prepared nothing), for the run's end.
struct NotSpawned {
    detail: String,
    diagnosis: runs::RunDiagnosis,
}

impl From<String> for Box<NotSpawned> {
    fn from(detail: String) -> Self {
        Box::new(NotSpawned {
            detail,
            diagnosis: runs::RunDiagnosis::default(),
        })
    }
}

/// The start-up's stopwatch: each lap is the time on the daemon's clock since
/// the last one, said as `start-up: <step> took <n> ms`. A daemon with no
/// clock says nothing: the core reads none of its own.
struct Lap {
    clock: Option<Arc<dyn Monotonic>>,
    last: Option<std::time::Duration>,
}

impl Lap {
    fn begin(clock: Option<Arc<dyn Monotonic>>) -> Lap {
        let last = clock.as_ref().map(|clock| clock.now());
        Lap { clock, last }
    }

    fn said(&mut self, say: &mut Box<dyn FnMut(&str) + Send>, step: &str) {
        let (Some(clock), Some(last)) = (&self.clock, self.last) else {
            return;
        };
        let now = clock.now();
        say(&format!(
            "start-up: {step} took {} ms",
            now.saturating_sub(last).as_millis()
        ));
        self.last = Some(now);
    }
}

/// The daemon's launcher over the one store's edge `E`.
pub struct Daemon<E: Edge> {
    pub(crate) edge: Arc<E>,
    engines: Vec<HostedEngine>,
    plans: Box<dyn ChildPlans>,
    sealing: Arc<dyn run_ports::Sealing>,
    pub(crate) homes: Box<dyn ChildHomes>,
    ears: Box<dyn Ears>,
    /// This daemon as a lease holder (`daemon:<pid>`)
    /// and how long its leases last.
    pub(crate) holder: String,
    pub(crate) lease_seconds: u32,
    /// Which frontends are alive (their renewals reach it); none, no lease
    /// is judged by it.
    pub(crate) liveness: Option<Arc<crate::Liveness>>,
    /// Which stations are alive, keyed `station:<site>:<epoch>` (their
    /// renewals reach it); none, no attachment is judged by it.
    pub(crate) station_liveness: Option<Arc<crate::Liveness>>,
    place: Place,
    pub(crate) say: Box<dyn FnMut(&str) + Send>,
    pub(crate) board: CatchUp<Boards>,
    pub(crate) pending: CatchUp<PendingMessages>,
    index: CatchUp<SessionIndexes>,
    trusts: CatchUp<trust_index::TrustIndexes>,
    pub(crate) stations: CatchUp<station_index::StationIndexes>,
    approvals: CatchUp<pending_approvals::PendingApprovals>,
    timelines: CatchUp<session_timeline::SessionTimelines>,
    checkouts: CatchUp<library_checkout::LibraryCheckouts>,
    /// What each live session is owed (step 10c U13 rework), its
    /// positions in the store; none until [`Daemon::owing`].
    pub(crate) launches: CatchUp<PendingLaunches>,
    pub(crate) hosted: BTreeMap<String, Hosted>,
    pub(crate) done: BTreeSet<String>,
    /// Steps refused this time round: tried again once the store changes.
    refused: BTreeSet<String>,
    /// The steps whose failure was said already (once, not each round).
    pub(crate) complained: BTreeSet<String>,
    /// Where a child's program is found (`RunnerLauncher::find_program`:
    /// PATHEXT's on Windows); none, it is started as named.
    finder: Option<Arc<dyn RunnerLauncher>>,
    /// Starts a child whose session was minted on a container runtime; none,
    /// such a child is refused and never started on the host.
    contained: Option<Arc<dyn RunnerLauncher>>,
    /// Removes the containers a lost run left, in the start-up sweep and the
    /// reaper, before a re-host can meet them.
    pub(crate) container_releases: Option<Arc<dyn isolation_ports::ContainerReleases>>,
    /// The one-shots it hosts (U4), shared with its API; none, it hosts
    /// none.
    one_shots: Option<Arc<OneShots>>,
    /// The one-shots a stop was asked of (a drain's period passed), once each.
    pub(crate) asked_to_stop: BTreeSet<String>,
    /// What a start's flush could not deliver of the hold of a run it gave a
    /// grace, by session: said when that run's lease lapses and it ends
    /// without it.
    pub(crate) unflushed: BTreeMap<String, String>,
    /// Where a distill whose write was owed at a start is written; none,
    /// none is. The write of a run being hosted is its host's.
    distilling: Option<Arc<dyn crate::Distilling>>,
    /// What hosts a session's titler; none, none is titled.
    titling: Option<Arc<dyn crate::TitleHosting>>,
    /// Where a child works (s4-Q11); none, every child in its project.
    workspaces: Option<Arc<dyn ChildWorkspaces>>,
    /// Whether it hands what it hosts over to the next daemon (OD-3
    /// extended, s4-Q4): asked to drain ([`Daemon::hand_over`]).
    handing_over: bool,
    /// The runs of the children it ended to hand them over: each one's
    /// incarnation ends `drained` at its exit.
    drained: BTreeSet<String>,
    /// The runs whose stop was asked (S19's `session stop`) and whose
    /// engine this daemon ended for it: their exit ends them `stopped`.
    stopping: BTreeSet<String>,
    /// The runs whose session was closed and whose engine this daemon ended
    /// for it: their exit ends them `closed`.
    closing: BTreeSet<String>,
    /// The runs whose engine this daemon ended to restart it (step 10e
    /// Stage 2a): their exit ends them `restarted`. In memory only: a daemon
    /// that dies between the end and the exit finds the restart still owed
    /// in the session's stream, which is what it acts on.
    restarting: BTreeSet<String>,
    /// Its clock (OD-54), which times a hand-over's period; none, a busy
    /// child is waited for until its turn ends.
    pub(crate) clock: Option<Arc<dyn Monotonic>>,
    /// Whether a round has run since it started: the first is timed.
    ticked: bool,
    /// The wall clock a titler's backoff is measured on; none, the epoch
    /// (no backoff passes).
    dated: Option<Arc<dyn crate::WallClock>>,
    /// The wall-clock instant this daemon started (when it was given its
    /// wall clock): the evidence a lease's lapse is fenced by, so a holder
    /// this daemon has not heard from is given a full lease time from here.
    pub(crate) started: Option<angzarr_embedded::Timestamp>,
    /// How long a hand-over waits for a busy child ([`HAND_OVER_PERIOD`]).
    hand_over_period: std::time::Duration,
    /// When its hand-over began, on its clock.
    hand_over_began: Option<std::time::Duration>,
    /// Whether the busy children were given the drain's guidance (once, at
    /// the hand-over's first round).
    guided_once: bool,
    /// The guidance given each busy child, by its run: its message's id.
    guided: BTreeMap<String, String>,
    /// The runs it adopted at its start (a daemon dying under a live TUI,
    /// owner 2026-11-14): another daemon's, their owner alive; their end
    /// path is this daemon's ([`crate::adopt`]).
    pub(crate) adopted: BTreeMap<String, crate::adopt::Adopted>,
    /// What delivers a judged run's session's hold at the start, before
    /// the sweep judges it (OD-59 (2), the named exception,
    /// [`crate::StartHolds`]); none, nothing is delivered.
    start_holds: Option<Arc<dyn crate::StartHolds>>,
    /// What hosts its driven children under runners (`hosting: runner`);
    /// none, it hosts them itself.
    runners: Option<RunnerHosting>,
}

/// The daemon's driven children hosted under runners: what spawns them, and
/// what mints each runner's bootstrap token.
struct RunnerHosting {
    hosts: Arc<dyn crate::RunnerHosts>,
    tokens: Arc<dyn run_ports::TokenSource>,
}

/// The ports a [`Daemon`] is built over.
pub struct Ports<E: Edge> {
    pub edge: Arc<E>,
    pub engines: Vec<HostedEngine>,
    pub plans: Box<dyn ChildPlans>,
    /// Opens what a launch's record holds sealed (a child's environment):
    /// the daemon's own key.
    pub sealing: Arc<dyn run_ports::Sealing>,
    pub homes: Box<dyn ChildHomes>,
    pub ears: Box<dyn Ears>,
    /// The holder id of this daemon (`daemon:<pid>`) and the time its leases
    /// last.
    pub holder: String,
    pub lease_seconds: u32,
    pub place: Place,
    pub folds: Folds,
    /// The daemon's log.
    pub say: Box<dyn FnMut(&str) + Send>,
}

/// A message's delivery as a child takes it: one to one.
pub(crate) fn child_delivery(message: Delivery) -> agent_feed_port::MessageDelivery {
    match message {
        Delivery::Wake => agent_feed_port::MessageDelivery::Wake,
        Delivery::Steer => agent_feed_port::MessageDelivery::Steer,
        Delivery::Urgent => agent_feed_port::MessageDelivery::Urgent,
        Delivery::Interrupt => agent_feed_port::MessageDelivery::Interrupt,
    }
}

/// The id of the owner a child's mint names, if it names one.
fn owner_of(mint: &sessions::MintSession) -> Option<&str> {
    mint.owner.as_ref().map(|owner| owner.session.as_str())
}

/// What a start-up flush did not deliver, as the log says it.
fn not_whole(flushed: &crate::HoldFlushed) -> String {
    let mut parts = Vec::new();
    if flushed.set_aside > 0 {
        parts.push(format!("{} set aside", flushed.set_aside));
    }
    if let Some(why) = &flushed.left {
        parts.push(format!("left held: {why}"));
    }
    parts.join("; ")
}

/// Whether a catch-up's step handed anything.
fn handed(step: &Result<Option<angzarr_embedded::Caught>, angzarr_embedded::KernelError>) -> bool {
    matches!(step, Ok(Some(caught)) if !caught.handed().is_empty())
}

/// Whether either catch-up was handed anything: the store changed.
// Equivalent under `&&`: the board and the pending messages fold the same
// sources (sessions, runs), so either is handed a book exactly when the
// other is.
#[cfg_attr(test, mutants::skip)]
fn any_handed(board: bool, pending: bool) -> bool {
    board || pending
}

impl<E: Edge + 'static> Daemon<E> {
    pub fn new(ports: Ports<E>) -> Daemon<E> {
        let Ports {
            edge,
            engines,
            plans,
            sealing,
            homes,
            ears,
            holder,
            lease_seconds,
            place,
            folds,
            say,
        } = ports;
        Daemon {
            edge,
            engines,
            plans,
            sealing,
            homes,
            ears,
            holder,
            lease_seconds,
            liveness: None,
            station_liveness: None,
            place,
            say,
            board: daemon_board::caught_up(folds.board),
            pending: pending_messages::caught_up(folds.pending),
            index: session_index::SessionIndex::caught_up(folds.index),
            trusts: trust_index::caught_up(folds.trusts),
            stations: station_index::caught_up(folds.stations),
            approvals: pending_approvals::caught_up(folds.approvals),
            timelines: session_timeline::caught_up(folds.timelines),
            checkouts: library_checkout::caught_up(folds.checkouts),
            launches: pending_launches::caught_up(folds.launches),
            hosted: BTreeMap::new(),
            done: BTreeSet::new(),
            refused: BTreeSet::new(),
            complained: BTreeSet::new(),
            finder: None,
            contained: None,
            container_releases: None,
            one_shots: None,
            asked_to_stop: BTreeSet::new(),
            unflushed: BTreeMap::new(),
            workspaces: None,
            handing_over: false,
            drained: BTreeSet::new(),
            stopping: BTreeSet::new(),
            closing: BTreeSet::new(),
            restarting: BTreeSet::new(),
            clock: None,
            ticked: false,
            dated: None,
            started: None,
            hand_over_period: HAND_OVER_PERIOD,
            hand_over_began: None,
            guided_once: false,
            guided: BTreeMap::new(),
            adopted: BTreeMap::new(),
            start_holds: None,
            runners: None,
            distilling: None,
            titling: None,
        }
    }

    /// The daemon, hosting its driven children under runners (`hosting:
    /// runner`): each child's runner spawned by `hosts` with a bootstrap token
    /// `tokens` mints, its control a [`crate::RunnerChild`] over their
    /// streams. Without it, the daemon starts each child's engine itself.
    pub fn hosting_runners(
        mut self,
        hosts: Arc<dyn crate::RunnerHosts>,
        tokens: Arc<dyn run_ports::TokenSource>,
    ) -> Daemon<E> {
        self.runners = Some(RunnerHosting { hosts, tokens });
        self
    }

    /// The daemon, writing at its start each distill run whose answer is
    /// recorded and whose write was never made (its host died between the two)
    /// through `distilling`: under the key the host writes it by, so a write
    /// made once is not made twice.
    pub fn distilling(mut self, distilling: Arc<dyn crate::Distilling>) -> Daemon<E> {
        self.distilling = Some(distilling);
        self
    }

    /// The daemon, hosting a titler through `titling` for each live session
    /// the board lists as owed a generated title.
    pub fn titling(mut self, titling: Arc<dyn crate::TitleHosting>) -> Daemon<E> {
        self.titling = Some(titling);
        self
    }

    /// The titler of `owed`'s attempt, hosted without waiting for it: its run
    /// is the record, and the board no longer lists the attempt once it is
    /// enqueued. Its launch refused, the refusal is recorded on the session
    /// as that attempt's failure, typed. A needs-change failure whose inputs
    /// are unchanged is left for a later round: nothing it depends on moved.
    async fn host_title(&mut self, owed: &daemon_board::TitleOwed) -> Taken {
        let (Some(titling), Some(one_shots)) = (self.titling.clone(), self.one_shots.clone())
        else {
            return Taken::Done;
        };
        // What the titled session's own launch recorded; a session no launch
        // recorded hands it nothing, and the daemon's environment is never
        // its own.
        let host = match self.child_inputs(&owed.session, None) {
            Ok(handed) => titling.host_request(owed, &handed),
            Err(_) => crate::TitleHost::Declined(session_policies::TitleFailure {
                reason: HAND_OFF_UNREADABLE.to_string(),
                kind: sessions::TitleFailureKind::NeedsChange,
                inputs: HAND_OFF_UNREADABLE.to_string(),
            }),
        };
        let unchanged = |inputs: &str| {
            owed.needs_change_since
                .as_deref()
                .is_some_and(|was| was == inputs)
        };
        match host {
            crate::TitleHost::Skip => Taken::Done,
            crate::TitleHost::Host { request, inputs } => {
                if unchanged(&inputs) {
                    return Taken::Again;
                }
                // Recorded BEFORE the launch (rule 6, D28): only a first
                // recording is the right to launch, a DUPLICATE launches
                // nothing, and a daemon that dies after the one-shot answered
                // and before the answer was recorded launches no second one.
                match self.hand_title(owed).await {
                    Ok(Some(handed)) => {
                        one_shots.start(handed, *request);
                        Taken::Done
                    }
                    Ok(None) => Taken::Done,
                    Err(taken) => taken,
                }
            }
            crate::TitleHost::Declined(failure) => {
                if unchanged(&failure.inputs) {
                    return Taken::Again;
                }
                let purpose = runs::TitlePurpose {
                    session: owed.session.clone(),
                    project_id: owed.project_id.clone(),
                    retitle: owed.retitle.clone(),
                    attempt: owed.attempt,
                    inputs: failure.inputs.clone(),
                };
                match session_policies::title_failed(&purpose, &failure) {
                    Some(fact) => self.send(&Sent::from(fact)).await,
                    None => Taken::Done,
                }
            }
        }
    }

    /// Record that `owed`'s titler launch is handed, keyed
    /// `title-run:<session>:<retitle>:<attempt>`: the token to launch when
    /// this was the first recording, none for a DUPLICATE (or a session with
    /// nothing to record it on), `Err` when the record was not made and the
    /// attempt stays owed.
    async fn hand_title(
        &mut self,
        owed: &daemon_board::TitleOwed,
    ) -> Result<Option<Recorded>, Taken> {
        let Some(cover) = session_policies::session_cover(&owed.session) else {
            return Ok(None);
        };
        let fact = sessions::RecordOneShotHanded {
            retitle: owed.retitle.clone(),
            attempt: owed.attempt,
        };
        let key = sessions::title_run_key(&owed.session, &owed.retitle, owed.attempt);
        match self
            .edge
            .handle(sessions::fact_book(cover, &fact, &key))
            .await
        {
            Ok(answered) => Ok(Recorded::answered(Gate::OneShotHanded, answered.delivery)),
            Err(failure) => {
                if self.complained.insert(key.clone()) {
                    (self.say)(&format!("{key} failed: {failure:?}"));
                }
                Err(Taken::Again)
            }
        }
    }

    /// The titler attempts asked and lost (a run that ended with no answer
    /// for want of a daemon), each recorded as a failed attempt, retryable:
    /// retried under the backoff and the cap, never launched again at once
    /// (D28). Whether any was.
    async fn record_lost_titles(&mut self) -> bool {
        let lost = self.board.projector().board().titles_lost();
        self.record_title_losses(lost, TITLE_RUN_LOST).await
    }

    /// At the start, before this daemon hosts anything: each distill run the
    /// board lists as answered and not written (its host died after the answer
    /// and before the write) is written now, as its host would have, under the
    /// run's own key, so the write is made once whoever makes it.
    async fn write_owed_distills(&mut self) {
        let Some(distilling) = self.distilling.clone() else {
            return;
        };
        for owed in self.board.projector().board().distills_owed() {
            let name = owed.run.clone();
            let due = run_control::DistillDue {
                run: owed.run,
                session: owed.session,
                purpose: owed.purpose,
                answer: owed.answer,
            };
            if let Err(why) = distilling.write(due).await {
                if self.complained.insert(format!("distill:{name}")) {
                    (self.say)(&format!("a distill's write not made: {why}"));
                }
            }
        }
    }

    /// At the start, before this daemon has launched anything: a titler
    /// attempt handed that no run was ever enqueued for (the daemon died
    /// between the record and the launch) is a failed attempt.
    async fn record_unrun_titles(&mut self) {
        let unrun = self.board.projector().board().titles_handed_unrun();
        self.record_title_losses(unrun, TITLE_LAUNCH_LOST).await;
    }

    async fn record_title_losses(
        &mut self,
        lost: Vec<daemon_board::TitleLost>,
        reason: &str,
    ) -> bool {
        let mut busy = false;
        for attempt in lost {
            let purpose = runs::TitlePurpose {
                session: attempt.session,
                project_id: attempt.project_id,
                retitle: attempt.retitle,
                attempt: attempt.attempt,
                inputs: String::new(),
            };
            let failure = session_policies::TitleFailure {
                reason: reason.to_string(),
                kind: sessions::TitleFailureKind::Retryable,
                inputs: String::new(),
            };
            if let Some(fact) = session_policies::title_failed(&purpose, &failure) {
                busy = true;
                self.send(&Sent::from(fact)).await;
            }
        }
        busy
    }

    /// The titler runs the board lists as answered and not yet written:
    /// each answer offered to its session as a suggested title (the session
    /// decides), then recorded on the run as dealt with. A suggestion not
    /// delivered leaves the run due. A run lost with no answer is recorded as
    /// a failed attempt first. Whether any was due.
    async fn write_titles(&mut self) -> bool {
        let mut busy = self.record_lost_titles().await;
        let due = self.board.projector().board().titles_due();
        for title in due {
            let Some((suggest, written)) = session_policies::title_written(&title) else {
                if self.complained.insert(format!("title:{}", title.run)) {
                    (self.say)(&format!("a title's answer not offered: {}", title.run));
                }
                continue;
            };
            busy = true;
            if let Some(suggest) = suggest {
                if matches!(self.send(&Sent::from(suggest)).await, Taken::Again) {
                    continue;
                }
            }
            self.send(&Sent::from(written)).await;
        }
        busy
    }

    /// The daemon, its start-up sweep delivering, through `holds`, the hold
    /// of each session whose run it judges, before it judges it (OD-59 (2):
    /// the ONE named exception to "the daemon never reads a hold").
    pub fn flushing_at_start(mut self, holds: Arc<dyn crate::StartHolds>) -> Daemon<E> {
        self.start_holds = Some(holds);
        self
    }

    /// The daemon, measuring a titler's backoff on `clock`, and started at the
    /// instant it reads: the evidence its lease lapses carry.
    pub fn dated(mut self, clock: Arc<dyn crate::WallClock>) -> Daemon<E> {
        self.started = Some(clock.now());
        self.dated = Some(clock);
        self
    }

    /// The daemon, ending the run of each frontend `liveness` has not heard
    /// from within its lease's time, and recording the lapse of each station
    /// attachment it has not heard from within its time (by a liveness of
    /// its own on the same clock: each forgets what it is not handed).
    pub fn keeping_liveness(mut self, liveness: Arc<crate::Liveness>) -> Daemon<E> {
        self.station_liveness = Some(Arc::new(liveness.sibling()));
        self.liveness = Some(liveness);
        self
    }

    /// The daemon, recording the lapse of each station attachment
    /// `liveness` has not heard from within its time, and judging no
    /// frontend's lease by it.
    pub fn keeping_station_liveness(mut self, liveness: Arc<crate::Liveness>) -> Daemon<E> {
        self.station_liveness = Some(liveness);
        self
    }

    /// The daemon, timing a hand-over's period by `clock` (OD-54).
    pub fn clocked(mut self, clock: Arc<dyn Monotonic>) -> Daemon<E> {
        self.clock = Some(clock);
        self
    }

    /// The daemon, waiting `period` for a busy child before it hands it over
    /// anyway (default [`HAND_OVER_PERIOD`]; a test's is short).
    pub fn handing_over_within(mut self, period: std::time::Duration) -> Daemon<E> {
        self.hand_over_period = period;
        self
    }

    /// Wait `period` from the hand-over's start, from now on: the drain in
    /// progress honours a timeout changed while it runs (owner, 2026-11-15:
    /// the root reads `daemon.drain_timeout` again at each round).
    pub fn hand_over_within(&mut self, period: std::time::Duration) {
        self.hand_over_period = period;
    }

    /// How long a hand-over waits for a busy child (the period it was last
    /// told).
    pub fn hand_over_period(&self) -> std::time::Duration {
        self.hand_over_period
    }

    /// The daemon, placing each child where its agent's `workspace` says
    /// (s4-Q11) through `workspaces`, and letting a lost child's checkout
    /// go at its start's sweep (OD-19).
    pub fn placing(mut self, workspaces: Arc<dyn ChildWorkspaces>) -> Daemon<E> {
        self.workspaces = Some(workspaces);
        self
    }

    /// The daemon, hosting the one-shots of `one_shots` (U4): counted as
    /// what it hosts, stopped when their run's stream asks
    /// ([`Daemon::tick`]'s stop step), and ended with its children.
    pub fn hosting_one_shots(mut self, one_shots: Arc<OneShots>) -> Daemon<E> {
        self.one_shots = Some(one_shots);
        self
    }

    /// The daemon, finding each child's program (the one launch's step 4,
    /// T10) and starting it on the pipes `finder` hands over
    /// (`RunnerLauncher::start_child`). Without one no child starts.
    pub fn finding(mut self, finder: Arc<dyn RunnerLauncher>) -> Daemon<E> {
        self.finder = Some(finder);
        self
    }

    /// The daemon, starting a child whose session was minted on a container
    /// runtime through `contained` (`RunnerLauncher::start_child`) and never
    /// through the host's launcher. Without one such a child is refused.
    pub fn containing(mut self, contained: Arc<dyn RunnerLauncher>) -> Daemon<E> {
        self.contained = Some(contained);
        self
    }

    /// The daemon, removing through `containers` the containers a lost run
    /// left when it sweeps.
    pub fn removing(
        mut self,
        containers: Arc<dyn isolation_ports::ContainerReleases>,
    ) -> Daemon<E> {
        self.container_releases = Some(containers);
        self
    }

    /// Hand what it hosts over to the next daemon (OD-54; `ctxloom daemon stop`, a SIGTERM):
    /// from its next round on it starts no child and delivers no message
    /// but the drain's guidance, and each child it hosts with no turn in
    /// flight is ended, its incarnation ended `drained` and its hand-off
    /// kept, so the next daemon re-hosts it (cause `drain`) resuming its
    /// conversation. A busy child is steered with the guidance (OD-54) and
    /// ended at its turn's end, or, still busy once the hand-over's period
    /// has passed on its clock, ended anyway, its turn cut. Its one-shots
    /// finish their turn, or, still running once the period has passed,
    /// are stopped as [`Daemon::end_all`] stops one (U8c).
    pub fn hand_over(&mut self) {
        self.handing_over = true;
        self.hand_over_began = self.clock.as_ref().map(|clock| clock.now());
    }

    /// How many runs it hosts now: its children and its one-shots.
    pub fn hosting(&self) -> usize {
        self.hosted.len() + self.one_shots.as_ref().map_or(0, |o| o.hosting())
    }

    /// Whether a child it hosts has a turn in flight (its run holds a turn
    /// queued and not ended), as its board says.
    pub fn in_flight(&self) -> bool {
        let board = self.board.projector().board();
        self.hosted.values().any(|hosted| {
            board
                .run(&hosted.at.session, hosted.at.incarnation)
                .is_some_and(|run| !run.state.turns.is_empty())
        })
    }

    /// The one-shots it hosts, each as its session's stable id and its
    /// run's root (text), in run order: the runs of the record enqueued and
    /// not ended, as the board folds them.
    pub fn hosted_one_shots(&self) -> Vec<(String, String)> {
        self.board
            .projector()
            .board()
            .live_runs(runs::RunMode::OneShot)
    }

    /// The runs it hosts, each as its session's stable id and its run's
    /// root (text), in run order: what `GetDaemon` names.
    pub fn hosted_runs(&self) -> Vec<(String, String)> {
        self.hosted
            .iter()
            .map(|(run, hosted)| (hosted.at.session.clone(), run.clone()))
            .collect()
    }

    /// How many runs are started and not ended (M9): every run the store
    /// holds whose runner started, the CLI's interactive sessions and
    /// one-shots as well as the children it hosts; one whose holder is gone
    /// is ended by its lease's alarm, and leaves the count then. What is left
    /// keeps the daemon from idling. Read from the pending launches' held
    /// fold, which the kernel folds inline: no store is walked.
    pub fn live_run_count(&self) -> usize {
        self.launches.projector().pending().started().len()
    }

    /// The engines it can host a child on, by name.
    pub fn engines(&self) -> Vec<String> {
        self.engines.iter().map(|e| e.name().to_string()).collect()
    }

    fn engine(&self, name: &str) -> Option<HostedEngine> {
        self.engines.iter().find(|e| e.name() == name).cloned()
    }

    /// The daemon's FIRST step (T18), before the root publishes it: every
    /// read model it plans and answers from caught up with the store's log
    /// (the board, the pending messages, the session index, the trust index), then every run
    /// the store holds caught up,
    /// and the ones whose owner is gone ended (the sweep every launcher
    /// runs: `RecordLaunchOrphaned` for one owed a runner, `RecordRunnerLost` for one
    /// started, its incarnation ended `orphaned`), before anything is
    /// hosted; every run the sweep leaves (its owner alive: a live TUI's
    /// frontend) is ADOPTED, its end path this daemon's (owner
    /// 2026-11-14, [`crate::adopt`]). Before the sweep judges a run, its
    /// session's hold is delivered (OD-59 (2), the ONE named exception to
    /// "the daemon never reads a hold", [`crate::StartHolds`]), so a TUI
    /// exit report held while no daemon served ends its run as it says.
    /// What it ended.
    pub async fn start_up<S: ReadStore + Store + Processed>(
        &mut self,
        store: &S,
        catalog: &Catalog,
    ) -> Result<Vec<Swept>, String> {
        // A fresh daemon serves nothing before its read models hold the
        // store's log (owner, s4-Q14 H3's condition): the board, the
        // pending messages and the session index the API reads are caught
        // up here, before the root publishes it; the first round's step
        // then finds them current. Each step is said with how long it took
        // on the daemon's clock, the start's phases a slow start is read
        // from.
        let mut lap = Lap::begin(self.clock.clone());
        self.board
            .step(store, catalog)
            .await
            .map_err(|e| format!("the board's catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the board's catch-up");
        self.pending
            .step(store, catalog)
            .await
            .map_err(|e| format!("the pending messages' catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the pending messages' catch-up");
        self.index
            .step(store, catalog)
            .await
            .map_err(|e| format!("the session index's catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the session index's catch-up");
        self.trusts
            .step(store, catalog)
            .await
            .map_err(|e| format!("the trust index's catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the trust index's catch-up");
        self.stations
            .step(store, catalog)
            .await
            .map_err(|e| format!("the station index's catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the station index's catch-up");
        self.approvals
            .step(store, catalog)
            .await
            .map_err(|e| format!("the pending approvals' catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the pending approvals' catch-up");
        self.timelines
            .step(store, catalog)
            .await
            .map_err(|e| format!("the session timelines' catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the session timelines' catch-up");
        self.checkouts
            .step(store, catalog)
            .await
            .map_err(|e| format!("the library checkouts' catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the library checkouts' catch-up");
        // The kernel folds the launches inline from here on; this walk is
        // the one that rebuilds what the store held before it started.
        self.launches
            .step(store, catalog)
            .await
            .map_err(|e| format!("the pending launches' catch-up: {e:?}"))?;
        lap.said(&mut self.say, "the pending launches' catch-up");
        self.close_stale_watches().await;
        let swept = self.sweep().await?;
        lap.said(&mut self.say, "the sweep");
        self.record_unrun_titles().await;
        lap.said(&mut self.say, "the unrun titles' record");
        self.write_owed_distills().await;
        lap.said(&mut self.say, "the owed distills' write");
        Ok(swept)
    }

    /// The start's judgement of the runs the store holds, on their leases
    /// (P5): it holds `daemon.lock`, which proves every earlier daemon dead,
    /// so a run whose lease a daemon held, or that holds none, is lost and
    /// ended at once; a run a frontend holds is adopted: its lease
    /// is judged from this daemon's first sight of it, and its live frontend's
    /// next renewal keeps it, its end path this daemon's. Nothing probes a
    /// lock file.
    async fn sweep(&mut self) -> Result<Vec<Swept>, String> {
        // One look at the fold: the flush below delivers held reports the
        // kernel folds inline, and the judgement is of the runs as they were
        // before it (the re-read of each run stream, in `reaped`, sees the
        // flush's effect).
        let (owed, started) = self.launches_now();
        let leases = self.launches.projector().pending().leases();
        let holds = self.flush_the_judged_holds(&owed, &started).await;
        let held_by_a_frontend = |session: &str, incarnation: u32| {
            leases.iter().any(|lease| {
                lease.session == session
                    && lease.incarnation == incarnation
                    && lease.holder.starts_with(crate::FRONTEND_HOLDERS)
            })
        };
        let (mut lost, mut adopted) = (Vec::new(), Vec::new());
        for launch in &owed {
            match held_by_a_frontend(&launch.session, launch.incarnation) {
                true => adopted.push(launch.run.clone()),
                false => lost.push(LostRun::owed(launch)),
            }
        }
        for run in &started {
            match held_by_a_frontend(&run.session, run.incarnation) {
                true => adopted.push(run.run.clone()),
                false => lost.push(LostRun::started(run)),
            }
        }
        let swept = self.reaped(&lost).await?.swept;
        for run in &swept {
            if let Some(flushed) = holds.get(&run.session).filter(|f| !f.whole()) {
                (self.say)(&format!(
                    "{}: ended {} without what its hold held: {}",
                    run.session,
                    match run.started {
                        true => "runner-lost",
                        false => "launch-orphaned",
                    },
                    not_whole(flushed)
                ));
            }
        }
        for session in owed
            .iter()
            .map(|l| (&l.session, &l.run))
            .chain(started.iter().map(|r| (&r.session, &r.run)))
            .filter(|(_, run)| adopted.contains(run))
            .map(|(session, _)| session)
        {
            if let Some(flushed) = holds.get(session).filter(|f| !f.whole()) {
                self.unflushed.insert(session.clone(), not_whole(flushed));
            }
        }
        // What is left is another process's, its holder alive: at the start
        // nothing is this daemon's own.
        let left = |run: &Uuid| adopted.contains(run);
        let owed: Vec<PendingLaunch> = owed.into_iter().filter(|l| left(&l.run)).collect();
        let started: Vec<StartedRun> = started.into_iter().filter(|r| left(&r.run)).collect();
        self.adopt(&owed, &started);
        Ok(swept)
    }

    /// THE ONE NAMED EXCEPTION to "the daemon never reads a hold" (OD-59
    /// (2), owner 2026-11-16, [`crate::StartHolds`]): before the start's
    /// sweep judges the runs `owed` and `started`, the hold of each one's
    /// session is delivered, as an up-to-date client's flush delivers it,
    /// so a TUI exit report held while no daemon served ends its run as it
    /// says (the sweep's re-read then finds the run ended and leaves it to
    /// the adoption's end path). Each session once; what each flush did, by
    /// session. Only the start's sweep calls it.
    async fn flush_the_judged_holds(
        &mut self,
        owed: &[PendingLaunch],
        started: &[StartedRun],
    ) -> BTreeMap<String, crate::HoldFlushed> {
        let mut flushed = BTreeMap::new();
        let Some(holds) = self.start_holds.clone() else {
            return flushed;
        };
        let sessions = owed
            .iter()
            .map(|launch| &launch.session)
            .chain(started.iter().map(|run| &run.session));
        for session in sessions {
            if flushed.contains_key(session) {
                continue;
            }
            let done = holds.flush(session).await;
            if done.delivered > 0 || !done.whole() {
                (self.say)(&format!(
                    "{session}: its hold delivered at the start, before its run is judged: {} \
                     delivered{}",
                    done.delivered,
                    match done.whole() {
                        true => String::new(),
                        false => format!("; {}", not_whole(&done)),
                    }
                ));
            }
            flushed.insert(session.clone(), done);
        }
        flushed
    }

    /// What lets a lost run's checkout go (OD-19): the project's workspaces,
    /// for a run that worked in a checkout of ctxloom's own (in its home's
    /// checkouts' trees), never the project itself; none, nothing.
    pub(crate) fn releases(&self) -> Option<Arc<dyn Releases>> {
        let workspaces = Arc::clone(self.workspaces.as_ref()?);
        Some(Arc::new(LostCheckouts {
            workspaces,
            home: std::path::PathBuf::from(&self.place.home),
        }))
    }

    /// The runs owed a runner, and the runs started and not ended, as the
    /// pending launches' held fold has them (the kernel folds it inline).
    pub(crate) fn launches_now(&self) -> (Vec<PendingLaunch>, Vec<StartedRun>) {
        let pending = self.launches.projector().pending();
        (pending.launches(), pending.started())
    }

    /// The hand-over's step (s4-Q4): each child it hosts that is bound to
    /// its engine's session (so the next daemon can resume it), has no
    /// turn in flight, as the board caught up says, and no guidance of its
    /// own still pending (OD-54), is ended, once; its exit ends its
    /// incarnation `drained`. Whether it ended any.
    async fn end_the_idle(&mut self) -> bool {
        // The guidance each child still holds is asked of the pending
        // messages BEFORE the board is locked: one projection's lock at a
        // time.
        let unguided: BTreeSet<&String> = self
            .hosted
            .keys()
            .filter(|run| !self.drained.contains(*run))
            .filter(|run| !self.guidance_pending(run))
            .collect();
        let board = self.board.projector().board();
        let idle: Vec<String> = self
            .hosted
            .iter()
            .filter(|(run, _)| unguided.contains(run))
            .filter(|(_, hosted)| {
                let at = &hosted.at;
                let bound = board
                    .session(&at.session)
                    .is_some_and(|session| !session.native_id.is_empty());
                let quiet = board
                    .run(&at.session, at.incarnation)
                    .is_none_or(|run| run.state.turns.is_empty());
                bound && quiet
            })
            .map(|(run, _)| run.clone())
            .collect();
        drop(board);
        for run in &idle {
            self.drained.insert(run.clone());
            self.request_stop(run, "handed over", None, "drained").await;
            if let Some(hosted) = self.hosted.get(run) {
                (self.say)(&format!(
                    "{}: no turn in flight: ended, to be handed over",
                    hosted.who.harp
                ));
                // The daemon's own drain: nothing recorded asks it.
                let _ = hosted.control.end(END_GRACE, None);
            }
        }
        !idle.is_empty()
    }

    /// Whether the guidance given the child of `run` is still pending (not
    /// yet a turn of its run).
    fn guidance_pending(&self, run: &str) -> bool {
        let (Some(id), Some(hosted)) = (self.guided.get(run), self.hosted.get(run)) else {
            return false;
        };
        self.pending
            .projector()
            .pending()
            .pending(&hosted.at.session)
            .iter()
            .any(|message| &message.message_id == id)
    }

    /// Whether `step` (a delivery) is to a run whose drain's guidance is
    /// still pending: the one delivery a draining daemon makes.
    fn guides(&self, step: &Step) -> bool {
        let Step::Deliver { at, .. } = step else {
            return false;
        };
        self.guided
            .keys()
            .any(|run| *run == at.run() && self.guidance_pending(run))
    }

    /// The drain's guidance (OD-54), once, at the hand-over's first round:
    /// each hosted child with a turn in flight is sent the approved
    /// guidance as its session's own steer (the one delivery path), and the
    /// log says so at once. Whether it sent any.
    async fn guide_the_busy(&mut self) -> bool {
        if self.guided_once {
            return false;
        }
        self.guided_once = true;
        let board = self.board.projector().board();
        let mut guidance = Vec::new();
        for (run, hosted) in &self.hosted {
            let at = &hosted.at;
            let Some(session) = board.session(&at.session) else {
                continue;
            };
            let busy = board
                .run(&at.session, at.incarnation)
                .is_some_and(|run| !run.state.turns.is_empty());
            let child = sessions::SessionRef {
                project_id: session.project_id.clone(),
                session: at.session.clone(),
            };
            // What the session itself takes: its engine's table.
            let supported = sessions::takes(session);
            if let Some(keyed) = busy
                .then(|| session_policies::drain_guidance(&child, at.incarnation, &supported))
                .flatten()
            {
                guidance.push((run.clone(), hosted.who.harp.clone(), keyed));
            }
        }
        drop(board);
        let within = match self.hand_over_began {
            Some(_) => format!(
                "handed over within {}, its turn cut",
                duration_text::format_exact(self.hand_over_period)
            ),
            None => "handed over at its turn's end".to_string(),
        };
        let any = !guidance.is_empty();
        for (run, harp, keyed) in guidance {
            (self.say)(&format!(
                "{harp}: a turn in flight: steered to end it; {within}"
            ));
            let id = keyed.command.message_id.clone();
            if matches!(self.send(&Sent::from(keyed)).await, Taken::Done) {
                self.guided.insert(run, id);
            }
        }
        any
    }

    /// The hand-over's period (OD-54): once it has passed on the daemon's
    /// clock, each child still hosted and not yet ended is ended anyway, its
    /// turn in flight cut, its incarnation to end `drained`; and each
    /// one-shot still running is stopped (U8c, owner 2026-11-15), as the
    /// daemon's end stops one ([`STOP_SIGNAL`]). Whether it ended or
    /// stopped any.
    async fn hand_over_the_overdue(&mut self) -> bool {
        let (Some(clock), Some(began)) = (&self.clock, self.hand_over_began) else {
            return false;
        };
        if clock.now().saturating_sub(began) < self.hand_over_period {
            return false;
        }
        let overdue: Vec<String> = self
            .hosted
            .keys()
            .filter(|run| !self.drained.contains(*run))
            .cloned()
            .collect();
        for run in &overdue {
            self.drained.insert(run.clone());
            self.request_stop(run, "handed over", None, "drained").await;
            if let Some(hosted) = self.hosted.get(run) {
                (self.say)(&format!(
                    "{}: still busy after {}: its turn in flight cut, handed over",
                    hosted.who.harp,
                    duration_text::format_exact(self.hand_over_period)
                ));
                // The daemon's own drain: nothing recorded asks it.
                let _ = hosted.control.end(END_GRACE, None);
            }
        }
        let stopped = self.stop_the_overdue_one_shots().await;
        !overdue.is_empty() || stopped
    }

    /// The restarts owed whose agent is Idle (step 10e Stage 2a): the
    /// session decided each is owed (`RestartOwed`); the hosting state says
    /// its turn has ended, or its engine has nothing in flight. Its engine is
    /// ended, once; its exit ends its incarnation `restarted`, and the plan
    /// re-hosts it for the cause `restart`, resuming its conversation. An
    /// agent parked behind its turn is passed over, and no other is held up.
    /// Whether it ended any (`caught_up`: the board was caught up this round).
    async fn restart_the_due(&mut self, caught_up: bool) -> bool {
        // Only on a board that caught up, and never while handing over: a
        // draining daemon hands the child over, the restart still owed.
        if !caught_up || self.handing_over {
            return false;
        }
        let due = self.board.projector().board().restarts_due();
        let mut ended = false;
        for restart in due {
            let run = run_text(&restart.session, restart.incarnation);
            let Some(hosted) = self.hosted.get(&run) else {
                continue;
            };
            let harp = hosted.who.harp.clone();
            if !self.restarting.insert(run.clone()) {
                continue;
            }
            self.request_stop(&run, "restart owed", None, "restarted")
                .await;
            (self.say)(&format!(
                "{harp}: a restart owed ({:?}): ended, to be resumed",
                restart.reason
            ));
            let owed = self.restart_owed(&restart.session).await;
            if let Some(hosted) = self
                .hosted
                .get(&run_text(&restart.session, restart.incarnation))
            {
                let _ = hosted.control.end(END_GRACE, owed.as_ref());
            }
            ended = true;
        }
        ended
    }

    /// Each one-shot still running once the hand-over's period has passed
    /// asked to stop, once, and said: `RequestStop` on its run's stream,
    /// which its hosting thread follows. Whether it asked any.
    async fn stop_the_overdue_one_shots(&mut self) -> bool {
        let mut asked = false;
        for (session, run) in self.hosted_one_shots() {
            if self.asked_to_stop.insert(run.clone()) {
                self.ask_stop(&run, STOP_SIGNAL).await;
                let harp = self
                    .board
                    .projector()
                    .board()
                    .session(&session)
                    .map_or(session, |state| state.harp.clone());
                (self.say)(&format!(
                    "{harp}: a one-shot still running after {}: its engine stopped ({STOP_SIGNAL})",
                    duration_text::format_exact(self.hand_over_period)
                ));
                asked = true;
            }
        }
        asked
    }

    /// `RequestStop` on `run`'s stream, for `reason`, keyed by the run so a
    /// second is a duplicate.
    pub(crate) async fn ask_stop(&mut self, run: &str, reason: &str) {
        self.request_stop(run, reason, None, "").await;
    }

    /// `RequestStop` on `run`'s stream with its `cause` (`closed`,
    /// `stopped`, `drained`; empty is `stopped`) and who asked, keyed by the
    /// run: the run's record of why its turn in flight will be cut.
    async fn request_stop(
        &mut self,
        run: &str,
        reason: &str,
        requester: Option<runs::Requester>,
        cause: &str,
    ) {
        let Ok(root) = root_of(run) else {
            (self.say)(&format!("{run}: its stop was not recorded: no run id"));
            return;
        };
        let cover = angzarr_embedded::v1::Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(root),
            edition: None,
        };
        let command = runs::RequestStop {
            reason: reason.to_string(),
            requester,
            cause: cause.to_string(),
        };
        let book = sessions::keyed_book(cover, &command, &format!("stop:{run}"));
        if let Err(error) = self.edge.handle(book).await {
            (self.say)(&format!("{run}: its stop was not recorded: {error:?}"));
        }
    }

    /// Catch up the read models a round's plan does not read: the index,
    /// the trusts, the asks, the timelines and the checkouts.
    async fn step_the_other_models<S: ReadStore + Store + Processed + Changes>(
        &mut self,
        store: &S,
        catalog: &Catalog,
    ) {
        let _ = self.index.step_if_changed(store, catalog).await;
        let _ = self.trusts.step_if_changed(store, catalog).await;
        let _ = self.stations.step_if_changed(store, catalog).await;
        let _ = self.approvals.step_if_changed(store, catalog).await;
        let _ = self.timelines.step_if_changed(store, catalog).await;
        let _ = self.checkouts.step_if_changed(store, catalog).await;
    }

    /// One round: hear the children, catch up, plan, act. Whether it did
    /// anything. While `draining` (or handing over), no child is started
    /// and no message delivered.
    pub async fn tick<S: ReadStore + Store + Processed + Changes>(
        &mut self,
        store: &S,
        catalog: &Catalog,
        draining: bool,
    ) -> bool {
        let draining = draining || self.handing_over;
        let began = self.clock.as_ref().map(|clock| clock.now());
        let mut busy = self.hear().await;
        // The leases as the run streams say them: whose holder has gone
        // silent past its lease's time.
        busy |= self.watch_leases().await;
        // The station attachments the same way: a holder silent past its time.
        busy |= self.watch_stations().await;
        busy |= self.end_the_adopted().await;
        let board = self.board.step_if_changed(store, catalog).await;
        let pending = self.pending.step_if_changed(store, catalog).await;
        busy |= self.follow_up_lapsed().await;
        self.step_the_other_models(store, catalog).await;
        if any_handed(handed(&board), handed(&pending)) {
            self.refused.clear();
        }
        // The Active to Idle edge of an agent owed a restart (step 10e Stage
        // 2a): its engine is ended, and its next incarnation resumed by the
        // plan's re-host once it has exited.
        busy |= self.restart_the_due(board.is_ok()).await;
        busy |= self.write_titles().await;
        if self.handing_over {
            busy |= self.guide_the_busy().await;
            busy |= self.end_the_idle().await;
            busy |= self.hand_over_the_overdue().await;
        }
        busy |= self.take_the_plan(draining).await;
        self.said_if_first_round(began);
        busy
    }

    /// The first round after the start-up is the one that finds what the
    /// start left owed (the plan's re-hosts, the owed contexts): how long it
    /// took, on the daemon's clock from `began`, is said once.
    fn said_if_first_round(&mut self, began: Option<std::time::Duration>) {
        let (Some(clock), Some(began)) = (&self.clock, began) else {
            return;
        };
        if std::mem::replace(&mut self.ticked, true) {
            return;
        }
        let took = clock.now().saturating_sub(began).as_millis();
        (self.say)(&format!(
            "start-up: the launcher's first round took {took} ms"
        ));
    }

    /// Take each step the plan owes, in order. Whether any took effect or was
    /// refused.
    async fn take_the_plan(&mut self, draining: bool) -> bool {
        let mut busy = false;
        // The runs whose buffered turns were not all fed this round: a turn
        // is given none of them until the buffer is, so the child's one queue
        // keeps the order things were recorded in.
        let mut behind: BTreeSet<String> = BTreeSet::new();
        self.unhold_the_refused();
        behind.extend(self.feed_owed().await);
        for (project_id, step) in self.plan() {
            // Draining, it starts no child and gives none a turn but the
            // drain's guidance: what is pending is the next daemon's to
            // deliver. What was recorded is still fed.
            let held = step.delivers() && !self.guides(&step);
            if draining && (matches!(step, Step::Start { .. }) || held) {
                continue;
            }
            if let Step::Deliver { at, .. } = &step {
                if behind.contains(&at.run()) {
                    continue;
                }
            }
            let key = step.key().to_string();
            let fed_run = match &step {
                Step::Feed { at, .. } => Some(at.run()),
                _ => None,
            };
            match self.take(&project_id, step).await {
                Taken::Done => {
                    busy = true;
                    self.done.insert(key);
                }
                Taken::Refused => {
                    busy = true;
                    self.refused.insert(key);
                }
                Taken::Again => {
                    behind.extend(fed_run);
                }
            }
        }
        busy
    }

    /// The steps owed now, for each project on the board (one store holds
    /// every project's, T14; a plan is one project's).
    pub(crate) fn plan(&self) -> Vec<(String, Step)> {
        let hosted: BTreeSet<String> = self.hosted.keys().cloned().collect();
        let skip: BTreeSet<String> = self.done.union(&self.refused).cloned().collect();
        // One projection's lock at a time (held-projection's `Lock`): the
        // notices the holds on children's reports wait on are read off the
        // board, then what is owed, and which of those notices each owner's
        // stream holds, are copied out of the pending messages, before the
        // board is locked again to plan.
        let awaited: Vec<(String, String)> = {
            let board = self.board.projector().board();
            board
                .sessions()
                .flat_map(|(owner, _)| {
                    session_policies::awaited_notices(&board, owner)
                        .into_iter()
                        .map(move |key| (owner.to_string(), key))
                })
                .collect()
        };
        let (pending, unfed, told): (
            BTreeMap<String, Vec<pending_messages::PendingMessage>>,
            _,
            _,
        ) = {
            let held = self.pending.projector().pending();
            let told: BTreeSet<String> = awaited
                .into_iter()
                .filter(|(owner, key)| held.has_sent(owner, key))
                .map(|(_, key)| key)
                .collect();
            (held.owed().into_iter().collect(), held.unfed_runs(), told)
        };
        let now = self
            .dated
            .as_ref()
            .map(|clock| clock.now())
            .unwrap_or_default();
        let board = self.board.projector().board();
        let projects: BTreeSet<String> = board
            .sessions()
            .map(|(_, session)| session.project_id.clone())
            .collect();
        let mut steps = Vec::new();
        for project in projects {
            steps.extend(
                plan(&Scene {
                    project_id: &project,
                    board: &board,
                    pending: &pending,
                    unfed: &unfed,
                    told: &told,
                    hosted: &hosted,
                    done: &skip,
                    now,
                })
                .into_iter()
                .map(|step| (project.clone(), step)),
            );
        }
        // One projection's lock at a time: the board's is let go before the
        // pending messages' is taken.
        drop(board);
        self.without_what_is_sent(steps)
    }

    /// `steps` less the sends of a message the store already holds. A
    /// restart plans from nothing done, so every notice and first task in the
    /// store's history would be planned again, and each would be sent (the
    /// kernel answers it DUPLICATE, after loading its owner's whole stream,
    /// hundreds of times before anything is hosted). One the pending
    /// messages have not folded yet is kept, and answered DUPLICATE if it was.
    fn without_what_is_sent(&self, steps: Vec<(String, Step)>) -> Vec<(String, Step)> {
        let held = self.pending.projector().pending();
        steps
            .into_iter()
            .filter(|(_, step)| match step {
                Step::Send(sent) => !sent
                    .message()
                    .is_some_and(|(session, id)| held.has_sent(&session, &id)),
                _ => true,
            })
            .collect()
    }

    /// Send `sent` to the store.
    pub(crate) async fn send(&mut self, sent: &Sent) -> Taken {
        match self.edge.handle(sent.book.clone()).await {
            Ok(_) => Taken::Done,
            Err(Failure::Rejected(rejected)) => {
                (self.say)(&format!("{} refused: {}", sent.key, rejected.report()));
                Taken::Refused
            }
            Err(other) => {
                if self.complained.insert(sent.key.clone()) {
                    (self.say)(&format!("{} failed: {other:?}", sent.key));
                }
                Taken::Again
            }
        }
    }

    async fn take(&mut self, project_id: &str, step: Step) -> Taken {
        match step {
            Step::Send(sent) => self.send(&sent).await,
            Step::Launch {
                mut mint, failed, ..
            } => {
                // Its output folder, which its plan leaves to its project:
                // that project's `output.dir`, as its config says, and its
                // OWN harp, whether its owner's project or another (step 8
                // U2b; owner ruling 2026-11-16: one rule for every
                // session). One that cannot be read is a launch that cannot
                // be made.
                {
                    let session = mint.claim.command.session.clone();
                    match self.output_of(&session, &mint.mint.command) {
                        Ok(dir) => mint.mint.command.output_dir = dir,
                        Err(code) => {
                            (self.say)(&format!(
                                "{}: its output folder not read: {code}",
                                mint.mint.command.harp
                            ));
                            return self.send(&failed).await;
                        }
                    }
                }
                let claim = Sent {
                    key: mint.claim.key.clone(),
                    project_id: mint.claim.project_id.clone(),
                    book: mint.claim.book(),
                };
                let made = Sent {
                    key: mint.mint.key.clone(),
                    project_id: mint.mint.project_id.clone(),
                    book: mint.mint.book(),
                };
                let mut outcome = self.send(&claim).await;
                if matches!(outcome, Taken::Done) {
                    outcome = self.send(&made).await;
                }
                match outcome {
                    Taken::Refused => self.send(&failed).await,
                    other => other,
                }
            }
            Step::Start {
                at,
                harp,
                engine,
                project_dir,
                resume,
                ..
            } => {
                let child = Child {
                    harp: &harp,
                    engine: &engine,
                    project_dir: &project_dir,
                    resume,
                };
                self.start(project_id, at, &child).await
            }
            Step::Rehost {
                at,
                harp,
                owner,
                cause,
                ..
            } => self.rehost(project_id, &at, &harp, &owner, &cause).await,
            Step::Feed { at, entries, .. } => self.feed(&at, &entries).await,
            Step::Deliver {
                at,
                queue,
                messages,
                ..
            } => self.deliver(&at, &queue, &messages).await,
            Step::Clear { at, clear_id, .. } => self.clear(&at, &clear_id).await,
            // Its run asked to stop (S19): its engine ended, the child left
            // open, its hand-off kept for its next run.
            Step::Title { owed, .. } => self.host_title(&owed).await,
            Step::Stop { at, .. } => match self.hosted.contains_key(&at.run()) {
                true => {
                    self.stopping.insert(at.run());
                    let cause = self.stop_requested(&at.run()).await;
                    if let Some(hosted) = self.hosted.get(&at.run()) {
                        let _ = hosted.control.end(END_GRACE, cause.as_ref());
                    }
                    Taken::Done
                }
                false => Taken::Again,
            },
            Step::End { at, closed_by, .. } => self.end_closed(&at, closed_by).await,
        }
    }

    /// Hand a clear to its hosted child, once. The coordinator's answer to
    /// `ClearHanded`, recorded BEFORE the hand (owner ruling 2026-12-04, rule
    /// 6), is the token: a DUPLICATE (handed in a life this one replays, or
    /// by a restart that read the board before it folded the record) is none,
    /// and nothing reaches the engine. A clear the engine then refuses is
    /// lost, never handed again.
    ///
    /// A clear is handed at most once, and a record that COMMITTED is handed:
    /// a `Projection` or `Downstream` failure is the first recording (as in
    /// `deliver`), because its retry is answered DUPLICATE and would hand
    /// nothing. Only a failure that committed nothing is retried. The session
    /// aggregate never refuses this fact (a fact, recorded on a live session
    /// and nothing on any other), so there is no rejection to end the step on.
    async fn clear(&mut self, at: &RunAt, clear_id: &str) -> Taken {
        if !self.hosted.contains_key(&at.run()) {
            return Taken::Again;
        }
        let Ok(root) = uuid::Uuid::parse_str(&at.session) else {
            return Taken::Done;
        };
        let cover = Cover {
            domain: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let fact = sessions::RecordClearHanded {
            clear_id: clear_id.to_string(),
        };
        let handed = sessions::clear_handed_key(&at.session, clear_id);
        let outcome = match self
            .edge
            .handle(sessions::fact_book(cover, &fact, &handed))
            .await
        {
            Ok(answered) => answered.delivery,
            Err(Failure::Projection { .. } | Failure::Downstream { .. }) => {
                DeliveryOutcome::Applied
            }
            Err(failure) => {
                if self.complained.insert(handed.clone()) {
                    (self.say)(&format!("{handed} failed: {failure:?}"));
                }
                return Taken::Again;
            }
        };
        let Some(token) = Recorded::answered(Gate::ClearHanded, outcome) else {
            return Taken::Done;
        };
        let cover = Cover {
            domain: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let handed_page = self
            .page_of(&cover, |any| {
                matches!(SessionEvent::from_any(any), Ok(SessionEvent::ClearHanded(h)) if h.clear_id == clear_id)
            })
            .await;
        if let Some(hosted) = self.hosted.get(&at.run()) {
            let clearing = agent_feed_port::Clearing {
                clear_id: clear_id.to_string(),
                cause: handed_page.unwrap_or_default(),
            };
            let _ = hosted.control.clear(token, &clearing);
        }
        Taken::Done
    }

    /// Its session was closed: the run records why its turn in flight is cut
    /// (a stop request `closed`, by whoever closed it), then its engine is
    /// ended.
    async fn end_closed(&mut self, at: &RunAt, closed_by: Option<sessions::SessionRef>) -> Taken {
        if self.hosted.contains_key(&at.run()) {
            let requester = closed_by.map(|by| runs::Requester {
                project_id: by.project_id,
                session: by.session,
            });
            self.request_stop(&at.run(), "closed", requester, "closed")
                .await;
            self.closing.insert(at.run());
            let cause = self.stop_requested(&at.run()).await;
            if let Some(hosted) = self.hosted.get(&at.run()) {
                let _ = hosted.control.end(END_GRACE, cause.as_ref());
            }
        }
        Taken::Done
    }

    /// The enqueue of the run of the child `at` names, judged on the child's
    /// evidence and recorded with what it was given (step 9, the grant), what
    /// its plan decided (the spec) and where it is. Boxed: a test runs
    /// `start`'s large future on 2 MiB.
    async fn enqueue_child(
        &self,
        at: &RunAt,
        (harp, project_dir): (&str, &str),
        child: &Planned,
        spec: runs::LaunchSpec,
        (owner, open_incarnation): (Option<runs::Requester>, u32),
    ) -> Result<runs_application::Enqueued, runs_application::EnqueueError> {
        Box::pin(
            Enqueuer::new(Arc::clone(&self.edge)).enqueue(EnqueueRequest {
                session: at.session.clone(),
                incarnation: at.incarnation,
                mode: RunMode::Structured,
                evidence: child.evidence.clone(),
                grant: Some(child.grant()),
                spec: Some(spec),
                owner,
                harp: harp.to_string(),
                // The incarnation it has open, stated (0: none, refused).
                open_incarnation: Some(open_incarnation),
                location: Some(self.child_location(at, project_dir)),
            }),
        )
        .await
    }

    /// Where the run of the child `at` names is (ruling D-locations-session): its
    /// project and its readable outputs, as its session holds them now,
    /// journaled on the run. The transcript is the engine's, told when it
    /// binds.
    fn child_location(&self, at: &RunAt, project_dir: &str) -> runs::RunLocation {
        runs::RunLocation {
            project_dir: project_dir.to_string(),
            output_dir: self
                .board
                .projector()
                .board()
                .session(&at.session)
                .map(|session| session.output_dir.clone())
                .unwrap_or_default(),
        }
    }

    /// Host a run for the child `at` names: plan it by its project (D18),
    /// enqueue it judged on its launcher's environment (rulings 53, 73e), prepare its session home, start its engine
    /// and record the runner started. A child on an engine the daemon hosts
    /// none of, or that cannot be planned or is refused, ends its
    /// incarnation and is released by its owner (D-N47); one that cannot
    /// start ends its run and its incarnation, so nothing is left owed.
    pub(crate) async fn start(&mut self, project_id: &str, at: RunAt, start: &Child<'_>) -> Taken {
        let (harp, engine, project_dir) = (start.harp, start.engine, start.project_dir);
        let facts = Facts::new(Arc::clone(&self.edge));
        let run = at.run();
        let Some(hosted_engine) = self.engine(engine) else {
            (self.say)(&format!("{harp}: no child engine for {engine}"));
            let _ = facts
                .incarnation_ended(&at.session, at.incarnation, "launch-failed")
                .await;
            return Taken::Done;
        };
        let handed = match self.child_inputs(&at.session, None) {
            Ok(handed) => handed,
            Err(error) => {
                let code = coded_diagnostic::Diagnostic::code(&error).to_string();
                (self.say)(&format!("{harp}: its launch inputs do not open: {code}"));
                self.launch_refused(project_id, &at, &code).await;
                return Taken::Done;
            }
        };
        let env = handed.env.clone();
        // The child's project's trust, as the daemon's index has it now
        // (step 8 U2): its own settings apply only once the user trusts it.
        let trusted = self.trusts.projector().index().trusts(project_id);
        // What its project's trees hold, read BEFORE it is planned: a file
        // changed while its context is assembled is past the id its loadout
        // holds, and is owed to it.
        let seen = self.snapshot_of(project_id);
        let child = match self.plan_child(&hosted_engine, &handed, project_dir, &env, trusted) {
            Ok(child) => child,
            Err(code) => {
                (self.say)(&format!("{harp}: not planned: {code}"));
                self.launch_refused(project_id, &at, &code).await;
                return Taken::Done;
            }
        };
        // What its plan decided, recorded on its enqueue (owner ruling
        // 2026-11-25): planned once, here, and every later step reads the
        // record. A re-host is a new enqueue, planned anew (T21).
        let spec = match self.child_spec(project_id, &at, start, (&hosted_engine, &child, &handed))
        {
            Ok(spec) => spec,
            Err(error) => {
                let code = coded_diagnostic::Diagnostic::code(&error).to_string();
                (self.say)(&format!("{harp}: its launch cannot be recorded: {code}"));
                self.launch_refused(project_id, &at, &code).await;
                return Taken::Done;
            }
        };
        // Who its turns' ends are told to, and the incarnation the session has
        // open, as its fold holds them.
        let told = self.owner_and_open(&at.session);
        let enqueued = self
            .enqueue_child(&at, (harp, project_dir), &child, spec, told)
            .await;
        match enqueued {
            Ok(_) => {
                // The daemon holds the run: its lease, renewed each round
                // (P5), says so to every other process and to the scheduler.
                self.take_lease(&run).await;
                self.record_loadout(&at, seen.loaded(child.loadout.clone()))
                    .await
            }
            // Another opener opened this run first (a frontend that resumed the
            // child, say): it is that opener's, and nothing here ended or
            // failed. The run record is the one-open-run rule's, not an OS lock.
            Err(EnqueueError::Refused(
                runs::RunRejection::AlreadyEnqueued
                | runs::RunRejection::NotTheOpenIncarnation { .. },
            )) => {
                (self.say)(&format!(
                    "{harp}: its run was opened by another: left to it"
                ));
                return Taken::Done;
            }
            // Judged as any child is (rulings 53, 73e): refused for good.
            Err(EnqueueError::Refused(rejection)) => {
                let code = coded_diagnostic::Diagnostic::code(&rejection).to_string();
                (self.say)(&format!("{harp}: refused: {code}"));
                self.launch_refused(project_id, &at, &code).await;
                return Taken::Done;
            }
            Err(EnqueueError::Failed(error)) => {
                (self.say)(&format!("{harp}: not enqueued: {error:?}"));
                return Taken::Again;
            }
        };
        let ready = Ready {
            engine: hosted_engine,
            child,
            handed,
        };
        self.started(project_id, at, start, ready).await
    }

    /// The launch spec of the child `at` starts: what its plan decided, its
    /// secrets (the environment it is started with) sealed.
    fn child_spec(
        &self,
        project_id: &str,
        at: &RunAt,
        start: &Child<'_>,
        (engine, planned, handed): (&HostedEngine, &Planned, &ChildInputs),
    ) -> Result<runs::LaunchSpec, run_ports::SealingError> {
        let name = self.name_of(project_id, start.harp);
        let workspace = self.workspace_of(project_id, at, start.harp, planned, handed);
        let program = handed.program.as_ref();
        let order = run_launcher::Order {
            harp: start.harp.to_string(),
            engine: engine.name().to_string(),
            context: planned.context.clone(),
            prompt: String::new(),
            env: self.child_environment(at, &name, &handed.env, (program, handed.delegation_limit)),
            user_home: self.place.user_home.clone(),
            cwd: Some(start.project_dir.to_string()),
            workspace,
            interactive: false,
            model: planned.model.clone(),
            effort: planned.effort.clone(),
            permissions: planned.permissions.clone(),
            settings: planned.settings.clone(),
            dotenv: planned.dotenv.clone(),
            owned: vec!["HOME".to_string(), "PATH".to_string()],
            git_user: self.plans.git_user(start.project_dir, &handed.env),
            resume: start.resume.clone(),
            surfaces: planned.surfaces.clone(),
        };
        let program_dir = program
            .map(|program| program.dir.as_str())
            .filter(|dir| !dir.is_empty())
            .or(self.place.program_dir.as_deref())
            .unwrap_or_default();
        run_launcher::spec_of(
            &order,
            run_launcher::Recording {
                program_dir,
                workspace_dir: &order.workspace.work_dir,
                runtime: "host",
                distill: None,
                project: &handed.project,
                title: None,
            },
            self.sealing.as_ref(),
        )
    }

    /// The child enqueued (`ready`), started and hosted: its engine started
    /// where it works, its start recorded, held for its life. One that
    /// cannot start ends its run and its incarnation.
    async fn started(
        &mut self,
        project_id: &str,
        at: RunAt,
        start: &Child<'_>,
        ready: Ready,
    ) -> Taken {
        let (harp, project_dir) = (start.harp, start.project_dir);
        let facts = Facts::new(Arc::clone(&self.edge));
        let run = at.run();
        let Ready {
            engine: hosted_engine,
            child: planned,
            handed,
        } = ready;
        let (Ok(run_root), Ok(session_root)) = (root_of(&run), root_of(&at.session)) else {
            (self.say)(&format!(
                "{harp}: not started: its run or session id is no UUID"
            ));
            return Taken::Refused;
        };
        let who = Identity {
            run: run_root,
            session: session_root,
            incarnation: at.incarnation,
            harp: harp.to_string(),
            depth: 1,
        };
        let name = self.name_of(project_id, harp);
        let workspaces = self
            .workspaces
            .as_ref()
            .map(|of| of.of(project_id, project_dir, Some(&handed.env)));
        let workspace = self.workspace_of(project_id, &at, harp, &planned, &handed);
        // Only the engines a runner hosts are started under one; another's
        // child is started by the daemon itself.
        let bootstrap = match sessions::RUNNER_HOSTED_ENGINES.contains(&hosted_engine.name()) {
            true => self.bootstrap_of(&who).await,
            false => None,
        };
        let started = self.spawn_child(
            &hosted_engine,
            Spawn {
                project_id,
                at: &at,
                harp,
                name: &name,
                project_dir,
                resume: start.resume.clone(),
                workspace,
                workspaces: workspaces
                    .as_deref()
                    .map(|w| w as &dyn isolation_ports::Workspaces),
            },
            &planned,
            &handed,
            bootstrap.map(|bootstrap| bootstrap.map(|token| (token, &who))),
        );
        let (child, transcripts, placed) = match started {
            Ok(started) => started,
            Err(not_spawned) => {
                let NotSpawned { detail, diagnosis } = *not_spawned;
                (self.say)(&format!("{harp}: not started: {detail}"));
                // The run's end is the session's: the run-end policy records it.
                let _ = facts
                    .launch_failed_as(&who.run, false, &detail, diagnosis)
                    .await;
                return Taken::Done;
            }
        };
        let pid = child.pid();
        // Where it works: its checkout, else the project.
        let cwd = placed
            .as_ref()
            .map_or_else(|| project_dir.to_string(), |p| p.cwd.clone());
        let checkout = placed.and_then(|placed| {
            Some(Placed {
                checkout: placed.checkout?,
                files: placed.files,
                workspaces: Arc::clone(workspaces.as_ref()?),
            })
        });
        let recorded = facts
            .record(
                &who,
                RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                    runtime: "host".to_string(),
                    workspace: cwd,
                    pid,
                }),
            )
            .await;
        if let Err(error) = recorded {
            // Hosted all the same: its run lock says it is alive, and the
            // start is recorded again by no one; the run reads unstarted
            // until it ends (its exit is recorded as any is).
            (self.say)(&format!("{harp}: its start not recorded: {error:?}"));
        }
        (self.say)(&format!("{harp}: started, pid {pid}"));
        self.host(child, transcripts, at, who, Locks { checkout });
        Taken::Done
    }

    /// The output folder of the child `session` that `mint` makes: its
    /// project's root of session outputs, read in that project with the
    /// environment its launcher handed (none handed, an empty one), then
    /// its harp.
    fn output_of(&self, session: &str, mint: &sessions::MintSession) -> Result<String, String> {
        let env = self
            .child_inputs(session, owner_of(mint))
            .map(|handed| handed.env)
            .unwrap_or_default();
        let root = self.plans.output_root(&mint.project_dir, &env)?;
        Ok(format!("{}/{}", root.trim_end_matches('/'), mint.harp))
    }

    /// What the child asks of the workspace axis: the axis its session was
    /// minted on (its own, so a re-host re-enters its checkout), else its
    /// plan's; its checkouts directory under ctxloom's home; its agent.
    fn workspace_of(
        &self,
        project_id: &str,
        at: &RunAt,
        harp: &str,
        child: &Planned,
        handed: &ChildInputs,
    ) -> run_launcher::Workspace {
        let board = self.board.projector().board();
        let recorded = board
            .session(&at.session)
            .map(|session| session.workspace.clone());
        let axis = recorded.unwrap_or_else(|| child.axis.clone());
        let agent = [&handed.agent, &child.agent]
            .into_iter()
            .find(|agent| !agent.is_empty())
            .cloned()
            .unwrap_or_default();
        run_launcher::Workspace {
            axis: run_launcher::Axis::of(&axis),
            work_dir: match project_id.is_empty() {
                true => String::new(),
                false => isolation_ports::session_worktrees(
                    std::path::Path::new(&self.place.home),
                    project_id,
                    harp,
                )
                .display()
                .to_string(),
            },
            agent,
        }
    }

    /// Hold the started `child`: its observations heard through the ears,
    /// its control and its run's lock kept for its life.
    fn host(
        &mut self,
        child: Spawned,
        transcripts: Option<String>,
        at: RunAt,
        who: Identity,
        locks: Locks,
    ) {
        let run = at.run();
        let runner = matches!(child, Spawned::Runner { .. });
        let control: Box<dyn ChildControl> = match child {
            Spawned::Engine(started) => {
                let recording = crate::recorder::Recorder {
                    edge: Arc::clone(&self.edge),
                    who: who.clone(),
                    transcripts,
                };
                self.ears
                    .listen(run.clone(), started.observations, Box::new(recording));
                started.control
            }
            // What its engine says, its runner records.
            Spawned::Runner { pid, streams } => {
                Box::new(crate::RunnerChild::new(&run, pid, streams))
            }
        };
        self.hosted.insert(
            run,
            Hosted {
                at,
                who,
                control,
                checkout: locks.checkout,
                held: BTreeMap::new(),
                runner,
                owed: Vec::new(),
            },
        );
    }

    /// The loadout of the incarnation `at` planned on, recorded on its run
    /// (keyed by the run, the epoch and the ids, so a retried start records
    /// it once). One not recorded is said: the child runs, and a change is
    /// told it at no hook.
    async fn record_loadout(&mut self, at: &RunAt, loadout: runs::Loadout) {
        let book = runs::loadout_book(&at.session, at.incarnation, 0, loadout);
        if let Err(failure) = self.edge.handle(book).await {
            (self.say)(&format!("its loadout was not recorded: {failure:?}"));
        }
    }

    /// What each library tree of the project `project_id` (each checkout's)
    /// and the home's hold, as the checkouts projection holds them now.
    fn snapshot_of(&self, project_id: &str) -> crate::loaded::Snapshot {
        let prefix = self
            .index
            .projector()
            .index()
            .project_harp(project_id)
            .map(|harp| format!("projects/{harp}/checkouts/"));
        crate::loaded::Snapshot::of(&self.checkouts.projector().checkouts(), |tree| {
            tree == library_tree::HOME_TREE
                || prefix
                    .as_ref()
                    .is_some_and(|prefix| tree.starts_with(prefix))
        })
    }

    /// The hosted child of `project_dir` on `engine`, planned by its
    /// project's dry run and judged on `env` (D-N46, D-N47); the plan's
    /// error code where it cannot be planned.
    fn plan_child(
        &self,
        engine: &HostedEngine,
        handed: &ChildInputs,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Planned, String> {
        let agent = handed.agent.as_str();
        let previewed = self
            .plans
            .preview(engine.name(), agent, project_dir, env, trusted)?;
        let plan = &previewed.plan;
        let asked = agent.to_string();
        let agent = [&asked, &plan.agent, &plan.settings_agent]
            .into_iter()
            .find(|agent| !agent.is_empty())
            .cloned()
            .unwrap_or_default();
        let loadout = crate::reactions::loadout_of_plan(&agent, &plan.profiles, &plan.fragments);
        let mut hosted = run_application::hosted_child(
            &previewed,
            engine.name(),
            &self.engines(),
            engine.engine.credentials(),
            env,
        );
        // The document a child runs on is its engine's for a child (owner
        // ruling 2026-12-02): what it journals as its grant and its home is
        // prepared with.
        hosted.permissions = engine
            .child
            .permissions_document(hosted.permissions.as_deref(), &handed.native_denied);
        Ok(Planned {
            hosted,
            axis: plan.axes.0.clone(),
            agent,
            loadout,
        })
    }

    /// Let go of what the exited child `gone` held: its checkout, WIP-safe
    /// (s4-Q11), said; then its locks, as it is dropped.
    fn let_go(&mut self, harp: &str, gone: Hosted) {
        if let Some(placed) = &gone.checkout {
            match placed.release() {
                isolation_ports::Removal::Removed => (self.say)(&format!(
                    "{harp}: its checkout {} removed",
                    placed.checkout.path
                )),
                isolation_ports::Removal::Left(why) => (self.say)(&format!(
                    "{harp}: its checkout {} (branch {}) left: {why}",
                    placed.checkout.path, placed.checkout.branch
                )),
            }
        }
        // Its locks go with it, and a state is a lock's verdict: the watches
        // of the session list are woken as a fold wakes them.
        drop(gone);
        self.index.projector().notify();
    }

    /// What the child `session` was launched with, as its own
    /// `AgentLaunched` recorded it (T6: it lives as long as the stream, so a
    /// start after a daemon restart, a re-host included, reads it too), its
    /// sealed environment opened here; none at all for a child no launch
    /// recorded one for (judged with no credential).
    pub(crate) fn child_inputs(
        &self,
        session: &str,
        owner: Option<&str>,
    ) -> Result<ChildInputs, run_ports::SealingError> {
        // A child not minted yet is known by the owner its mint names. What
        // the board says is copied out and its lock let go BEFORE the seals
        // are opened: opening one reads the session index, and a read of the
        // index holds that lock while it reads the board, so holding the
        // board's across it is a lock-order inversion between this loop and
        // any call (no read waits for a round to keep them apart).
        let (launched, project) = {
            let board = self.board.projector().board();
            let launched = board.launch_of(session);
            // Whose seal key opened the environment: the project the child
            // is minted in, or, before its mint, the one its owner admitted
            // it into.
            let project = board
                .session(session)
                .map(|state| state.project_id.clone())
                .or_else(|| {
                    board
                        .admitted(owner?)
                        .iter()
                        .find(|admission| admission.child.session == session)
                        .map(|admission| admission.child.project_id.clone())
                })
                .unwrap_or_default();
            (launched, project)
        };
        match launched {
            Some(launched) => ChildInputs::of_launched(&launched, &project, self.sealing.as_ref()),
            None => Ok(ChildInputs::default()),
        }
    }

    /// Who `session`'s turns' ends are told to, and the incarnation it has
    /// open (0: none), as the board's fold holds them.
    fn owner_and_open(&self, session: &str) -> (Option<runs::Requester>, u32) {
        let projected = self.board.projector();
        let board = projected.board();
        let session = board.session(session);
        (
            session
                .and_then(|session| session.owner.clone())
                .map(|owner| runs::Requester {
                    project_id: owner.project_id,
                    session: owner.session,
                }),
            // 0: none open, which no incarnation is.
            session
                .and_then(|session| session.open_incarnation)
                .unwrap_or(0),
        )
    }

    /// A child that could not be started (`code`, a refusal's or a plan's):
    /// its incarnation ended, and, for its launch (its first incarnation),
    /// its owner told the launch failed (K2's compensation), so nothing is
    /// left owed and the owner holds it no longer.
    async fn launch_refused(&mut self, project_id: &str, at: &RunAt, code: &str) {
        let facts = Facts::new(Arc::clone(&self.edge));
        let _ = facts
            .incarnation_ended(&at.session, at.incarnation, "launch-failed")
            .await;
        if at.incarnation != 1 {
            return;
        }
        let owner = self
            .board
            .projector()
            .board()
            .session(&at.session)
            .and_then(|s| s.owner.clone());
        let child = sessions::SessionRef {
            project_id: project_id.to_string(),
            session: at.session.clone(),
        };
        if let Some(failed) = owner
            .as_ref()
            .and_then(|owner| session_policies::launch_failed(owner, &child, code))
        {
            let _ = self.send(&Sent::from(failed)).await;
        }
    }

    /// The child's session home prepared with its project's context and its
    /// engine started with its launcher's environment, its hooks told its
    /// run and session (they find the daemon themselves): made by the one
    /// launch (T10,
    /// `run_launcher::launch_of`), its program found and its env entries
    /// applied there, then started exactly as made.
    fn spawn_child(
        &self,
        engine: &HostedEngine,
        spawn: Spawn<'_>,
        child: &Planned,
        handed: &ChildInputs,
        bootstrap: Option<Result<(run_ports::Token, &Identity), String>>,
    ) -> Result<(Spawned, Option<String>, Option<run_launcher::Placement>), Box<NotSpawned>> {
        let Spawn {
            project_id,
            at,
            harp,
            ..
        } = spawn;
        // Composed for this launch (T21): her settings read now, where her
        // launcher finds them.
        let (prepares, starts) = engine.launched(&handed.launcher, handed.program.as_ref());
        // The one session-setup path (owner, 2026-11-12): the launcher's,
        // over the child's project's session directories, so a hosted
        // child's home gets what every session's does (the engine's merge,
        // its seeds, her git identity, and what the engine was composed
        // with: her own settings, the program its callbacks run).
        let mut records = self.homes.records(project_id);
        let request = self.child_launch_request(&spawn, child, handed);
        let as_named = |command: &run_ports::TurnCommand| Ok(command.program.clone());
        let finder = self.finder.as_deref();
        let find = |command: &run_ports::TurnCommand| match finder {
            Some(finder) => finder.find_program(command),
            None => as_named(command),
        };
        let made = run_launcher::launch_of(
            run_launcher::LaunchEngines {
                engine: &*prepares,
                child: Some(&*starts),
            },
            &find,
            &mut *records,
            spawn.workspaces,
            &request,
            &self.place.os,
        )
        .map_err(|unprepared| {
            Box::new(NotSpawned {
                detail: unprepared.why.to_string(),
                diagnosis: runs_application::diagnosis_of_cause(unprepared.why.cause()),
            })
        })?;
        let spec = made
            .child
            .ok_or_else(|| format!("{harp}: no child was planned"))?;
        let launcher = self.launcher_of(&at.session)?;
        let transcripts = (engine.transcripts)(&spec);
        let started = match (&self.runners, bootstrap.transpose()?) {
            (Some(runners), Some((bootstrap, who))) => Self::spawn_runner(
                runners,
                crate::RunnerLaunch {
                    who,
                    run: &at.run(),
                    engine: engine.name(),
                    child: Arc::clone(&starts),
                    spec: &spec,
                    launch: &made.launch,
                    launcher,
                    transcripts: transcripts.clone(),
                    bootstrap,
                },
            ),
            _ => starts
                .start(&spec, &made.launch, launcher)
                .map(Spawned::Engine),
        }
        .map_err(|e| {
            // The cause keeps its code and args: the run's end records
            // them, so the catalog says it where it is read.
            Box::new(NotSpawned {
                detail: e.to_string(),
                diagnosis: runs_application::diagnosis_of_cause(&e),
            })
        })?;
        Ok((started, transcripts, made.placed))
    }

    /// The one launch's request for a hosted child (T10): set up, the
    /// child's command, the env entries, its program found, the batch and
    /// length checks, as every launch's.
    fn child_launch_request(
        &self,
        spawn: &Spawn<'_>,
        child: &Planned,
        handed: &ChildInputs,
    ) -> run_launcher::LaunchRequest {
        let Spawn {
            at,
            harp,
            name,
            project_dir,
            ..
        } = *spawn;
        let sent = &handed.env;
        run_launcher::LaunchRequest {
            at: run_ports::LaunchAt {
                // A hosted launch never leaves the daemon: no project id.
                project_id: String::new(),
                session: at.session.clone(),
                harp: harp.to_string(),
                run: at.run(),
                incarnation: at.incarnation,
            },
            kind: run_ports::LaunchKind::Child,
            setup: run_launcher::LaunchSetup {
                home: run_launcher::HomeSetup {
                    harp: harp.to_string(),
                    context: child.context.clone(),
                    interactive: false,
                    cwd: Some(project_dir.to_string()),
                    // The agent's own document for the engine, verbatim
                    // (rulings 133-137), as every launch's.
                    permissions: child.permissions.clone(),
                    session_home: child.settings.session_home,
                    git_user: self.plans.git_user(project_dir, sent),
                    // What the run agent's selection carries, as every
                    // launch's plan does.
                    surfaces: child.surfaces.clone(),
                },
                // Its agent's `workspace` (s4-Q11): the project, or a
                // checkout of its session's own.
                workspace: spawn.workspace.clone(),
                env: self.child_environment(
                    at,
                    name,
                    sent,
                    (handed.program.as_ref(), handed.delegation_limit),
                ),
                // What the daemon sets for the child, which no permit
                // replaces (ruling 78b): its HOME (the session home) and the
                // PATH led by the program's directory.
                owned: vec!["HOME".to_string(), "PATH".to_string()],
            },
            prompt: String::new(),
            // Its own conversation, from its second incarnation on (T19).
            resume: spawn.resume.clone(),
            session_id: None,
            user_home: self.place.user_home.clone(),
            model: child.model.clone(),
            effort: child.effort.clone(),
            settings: child.settings.clone(),
            dotenv: child.dotenv.clone(),
            // claude asks no permission over its stream: unused here.
            child_permissions: run_ports::ChildPermissions::default(),
            session_lock: String::new(),
        }
    }

    /// The last page of the stream `cover` whose event `matches`, as the
    /// cause a child's control cites; none when the stream holds none or does
    /// not read.
    async fn page_of(
        &self,
        cover: &Cover,
        matches: impl Fn(&angzarr_embedded::Any) -> bool,
    ) -> Option<agent_feed_port::Cause> {
        let root = cover.root.as_ref()?;
        let root = uuid::Uuid::from_slice(&root.value)
            .ok()?
            .hyphenated()
            .to_string();
        let pages = self.edge.events(cover, 0).await.ok()?;
        pages
            .iter()
            .rev()
            .find(|page| {
                matches!(&page.body, Some(angzarr_embedded::v1::event_page::Body::Event(any)) if matches(any))
            })
            .map(|page| agent_feed_port::Cause::on(&cover.domain, &root, page.sequence))
    }

    /// The last page of the run `run` (UUID text) whose event `matches`.
    async fn run_page(
        &self,
        run: &str,
        matches: impl Fn(&RunEvent) -> bool,
    ) -> Option<agent_feed_port::Cause> {
        let cover = Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(root_of(run).ok()?),
            edition: None,
        };
        self.page_of(&cover, |any| {
            RunEvent::from_any(any).is_ok_and(|event| matches(&event))
        })
        .await
    }

    /// The `StopRequested` page of the run `run`: what asks its engine's end.
    async fn stop_requested(&self, run: &str) -> Option<agent_feed_port::Cause> {
        self.run_page(run, |event| matches!(event, RunEvent::StopRequested(_)))
            .await
    }

    /// The `RestartOwed` page of `session` (its stable id): what asks its
    /// engine's end to restart it.
    async fn restart_owed(&self, session: &str) -> Option<agent_feed_port::Cause> {
        let cover = Cover {
            domain: sessions::SESSION_DOMAIN.to_string(),
            root: Some(root_of(session).ok()?),
            edition: None,
        };
        self.page_of(&cover, |any| {
            matches!(
                SessionEvent::from_any(any),
                Ok(SessionEvent::RestartOwed(_))
            )
        })
        .await
    }

    /// What each hosted child's runner refused since last asked is no
    /// longer held, and the turn it was held in is owed again: the daemon,
    /// whose plan it is, sends it again.
    fn unhold_the_refused(&mut self) {
        let Some(runners) = &self.runners else {
            return;
        };
        let streams = runners.hosts.streams();
        for (run, hosted) in &mut self.hosted {
            for id in streams.refused(run) {
                if let Some(key) = hosted.held.remove(&id) {
                    self.done.remove(&key);
                }
            }
        }
    }

    /// The runner `launch` is for, spawned by `runners`.
    fn spawn_runner(
        runners: &RunnerHosting,
        launch: crate::RunnerLaunch<'_>,
    ) -> Result<Spawned, run_ports::ChildError> {
        let pid = runners.hosts.spawn(launch)?;
        Ok(Spawned::Runner {
            pid,
            streams: runners.hosts.streams(),
        })
    }

    /// The bootstrap token of `who`'s runner when the daemon hosts its
    /// children under runners, its digest recorded on the run first, so the
    /// runner gate admits the runner's exchange whenever it dials; none when
    /// the daemon hosts them itself.
    async fn bootstrap_of(&self, who: &Identity) -> Option<Result<run_ports::Token, String>> {
        let runners = self.runners.as_ref()?;
        Some(record_bootstrap(&*self.edge, &*runners.tokens, &who.run).await)
    }

    /// What starts the child of `session`: the container launcher when its
    /// session was minted on a container runtime, whose absence refuses the
    /// start (a contained child is never started on the host); the host's
    /// otherwise.
    fn launcher_of(&self, session: &str) -> Result<&dyn RunnerLauncher, String> {
        let contained = self
            .board
            .projector()
            .board()
            .session(session)
            .is_some_and(|held| {
                isolation_axes::Runtime::CONTAINER_WORDS.contains(&held.runtime.as_str())
            });
        match (contained, self.contained.as_deref()) {
            (true, Some(launcher)) => Ok(launcher),
            (true, None) => Err(errmsg::NO_CONTAINER_LAUNCHER.to_string()),
            (false, _) => Ok(self.finder.as_deref().unwrap_or(&Unlaunched)),
        }
    }

    /// The environment a child's engine is started with: its launcher's,
    /// ctxloom's home, `PATH` led by the program's directory (its launcher's
    /// `program`, else the daemon's own), and its run and session (always the
    /// run's own; no endpoint, bearer or certificate: slice 4 U7), and the
    /// delegation limit its grant names.
    fn child_environment(
        &self,
        at: &RunAt,
        name: &str,
        sent: &BTreeMap<String, String>,
        (program, delegation_limit): (Option<&crate::Program>, Option<u32>),
    ) -> BTreeMap<String, String> {
        let mut env = sent.clone();
        env.insert(
            run_ports::DATA_DIR_VARIABLE.to_string(),
            self.place.home.clone(),
        );
        let dir = program
            .map(|program| &program.dir)
            .filter(|dir| !dir.is_empty())
            .or(self.place.program_dir.as_ref());
        if let Some(dir) = dir {
            let path = run_ports::search_path_led_by(
                &self.place.os,
                dir,
                env.get("PATH").map(String::as_str),
            );
            env.insert("PATH".to_string(), path);
        }
        // The grant's limit reaches its MCP server in the environment until the
        // runner's launch context replaces it (R6).
        run_ports::name_the_run(&mut env, &at.run(), at.incarnation, name, delegation_limit);
        env
    }

    /// The resource name of the session `harp` of the project `project_id`
    /// (s3-Q3: what its engine is told in `CTXLOOM_SESSION`), as the index
    /// names it; empty while the project has no harp.
    fn name_of(&self, project_id: &str, harp: &str) -> String {
        let indexes = self.index.projector();
        let index = indexes.index();
        index
            .project_harp(project_id)
            .and_then(|project| sessions::SessionName::new(project, harp).ok())
            .map(|name| name.to_string())
            .unwrap_or_default()
    }

    /// Record what the children said; whether any said anything.
    async fn hear(&mut self) -> bool {
        let exited: Vec<String> = {
            let board = self.board.projector().board();
            self.hosted
                .iter()
                .filter(|(_, hosted)| {
                    // Ended, or gone with its session: a destroy ends a
                    // live session's runs through the kernel and then purges
                    // them, and its engine, which did not exit on its own,
                    // is ended below.
                    match board.run(&hosted.at.session, hosted.at.incarnation) {
                        Some(run) => run.state.ended.is_some(),
                        None => board.session(&hosted.at.session).is_none(),
                    }
                })
                .map(|(run, _)| run.clone())
                .collect()
        };
        let any = !exited.is_empty();
        for run in exited {
            self.exited(&run).await;
        }
        any
    }

    /// The child of `run` exited: its run's end is on the stream (the pump
    /// recorded it as the engine's exit), and the run-end policy ends its
    /// incarnation; what it held is let go.
    async fn exited(&mut self, run: &str) {
        if !self.hosted.contains_key(run) {
            return;
        }
        // Ended to be handed over (s4-Q4): the next daemon re-hosts it.
        let cause = self.end_cause(run);
        // Its run is over and this daemon did not end its engine: one that
        // exited by itself is gone and this is a no-op; one whose run was
        // ended under it (a destroy of its session) is ended now.
        if cause == "runner-exit" {
            let ended = self
                .run_page(run, |event| matches!(event, RunEvent::RunEnded(_)))
                .await;
            if let Some(hosted) = self.hosted.get(run) {
                let _ = hosted.control.end(END_GRACE, ended.as_ref());
            }
        }
        // The run's end is the session's: the run-end policy records it, with
        // the stop cause the run holds for the reason this daemon ended it.
        if let Some(gone) = self.hosted.remove(run) {
            let harp = gone.who.harp.clone();
            self.let_go(&harp, gone);
        }
    }

    /// Why the incarnation of the run `run`, whose engine exited, ends: the
    /// reason this daemon ended its engine (handed over, closed, stopped,
    /// restarted), else its own exit. Each reason is let go of.
    fn end_cause(&mut self, run: &str) -> &'static str {
        let closed = self.closing.remove(run);
        let stopped = self.stopping.remove(run);
        let restarted = self.restarting.remove(run);
        if self.drained.remove(run) {
            return session_policies::ENDED_DRAINED;
        }
        if closed {
            return session_policies::ENDED_CLOSED;
        }
        match (stopped, restarted) {
            (true, _) => STOPPED,
            (false, true) => session_policies::ENDED_RESTARTED,
            (false, false) => "runner-exit",
        }
    }

    /// End every child still hosted (the daemon exits), each given its
    /// grace, and ask every one-shot it hosts to stop (`RequestStop` on its
    /// run's stream).
    pub async fn end_all(&mut self) {
        // The daemon's own exit: nothing recorded asks it.
        for hosted in self.hosted.values() {
            let _ = hosted.control.end(END_GRACE, None);
        }
        for (_, run) in self.hosted_one_shots() {
            self.ask_stop(&run, STOP_SIGNAL).await;
        }
    }
}
