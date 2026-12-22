//! What prepares the daemon's interactive sessions (U5): each on a thread of
//! its own, over the daemon's ONE store (its core shared), in the environment
//! and directory its client sent (S7). Its frontend is the `ctxloom run`
//! command (`ctxloom_compose::frontend`), which starts the prepared TUI.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use angzarr_embedded::angzarr_ports::{CommitNotify, CommitWait};
use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::v1::{event_page, Cover, Uuid};
use angzarr_embedded::Payload;
use ctxloom_compose::frontend::SESSION_STACK;
use ctxloom_compose::oneshot::{runs_over, Driven};
use daemon_application::{
    FrontendReports, Frontended, HostRequest, PreparedLaunches, Seen, TerminalHost, TerminalTold,
    Waits,
};
use host_launcher::HostLauncher;
use prost::Message as _;
use run_application::{Done, RunError};
use run_control::Ended;
use run_ports::{Edge, Launch, LaunchAt, LaunchFailure};
use session_ports::{Held, LockError, SessionLock};

use crate::hosted_oneshots::{hosted_setup, Hosted};

/// What prepares the daemon's interactive sessions (U5): each on a thread of
/// its own, over the daemon's ONE store (its core shared), in the
/// environment and directory its client sent (S7).
pub(crate) struct HostedTerminals {
    pub(crate) core: crate::SharedCore<SqliteStore>,
    /// The daemon's runtime, which each session is driven on.
    pub(crate) runtime: tokio::runtime::Handle,
    pub(crate) home: PathBuf,
    pub(crate) temp: PathBuf,
    /// Seals the secrets of each run's record; the daemon's own key.
    pub(crate) sealing: Arc<dyn run_ports::Sealing>,
    /// Where each run's loadout reads the files it names.
    pub(crate) loadouts: Arc<dyn run_application::LoadoutSource>,
}

impl HostedTerminals {
    fn launches(&self) -> StoreLaunches<impl Edge + 'static> {
        StoreLaunches {
            edge: self.core.edge(),
            runtime: self.runtime.clone(),
            sealing: Arc::clone(&self.sealing),
        }
    }
}

impl TerminalHost for HostedTerminals {
    fn launch_of(&self, run: &str) -> Option<Launch> {
        self.launches().read(run)
    }

    // Spawns the thread a prepared session runs on; the acceptance tests
    // drive it (run.feature's daemon Rule, j002700).
    #[cfg_attr(test, mutants::skip)]
    fn host(
        &self,
        request: HostRequest,
        told: TerminalTold,
    ) -> Option<std::thread::JoinHandle<()>> {
        let core = self.core.clone();
        let runtime = self.runtime.clone();
        let (home, temp) = (self.home.clone(), self.temp.clone());
        let sealing = Arc::clone(&self.sealing);
        let loadouts = Arc::clone(&self.loadouts);
        let spawned = std::thread::Builder::new()
            .name("ctxloom-terminal".to_string())
            // A session's whole run is driven on it (the plan, the set-up,
            // the launcher): more than a thread's default stack holds.
            .stack_size(SESSION_STACK)
            .spawn({
                let told = told.clone();
                move || {
                    let hosted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        runtime.block_on(Box::pin(host_terminal(
                            core,
                            (&home, &temp),
                            request,
                            (told.clone(), sealing, loadouts),
                        )))
                    }));
                    let done = hosted.unwrap_or_else(|_| Done {
                        result: Err(RunError::NotStarted {
                            detail: "the daemon's session panicked".to_string(),
                        }),
                        notices: Vec::new(),
                    });
                    told.done(&done);
                }
            });
        match spawned {
            Ok(thread) => Some(thread),
            Err(e) => {
                told.done(&Done::<Ended> {
                    result: Err(RunError::NotStarted {
                        detail: format!("no thread for the session: {e}"),
                    }),
                    notices: Vec::new(),
                });
                None
            }
        }
    }
}

/// A session's lock the daemon does not take: its frontend does.
struct Unheld;

