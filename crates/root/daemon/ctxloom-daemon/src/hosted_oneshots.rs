//! What hosts the daemon's one-shots (U4, T7; owner s4-Q8): each on a thread
//! of its own, the run use case's one-shot over the daemon's ONE store (its
//! core shared), in the environment and working directory its client sent,
//! so it is planned, its dependencies pulled and its engine set up and driven
//! exactly as a process there would. The command is its client
//! (`ctxloom_compose::oneshot::client_one_shot`).

use std::path::Path;
use std::sync::Arc;

use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::Catalog;
use coded_diagnostic::Report;
use ctxloom_compose::oneshot::{runs_over, sync_at_start, tell_project, Driven};
use embedded_edge::EmbeddedEdge;
use harp_names::HarpNames;
use library_application::{Library, OUTPUT_DIR_DEFAULT};
use ports::Project;
use run_application::{Core, Done, RunError};
use run_control::Answer;
use run_ports::Edge;

use crate::{CoreStores, InProcessCore, Wiring};

impl Core for InProcessCore<SqliteStore> {
    type Edge = EmbeddedEdge<CoreStores<SqliteStore>>;
    type Store = SqliteStore;

    fn edge(&self) -> Arc<Self::Edge> {
        InProcessCore::edge(self)
    }

    fn store(&self) -> &SqliteStore {
        InProcessCore::store(self)
    }

    fn catalog(&self) -> &Catalog {
        InProcessCore::catalog(self)
    }
}

impl Core for crate::SharedCore<SqliteStore> {
    type Edge = EmbeddedEdge<CoreStores<SqliteStore>>;
    type Store = SqliteStore;

    fn edge(&self) -> Arc<Self::Edge> {
        crate::SharedCore::edge(self)
    }

    fn store(&self) -> &SqliteStore {
        crate::SharedCore::store(self)
    }

    fn catalog(&self) -> &Catalog {
        crate::SharedCore::catalog(self)
    }
}

/// What a hosted one-shot is run with besides its core: where its placement
/// is told, the key its record's secrets are sealed with, the run log its
/// stop is read from and where its loadout reads the files it names.
type Hosting = (
    daemon_application::Told,
    Arc<dyn run_ports::Sealing>,
    Arc<dyn daemon_application::RunLog>,
    Arc<dyn run_application::LoadoutSource>,
);

/// What hosts the daemon's one-shots (U4, T7; owner s4-Q8): each on a
/// thread of its own, the run use case's one-shot over the daemon's ONE
/// store (its core shared), in the environment and working directory its
/// client sent (S7), so it is planned, its dependencies pulled and its
/// engine set up and driven exactly as a process there would. Its engine
/// runs under the daemon; its session's lock and its run's are the
/// daemon's.
pub(crate) struct HostedOneShots {
    pub(crate) core: crate::SharedCore<SqliteStore>,
    /// The daemon's runtime, which each one-shot is driven on.
    pub(crate) runtime: tokio::runtime::Handle,
    /// ctxloom's home, the daemon's (a client's is the same, M11).
    pub(crate) home: std::path::PathBuf,
    pub(crate) temp: std::path::PathBuf,
    /// Seals the secrets of each run's record; the daemon's own key.
    pub(crate) sealing: Arc<dyn run_ports::Sealing>,
    /// The run streams a hosted one-shot follows for the stop asked of it.
    pub(crate) log: Arc<dyn daemon_application::RunLog>,
    /// Where each run's loadout reads the files it names.
    pub(crate) loadouts: Arc<dyn run_application::LoadoutSource>,
    /// Where a distill run's answer is written once its run has ended.
    pub(crate) distilling: HostedDistilling,
}

/// The write of a distill run's answer, bound late: the daemon's API that
/// makes it is built after the one-shots it hosts. INTERIM (owner ruling Q2): the
/// distilled file is written HOST-SIDE by the effect that hosts the distill
/// run, through the daemon's own API; the runner client does not write it yet.
///
/// Bound WEAKLY: the write holds the daemon's API, which holds the one-shots
/// that hold this, so a strong binding is a reference cycle that keeps every
/// holder of the store alive past the daemon's exit, and its store unclosed.
/// The launcher owns the write; once it is dropped nothing is bound.
///
/// What cannot be written is SAID in the daemon's log (`said`), never passed
/// over: a distill's answer that is not written is a loss someone must see.
#[derive(Clone)]
pub(crate) struct HostedDistilling {
    write: Arc<std::sync::OnceLock<std::sync::Weak<dyn daemon_application::Distilling>>>,
    said: Said,
}

/// A line for the daemon's log.
pub(crate) type Said = Arc<dyn Fn(&str) + Send + Sync>;