impl SessionLock for Unheld {
    fn hold(&mut self, _: &str) -> Result<Held, LockError> {
        Ok(Held::new(()))
    }
}

/// One prepared session, start to end (`Runs::interactive` over the
/// daemon's core, in its client's wiring), its launch handed to its
/// frontend by the runner.
async fn host_terminal(
    core: crate::SharedCore<SqliteStore>,
    places: (&Path, &Path),
    request: HostRequest,
    (told, sealing, loadouts): (
        TerminalTold,
        Arc<dyn run_ports::Sealing>,
        Arc<dyn run_application::LoadoutSource>,
    ),
) -> Done<Ended> {
    let hosted = match hosted_setup(places, &request, &core.edge()).await {
        Ok(hosted) => hosted,
        Err((error, notices)) => {
            return Done {
                result: Err(error),
                notices,
            }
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
    let fs = wiring.fs();
    let locks = liveness::LockFiles::new(Arc::clone(&fs), wiring.home(), project.0.id.clone());
    let said = told.clone();
    let runner = Frontended {
        told,
        project_harp: project.1.clone(),
        reports: Arc::new(StoreReports {
            edge: core.edge(),
            runtime: tokio::runtime::Handle::current(),
            followed: std::sync::Mutex::default(),
        }),
        launches: Arc::new(StoreLaunches {
            edge: core.edge(),
            runtime: tokio::runtime::Handle::current(),
            sealing: Arc::clone(&sealing),
        }),
        waits: Arc::new(Waited::new(
            tokio::runtime::Handle::current(),
            core.store_handle(),
        )),
        lock_path: Arc::new(move |harp: &str| locks.path(harp).display().to_string()),
        finder: Arc::new(HostLauncher::default().searching(Arc::clone(&fs))),
    };
    let driven = Driven {
        runner,
        locks: Box::new(Unheld),
        sealing,
        holder: request.holder.clone(),
    };
    let mut runs = runs_over(
        &wiring,
        library,
        &output_dir,
        driven,
        core,
        project,
        &program,
    )
    .sourcing(loadouts)
    .telling(Box::new(move |placement| {
        said.noticed(placement.notices.clone());
    }));
    let mut done = runs.interactive(&request.flags, &request.request).await;
    // Every part of the run let go before it is told over: the daemon
    // closes its store once nothing holds it.
    drop(runs);
    let mut notices = synced;
    notices.append(&mut done.notices);
    done.notices = notices;
    done
}

/// The daemon's clock and the store's commit signal, for a session waiting on
/// its frontend: a wait ends at the first commit through the daemon's store
/// handles after it was armed, or at its deadline when it has one.
struct Waited<N> {
    since: Instant,
    runtime: tokio::runtime::Handle,
    /// The store whose commits end a wait.
    commits: Arc<N>,
    /// The wait armed by the last `arm`; the store's own signal, read by this
    /// session alone.
    armed: std::sync::Mutex<Option<CommitWait>>,
}

impl<N: CommitNotify> Waited<N> {
    fn new(runtime: tokio::runtime::Handle, commits: Arc<N>) -> Waited<N> {
        Waited {
            since: Instant::now(),
            runtime,
            commits,
            armed: std::sync::Mutex::default(),
        }
    }
}

impl<N: CommitNotify + 'static> Waits for Waited<N> {
    fn elapsed(&self) -> Duration {
        self.since.elapsed()
    }

    fn arm(&self) {
        *self
            .armed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(self.commits.next_commit());
    }

    // Blocks the session's own thread on the store's commit signal, awaited
    // on the daemon's runtime (this thread is inside `block_on`, so it
    // cannot await itself).
    fn wait(&self, deadline: Option<Duration>) {
        let armed = self
            .armed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap_or_else(|| self.commits.next_commit());
        let (tell, heard) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            match deadline {
                Some(deadline) => {
                    let _ = tokio::time::timeout(deadline, armed).await;
                }
                None => armed.await,
            }
            let _ = tell.send(());
        });
        let _ = heard.recv();
    }
}