impl HostedDistilling {
    /// A slot with no write bound, whose lines go to `said`.
    pub(crate) fn new(said: Said) -> HostedDistilling {
        HostedDistilling {
            write: Arc::default(),
            said,
        }
    }

    /// Bind the write; a second binding changes nothing.
    pub(crate) fn set(&self, distilling: &Arc<dyn daemon_application::Distilling>) {
        let _ = self.write.set(Arc::downgrade(distilling));
    }

    fn say(&self, line: &str) {
        (self.said)(line);
    }

    /// The write, while its owner still holds it.
    fn bound(&self) -> Option<Arc<dyn daemon_application::Distilling>> {
        self.write.get().and_then(std::sync::Weak::upgrade)
    }
}

impl daemon_application::OneShotHost for HostedOneShots {
    // Spawns the thread a hosted one-shot runs on; the acceptance tests
    // drive it (run.feature's daemon Rule, j002700).
    #[cfg_attr(test, mutants::skip)]
    fn host(
        &self,
        request: daemon_application::HostRequest,
        told: daemon_application::Told,
    ) -> Option<std::thread::JoinHandle<()>> {
        let stop = host_launcher::Stop::new();
        let core = self.core.clone();
        let runtime = self.runtime.clone();
        let (home, temp) = (self.home.clone(), self.temp.clone());
        let sealing = Arc::clone(&self.sealing);
        let log = Arc::clone(&self.log);
        let loadouts = Arc::clone(&self.loadouts);
        let distilling = self.distilling.clone();
        let spawned = std::thread::Builder::new()
            .name("ctxloom-one-shot".to_string())
            // The whole run is driven on it (the plan, the enqueue with its
            // launch spec, the set-up, the launcher), as a terminal's is:
            // more than a thread's default stack holds.
            .stack_size(ctxloom_compose::frontend::SESSION_STACK)
            .spawn({
                let told = told.clone();
                move || {
                    let hosted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        runtime.block_on(host_one_shot(
                            core,
                            (&home, &temp),
                            request,
                            stop,
                            (told.clone(), sealing, log, loadouts),
                            distilling,
                        ))
                    }));
                    let panicked = || Done {
                        result: Err(RunError::NotStarted {
                            detail: "the daemon's one-shot panicked".to_string(),
                        }),
                        notices: Vec::new(),
                    };
                    let done = hosted.unwrap_or_else(|_| panicked());
                    told.done(done);
                }
            });
        match spawned {
            Ok(thread) => Some(thread),
            Err(e) => {
                told.done(Done {
                    result: Err(RunError::NotStarted {
                        detail: format!("no thread for the one-shot: {e}"),
                    }),
                    notices: Vec::new(),
                });
                None
            }
        }
    }
}

/// The wiring a hosted one-shot is planned and driven in: its client's
/// environment and working directory (S7), with ctxloom's `home`.
pub(crate) fn hosted_wiring(
    home: &Path,
    temp: &Path,
    request: &daemon_application::HostRequest,
) -> Wiring {
    crate::caller_wiring(
        home,
        temp,
        (&request.cwd, None),
        request
            .env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    )
}

/// What a run the daemon hosts is planned and driven in (a hosted
/// one-shot's and a prepared session's alike): its client's wiring (S7), the
/// library over it, where its outputs go, what the start's pull said, and
/// its project, told and named.
pub(crate) struct Hosted {
    pub(crate) wiring: Wiring,
    pub(crate) library: Library,
    pub(crate) output_dir: String,
    /// What the dependencies' pull at the run's start said (`sync.on_run`).
    pub(crate) synced: Vec<library_application::Notice>,
    pub(crate) project: (Project, String),
    /// The program its callbacks run: its client's, else the daemon's own.
    pub(crate) program: ctxloom_compose::program::Program,
}