/// The frontend's reports as the daemon's store holds them: read from the
/// run's stream and the session's, on the daemon's runtime, the session's
/// thread waiting for the answer.
/// The launch of a prepared session, on its run's stream: its environment's
/// values sealed to the project's key, the rest the encoding of the wire's
/// `Launch`.
pub(crate) struct StoreLaunches<E> {
    pub(crate) edge: Arc<E>,
    pub(crate) runtime: tokio::runtime::Handle,
    pub(crate) sealing: Arc<dyn run_ports::Sealing>,
}

/// What a value of the launch's environment is sealed for.
fn env_field(name: &str) -> String {
    format!("launch-env:{name}")
}

fn unrecorded(detail: impl ToString) -> LaunchFailure {
    LaunchFailure {
        deterministic: false,
        detail: detail.to_string(),
    }
}

impl<E: Edge + 'static> PreparedLaunches for StoreLaunches<E> {
    fn record(&self, launch: &Launch) -> Result<(), LaunchFailure> {
        let project = launch.at.project_id.as_str();
        let mut wire = daemon_api_contract::launch::to_wire(launch);
        let env = std::mem::take(&mut wire.env)
            .into_iter()
            .map(|var| {
                let sealed =
                    self.sealing
                        .seal(project, &env_field(&var.name), var.value.as_bytes())?;
                Ok(runs::EnvEntry {
                    name: var.name,
                    value: runs::SealedValue { sealed },
                })
            })
            .collect::<Result<Vec<_>, run_ports::SealingError>>()
            .map_err(unrecorded)?;
        let fact = runs::RecordLaunchPrepared {
            launch: runs::PreparedLaunch {
                launch: wire.encode_to_vec(),
                env,
            },
        };
        let book = sessions::fact_book(
            cover(runs::RUN_DOMAIN, &launch.at.run).map_err(unrecorded)?,
            &fact,
            &format!("prepared:{}", launch.at.run),
        );
        let edge = Arc::clone(&self.edge);
        let (tell, heard) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            let _ = tell.send(edge.record(book).await.map(|_| ()).map_err(unrecorded));
        });
        heard
            .recv()
            .map_err(|_| unrecorded("the daemon's runtime ended"))?
    }
}

impl<E: Edge + 'static> StoreLaunches<E> {
    /// The launch `run`'s stream holds, its environment opened.
    pub(crate) fn read(&self, run: &str) -> Option<Launch> {
        let edge = Arc::clone(&self.edge);
        let run_cover = cover(runs::RUN_DOMAIN, run).ok()?;
        let (tell, heard) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            let _ = tell.send(edge.events(&run_cover, 0).await.unwrap_or_default());
        });
        let pages = heard.recv().ok()?;
        let prepared = bodies(&pages).find_map(|any| match runs::RunEvent::from_any(any) {
            Ok(runs::RunEvent::LaunchPrepared(prepared)) => Some(prepared.launch),
            _ => None,
        })?;
        let mut wire = daemon_proto::v1::Launch::decode(prepared.launch.as_slice()).ok()?;
        let project = wire.at.as_ref()?.project_id.clone();
        for entry in prepared.env {
            let plain = self
                .sealing
                .open(&project, &env_field(&entry.name), &entry.value.sealed)
                .ok()?;
            wire.env.push(daemon_proto::v1::EnvVar {
                name: entry.name,
                value: String::from_utf8_lossy(&plain).into_owned(),
            });
        }
        daemon_api_contract::launch::from_wire(&wire)
    }
}

struct StoreReports<E> {
    edge: Arc<E>,
    runtime: tokio::runtime::Handle,
    followed: std::sync::Mutex<Followed>,
}

/// How far this frontend's reports have been read: the next page of each
/// stream to ask for, and what the pages before them came to.
#[derive(Default)]
struct Followed {
    run_from: u64,
    session_from: u64,
    seen: Seen,
}

/// The position after the last of `pages`, or `from` when there are none.
fn after(pages: &[angzarr_embedded::v1::EventPage], from: u64) -> u64 {
    pages
        .last()
        .map_or(from, |page| page.sequence.map_or(0, |at| at.sequence) + 1)
}

/// The pages `cover`'s stream gained from `from` on. A head that has not moved
/// past `from` answers none, without a read: only a stream that did move is
/// read, and then from `from`, never from its start. A head that cannot be
/// had is no proof of a still stream, so that stream is read. A stream that
/// cannot be read is an error, never an empty gain.
async fn gained<E: Edge>(
    edge: &E,
    cover: &Cover,
    from: u64,
) -> Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError> {
    if edge.head(cover).await.is_ok_and(|head| head <= from) {
        return Ok(Vec::new());
    }
    edge.events(cover, from).await
}

/// The stream of `domain` whose root is `id` (UUID text).
fn cover(domain: &str, id: &str) -> Result<Cover, sessions::IdInvalid> {
    let root = sessions::parse_id(id)?;
    Ok(Cover {
        aggregate: domain.to_string(),
        root: Some(Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    })
}

impl<E: Edge + 'static> FrontendReports for StoreReports<E> {
    fn seen(&self, at: &LaunchAt) -> Seen {
        let edge = Arc::clone(&self.edge);
        let mut followed = self
            .followed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (Ok(run), Ok(session)) = (
            cover(runs::RUN_DOMAIN, &at.run),
            cover(sessions::SESSION_DOMAIN, &at.session),
        ) else {
            return followed.seen.clone();
        };
        let (run_from, session_from) = (followed.run_from, followed.session_from);
        let (tell, heard) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            let gained = async {
                let run = gained(&*edge, &run, run_from).await?;
                let session = gained(&*edge, &session, session_from).await?;
                Ok::<_, angzarr_embedded::StoreError>((run, session))
            };
            let _ = tell.send(gained.await);
        });
        let Ok(read) = heard.recv() else {
            return followed.seen.clone();
        };
        let (run, session) = match read {
            Ok(gained) => gained,
            // The positions stay where they were, so the pass after reads
            // the same pages again; the failure is what this one reports.
            Err(error) => {
                followed.seen.failed = Some(LaunchFailure {
                    deterministic: false,
                    detail: error.to_string(),
                });
                return followed.seen.clone();
            }
        };
        followed.run_from = after(&run, run_from);
        followed.session_from = after(&session, session_from);
        followed.seen = seen_in(std::mem::take(&mut followed.seen), &run, &session);
        followed.seen.clone()
    }
}

/// What the frontend's reports came to, as the run's and the session's
/// pages gained hold them, on top of what `seen` already came to: the start's pid, the run's end (its exit, or, before
/// any start, why it never started), and whether the session was closed.
fn seen_in(
    mut seen: Seen,
    run: &[angzarr_embedded::v1::EventPage],
    session: &[angzarr_embedded::v1::EventPage],
) -> Seen {
    for any in bodies(run) {
        match runs::RunEvent::from_any(any) {
            Ok(runs::RunEvent::RunnerStartedRecorded(started)) => seen.started = Some(started.pid),
            Ok(runs::RunEvent::RunEnded(ended)) => match seen.started {
                Some(_) => {
                    seen.exited = Some(run_ports::Exit {
                        code: ended.exit_code,
                        signal: ended.exit_signal,
                    })
                }
                None => {
                    seen.failed = Some(LaunchFailure {
                        deterministic: true,
                        detail: ended.detail,
                    })
                }
            },
            _ => {}
        }
    }
    seen.closed |= bodies(session).any(|any| any.type_url.ends_with(".SessionClosed"));
    seen
}

fn bodies(
    pages: &[angzarr_embedded::v1::EventPage],
) -> impl Iterator<Item = &angzarr_embedded::Any> {
    pages.iter().filter_map(|page| match &page.body {
        Some(event_page::Body::Event(any)) => Some(any),
        _ => None,
    })
}

#[cfg(test)]
#[path = "hosted_terminals.test.rs"]
mod tests;