/// The set-up of a run the daemon hosts for `request`: the dependencies
/// pulled first when `sync.on_run` asks. What failed, and what was said
/// before it did, otherwise.
pub(crate) async fn hosted_setup<E: run_ports::Edge>(
    (home, temp): (&Path, &Path),
    request: &daemon_application::HostRequest,
    edge: &Arc<E>,
) -> Result<Hosted, (RunError, Vec<library_application::Notice>)> {
    let wiring = hosted_wiring(home, temp, request);
    let deps = match ctxloom_compose::compose::build_deps(&wiring) {
        Ok(deps) => std::rc::Rc::new(deps),
        Err(e) => return Err((RunError::Project(Report::of(&e)), Vec::new())),
    };
    let remotes: std::rc::Rc<dyn deps_ports::RemoteLibrary> = deps.clone();
    let library = match ctxloom_compose::library_build::build_over(&wiring, remotes) {
        Ok(library) => library,
        Err(e) => return Err((RunError::Project(Report::of(&e)), Vec::new())),
    };
    let settings = library.run_settings(&request.flags);
    let output_dir = settings
        .as_ref()
        .map_or_else(|| OUTPUT_DIR_DEFAULT.to_string(), |s| s.output_dir.clone());
    // Before the run is planned, so the plan sees what was installed.
    let synced = match &settings {
        Some(settings) => {
            let puller = ctxloom_compose::compose::RunStartPuller(deps);
            sync_at_start(settings.on_run, || setup_application::Puller::pull(&puller))
        }
        None => Vec::new(),
    };
    // A run names its project's id, which writes into the project's
    // `.ctxloom`: where a root is named and has none, that is no project to
    // run in, and nothing is written for it.
    if let (Some(root), None) = (wiring.ctxloom_project(), wiring.made_project()) {
        let refused = ctxloom_compose::LibError::ProjectNotMade {
            root: root.display().to_string(),
        };
        return Err((RunError::Project(Report::of(&refused)), synced));
    }
    let project = match tell_project(wiring.fs(), wiring.environment(), HarpNames) {
        Ok(project) => project,
        Err(e) => return Err((RunError::Project(e), synced)),
    };
    // Named by the daemon at its client's resolution; a client outside a
    // project's (its parent `users/me`) is named here.
    let project_harp = match &request.project {
        Some(named) => named.harp.clone(),
        // Through the daemon's own edge (ONE WRITER), never a second
        // connection to the store.
        None => match sessions_application::name_through(
            &mut crate::EdgeDispatch {
                edge: Arc::clone(edge),
            },
            &project,
            &crate::fresh_project_harps(),
        )
        .await
        {
            Ok(named) => named.harp,
            Err(e) => return Err((RunError::Project(Report::of(&e)), synced)),
        },
    };
    Ok(Hosted {
        wiring,
        library,
        output_dir,
        synced,
        project: (project, project_harp),
        program: ctxloom_compose::program::of_client(request.program.as_ref()),
    })
}

/// One hosted one-shot, start to end (`Runs::one_shot` over the daemon's
/// core, in its client's wiring): the dependencies pulled first when
/// `sync.on_run` asks, its placement told as soon as it is placed.
async fn host_one_shot(
    core: crate::SharedCore<SqliteStore>,
    places: (&Path, &Path),
    request: daemon_application::HostRequest,
    stop: host_launcher::Stop,
    (told, sealing, log, loadouts): Hosting,
    distilling: HostedDistilling,
) -> Done<Answer> {
    let edge = core.edge();
    let hosted = match hosted_setup(places, &request, &edge).await {
        Ok(hosted) => hosted,
        Err((error, notices)) => {
            let done = Done {
                result: Err(error),
                notices,
            };
            record_title_failure(&edge, &request.request, &done).await;
            return done;
        }
    };
    let Hosted {
        wiring,
        library,
        output_dir,
        synced,
        project,
        program,
    } = hosted;
    let stop_handle = stop.clone();
    let stop_edge = Arc::clone(&edge);
    let follower: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> = Arc::default();
    // The run it was placed as, for the write that follows its answer.
    let placed_run: Arc<std::sync::Mutex<Option<String>>> = Arc::default();
    let mut runs = runs_over(
        &wiring,
        library,
        &output_dir,
        Driven::here(&wiring, &project.0.id, stop, sealing),
        core,
        project,
        &program,
    )
    .sourcing(loadouts)
    .beside(synced)
    .telling(Box::new({
        let follower = Arc::clone(&follower);
        let placed_run = Arc::clone(&placed_run);
        move |placed| {
            told.placed(placed);
            *placed_run
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(placed.run.clone());
            // Its stop is `RequestStop` on its run's stream: followed here,
            // and answered by stopping its engine, its end the stop's. A
            // read that failed every try leaves a stop no way to arrive, so
            // the run is stopped, rather than left running past its client's
            // reach, and the stop records the read error as its reason.
            let (log, run, stop) = (Arc::clone(&log), placed.run.clone(), stop_handle.clone());
            let edge = Arc::clone(&stop_edge);
            *follower
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(tokio::spawn(async move {
                    match daemon_application::stop_requested(&*log, &run, 0, &read_retry()).await {
                        Ok(None) => {}
                        Ok(Some(_)) => stop.request(),
                        Err(error) => {
                            let reason = daemon_application::unreadable_reason(&error);
                            if let Some(book) = crate::run_record::stop_book(&run, &reason) {
                                let _ = edge.handle(book).await;
                            }
                            stop.request();
                        }
                    }
                }));
        }
    }));
    let done = runs.one_shot(&request.flags, &request.request).await;
    if let Some(follower) = follower
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        follower.abort();
    }
    // Every part of the run let go (its edges) before it is told over: the daemon closes its store once its one-shots have ended.
    drop(runs);
    record_title_failure(&edge, &request.request, &done).await;
    let run = placed_run
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    write_distillation(&distilling, &request.request, run, &done).await;
    done
}

/// The distilled form of a distill run's recorded answer, written once its run
/// has ended with an answer, and what it came to recorded on the run
/// (`RecordDistillWritten`, keyed `distill:<run>`, so a resend writes once). A
/// run that is no distill's, or ended without an answer, writes nothing.
async fn write_distillation(
    distilling: &HostedDistilling,
    request: &run_control::OneShot,
    run: Option<String>,
    done: &Done<Answer>,
) {
    let Some(purpose) = request.distill.clone() else {
        return;
    };
    let Some(run) = run else {
        distilling.say("a distill run was not placed: its answer was not written");
        return;
    };
    let answer = match &done.result {
        Ok(answer) => answer,
        Err(error) => {
            distilling.say(&format!(
                "distill run {run} ended without an answer ({error}): nothing was written"
            ));
            return;
        }
    };
    let Some(write) = distilling.bound() else {
        distilling.say(&format!(
            "the distill write is not bound (the daemon is leaving): the answer of run {run} was not written"
        ));
        return;
    };
    let due = run_control::DistillDue {
        run: run.clone(),
        session: answer.session.clone(),
        purpose,
        answer: answer.answer.clone(),
    };
    if let Err(error) = write.write(due).await {
        distilling.say(&format!("the distill write of run {run} failed: {error}"));
    }
}

/// How a stop follower treats a failing read: SQLite's busy and locked errors
/// pass within moments, so it tries five times, 100 ms longer each time (one
/// second in all), before the run is stopped for an unreadable store.
fn read_retry() -> daemon_application::Retry {
    daemon_application::Retry::bounded(
        5,
        std::time::Duration::from_millis(100),
        Arc::new(|pause| Box::pin(tokio::time::sleep(pause))),
    )
}

/// What an error of a titler's run says about trying again, by its VARIANT,
/// never its text: a launch the plan or the run's rules refuse, or whose
/// pieces cannot be had, needs a change before another try can differ; an end
/// without an answer may do better later. `None` for an end the daemon
/// caused: that is no failure of the titler, and its attempt is owed again.
fn failure_kind(error: &run_application::RunError) -> Option<sessions::TitleFailureKind> {
    use run_application::RunError;
    use sessions::TitleFailureKind::{NeedsChange, Retryable};
    match error {
        RunError::Plan(_)
        | RunError::Refused(_)
        | RunError::Project(_)
        | RunError::Resume(_)
        | RunError::IdInvalid(_)
        | RunError::TooLong(_)
        | RunError::BatchArguments(_)
        | RunError::Sealing(_)
        | RunError::ProgramNotFound(_) => Some(NeedsChange),
        RunError::Stopped { .. } => None,
        RunError::Lock(_)
        | RunError::Session(_)
        | RunError::Launch(_)
        | RunError::NotStarted { .. }
        | RunError::Turn { .. }
        | RunError::EmptyAnswer
        | RunError::NotEnded { .. } => Some(Retryable),
    }
}

/// The fact a titler's failure records on the session it was for: its run
/// could not be hosted or ended without an answer, said by the code of its
/// error (never a secret), its kind by the error's variant. None for a run
/// that is no titler's, or answered, or ended by the daemon.
fn title_failure(
    request: &run_control::OneShot,
    done: &Done<Answer>,
) -> Option<session_policies::KeyedFact<sessions::RecordTitleFailed>> {
    let purpose = request.titling.as_ref()?;
    let error = done.result.as_ref().err()?;
    let failure = session_policies::TitleFailure {
        reason: coded_diagnostic::Diagnostic::code(error).to_string(),
        kind: failure_kind(error)?,
        inputs: purpose.inputs.clone(),
    };
    session_policies::title_failed(purpose, &failure)
}

/// Record that failure on the session's stream (event-sourced: the board
/// stops owing the session that title, the session shows why), once for the
/// attempt, its key making a resend a duplicate. A write that fails is left:
/// the session stays owed and is hosted again.
async fn record_title_failure(
    edge: &Arc<EmbeddedEdge<CoreStores<SqliteStore>>>,
    request: &run_control::OneShot,
    done: &Done<Answer>,
) {
    if let Some(failed) = title_failure(request, done) {
        let _ = edge.handle(failed.book()).await;
    }
}

#[cfg(test)]
#[path = "hosted_oneshots.test.rs"]
mod tests;
