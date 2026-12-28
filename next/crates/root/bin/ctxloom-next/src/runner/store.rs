//! One run's App on a file of its own: the run aggregate, the policy that reports it, and, for the run this process
//! began, the reactors.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::notices::Listener;
use angzarr_bus_nats::{CommandReceiver, CommandSender};
use angzarr_embedded::angzarr_bus::Stop;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::{
    Accepted, AcceptedSync, CommandResult, CommandSyncResult, HandleSyncRequest, RecordSyncRequest,
};
use angzarr_embedded::v1::{CommandBook, Cover, ReferenceBook};
use angzarr_embedded::{BoxFuture, CodedError, CommandHandlerCoordinatorService, Deadline};
use angzarr_embedded::{Registry, Remote};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::sqlx::{self, Connection as _};
use angzarr_store_sqlite::{connect, SqliteStore};
use file_system::Fs;
use run::default_run::DefaultRun;
use runner_app::default_asker::DefaultAsker;
use runner_app::default_clearer::DefaultClearer;
use runner_app::default_feeder::DefaultFeeder;
use runner_app::default_starter::DefaultStarter;
use runner_app::default_stopper::DefaultStopper;
use runner_app::default_to_worker::DefaultToWorker;
use runner_app::{Handling, Names};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use worker_ports::WorkerName;

use crate::error::{boxed, Failure, NextError};

pub type Shop = App<Arc<SqliteStore>>;

/// How long a call to the daemon's worker is given before it fails. The runner's own: the daemon may be away (a send to a daemon that
/// is away is held and sent again; a call that is given and does not answer in time is a failure of the event, as before).
const WORKER_WITHIN: Duration = Duration::from_secs(10);

/// How often what was set aside is put back by the task of [`receive`], besides at each notice of the daemon.
/// [inferred] The notice does it at once; this is for a daemon whose notice was missed.
pub const PUT_BACK_AFTER: Duration = Duration::from_secs(30);

fn failed(what: &str, e: impl std::fmt::Display) -> Failure {
    boxed(NextError::RunnerFailed {
        why: format!("{what}: {e}"),
    })
}

/// What a store that does not open is, for the person: damaged, which is the one thing that setting aside answers, or any other
/// failure (a lock that is held, a right that is missing, a full disk), which passes or is mended where it is and is never
/// answered by moving the record away. The store tells them apart itself (`StoreError::Damaged`).
fn cannot_open(
    worker: &WorkerName,
    file: &Path,
    what: &str,
    e: angzarr_embedded::StoreError,
) -> Failure {
    match e {
        angzarr_embedded::StoreError::Damaged { .. } => boxed(NextError::RunRecordDamaged {
            worker: worker.to_string(),
            file: file.display().to_string(),
            problem: e.to_string(),
        }),
        other => failed(what, other),
    }
}

/// SQLite's primary result codes for a file that is malformed (`SQLITE_CORRUPT`) and one that is no database at all (`SQLITE_NOTADB`).
const CORRUPT: u64 = 11;
const NOT_A_DATABASE: u64 = 26;

/// Whether the record at `file` can be opened, reading only: nothing is written to it, or moved. No file is no fault. The store's
/// first read, of its schema, is where a file that is no database shows.
pub async fn check(fs: &dyn Fs, worker: &WorkerName, file: &Path) -> Result<(), Failure> {
    if !fs.exists(file).unwrap_or(false) {
        return Ok(());
    }
    let mut one = connect::reading(file, &connect::Settings::default())
        .await
        .map_err(|e| cannot_open(worker, file, "the run's record", e))?;
    // The schema is read first (a file that is no database shows there), then every page of the file is looked at: a record with one
    // bad page inside reads as one with no events otherwise, and the run could never be settled or set aside. `quick_check` reads each
    // page once and does not look up each index entry in its table: the cost is that of reading the file.
    let read = match sqlx::query("SELECT count(*) FROM sqlite_master")
        .fetch_one(&mut one)
        .await
    {
        Ok(_) => sqlx::query_scalar::<_, String>("PRAGMA quick_check(1)")
            .fetch_all(&mut one)
            .await
            .map(|lines| lines.into_iter().find(|line| line != "ok")),
        Err(e) => Err(e),
    };
    let _ = one.close().await;
    match read {
        Ok(None) => Ok(()),
        Ok(Some(problem)) => Err(boxed(NextError::RunRecordDamaged {
            worker: worker.to_string(),
            file: file.display().to_string(),
            problem,
        })),
        Err(e) => {
            let code = e
                .as_database_error()
                .and_then(|d| d.code())
                .and_then(|c| c.parse::<u64>().ok())
                .map(|c| c & 0xff);
            match code {
                Some(CORRUPT | NOT_A_DATABASE) => Err(boxed(NextError::RunRecordDamaged {
                    worker: worker.to_string(),
                    file: file.display().to_string(),
                    problem: e.to_string(),
                })),
                _ => Err(failed("the run's record", e)),
            }
        }
    }
}

/// What a run's App is made of.
pub struct Parts<'a> {
    pub nats: &'a async_nats::Client,
    pub names: Arc<Names>,
    /// The reactors act in this run only.
    pub handling: Option<Arc<Handling>>,
    /// Where an alert of angzarr's goes, as one line: the runner's log. It only writes the line.
    pub alert: Arc<dyn Fn(&str) + Send + Sync>,
}

/// The runner's log, which is its own standard error: the supervisor and the person's terminal keep it.
pub fn stderr_alert() -> Arc<dyn Fn(&str) + Send + Sync> {
    Arc::new(|line| eprintln!("runner: {line}"))
}

/// The App of the run whose store is `file`.
#[expect(
    clippy::disallowed_methods,
    reason = "the runner is the one writer of its run's own store"
)]
pub async fn open(
    worker: &WorkerName,
    file: &Path,
    parts: &Parts<'_>,
) -> Result<Arc<Shop>, Failure> {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(file, &connect::Settings::default())
            .await
            .map_err(|e| cannot_open(worker, file, "the run's store", e))?,
    ));
    let time = Arc::new(TokioTime::new());
    let mut registry = Registry::new();
    run::register_run(&mut registry, DefaultRun::default).map_err(|e| failed("the run", e))?;
    runner_app::register_to_worker(
        &mut registry,
        DefaultToWorker {
            names: Arc::clone(&parts.names),
        },
    )
    .map_err(|e| failed("the report to the worker", e))?;
    if let Some(handling) = &parts.handling {
        let fail = |e| failed("a reactor", e);
        runner_app::register_starter(
            &mut registry,
            DefaultStarter {
                handling: Arc::clone(handling),
            },
        )
        .map_err(fail)?;
        runner_app::register_feeder(
            &mut registry,
            DefaultFeeder {
                handling: Arc::clone(handling),
            },
        )
        .map_err(fail)?;
        runner_app::register_stopper(
            &mut registry,
            DefaultStopper {
                handling: Arc::clone(handling),
            },
        )
        .map_err(fail)?;
        runner_app::register_clearer(
            &mut registry,
            DefaultClearer {
                handling: Arc::clone(handling),
            },
        )
        .map_err(fail)?;
        runner_app::register_asker(
            &mut registry,
            DefaultAsker {
                handling: Arc::clone(handling),
            },
        )
        .map_err(fail)?;
    }
    let sender = CommandSender::new(parts.nats.clone(), time.clone());
    registry
        .remote("worker", Remote::new(sender).limit(WORKER_WITHIN))
        .map_err(|e| failed("the worker", e))?;
    let alert = Arc::clone(&parts.alert);
    let app = App::builder(store, registry, TokioTime::new())
        .spawn_on(Arc::new(TokioSpawn::current()))
        .retry_on(put_back::HELD_RETRY)
        .on_serve_report(alerts::listener(move |line| alert(line)))
        .start()
        .await
        .map_err(|e| failed("the run's application", e))?;
    Ok(Arc::new(app))
}

/// The type of the command that stops a run.
const STOP_RUN: &str = "ctxloom.next.run.v1.StopRun";

/// The run's own App as the command bus sees it, with one addition: a stop that the record cannot take (a disk with no room) is
/// acted on all the same, once the record has said so. A stop that is recorded is acted on by the run's own reactor, after it is on
/// record: the record knows of the stop before the agent does, so that nothing that waits is handed to an agent that is going.
struct ActsOnStop<C> {
    inner: C,
    act: Arc<dyn Fn() + Send + Sync>,
}

impl<C> ActsOnStop<C> {
    fn over(inner: C, act: Arc<dyn Fn() + Send + Sync>) -> ActsOnStop<C> {
        ActsOnStop { inner, act }
    }
}

/// Whether the book is the command that stops a run.
fn stops(book: &CommandBook) -> bool {
    book.page
        .as_ref()
        .and_then(|page| page.payload.as_ref())
        .is_some_and(|any| any.type_url.ends_with(STOP_RUN))
}

impl<C: CommandHandlerCoordinatorService> CommandHandlerCoordinatorService for ActsOnStop<C> {
    fn handle<'a>(
        &'a self,
        book: &'a CommandBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandResult, CodedError>> {
        let asked = self.inner.handle(book, deadline);
        let stop = stops(book);
        Box::pin(async move {
            let answered = asked.await;
            if stop && answered.is_err() {
                (self.act)();
            }
            answered
        })
    }

    fn handle_sync<'a>(
        &'a self,
        request: &'a HandleSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandSyncResult, CodedError>> {
        let asked = self.inner.handle_sync(request, deadline);
        let stop = request.command.as_ref().is_some_and(stops);
        Box::pin(async move {
            let answered = asked.await;
            if stop && answered.is_err() {
                (self.act)();
            }
            answered
        })
    }

    fn record<'a>(
        &'a self,
        book: &'a ReferenceBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<Accepted, CodedError>> {
        self.inner.record(book, deadline)
    }

    fn record_sync<'a>(
        &'a self,
        request: &'a RecordSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<AcceptedSync, CodedError>> {
        self.inner.record_sync(request, deadline)
    }
}

/// Receives the daemon's commands for the run whose stream is `cover`, until `stop`. `on_stop` is what is done the moment a stop
/// comes, before it is recorded (and whether it can be).
pub async fn receive(
    nats: &async_nats::Client,
    app: &Arc<Shop>,
    cover: &Cover,
    stopped: Stop,
    on_stop: Arc<dyn Fn() + Send + Sync>,
    mut hearing: Listener,
) -> Result<JoinHandle<()>, Failure> {
    let acting = ActsOnStop::over(Arc::clone(app), on_stop);
    let commands = CommandReceiver::new(nats.clone(), acting)
        .stream(cover)
        .await
        .map_err(|e| failed("the daemon's commands", e))?;
    // What was set aside for the worker is put back at each notice of the daemon and now and then.
    let notice = Arc::new(Notify::new());
    let forwarding = {
        let (notice, stopped) = (Arc::clone(&notice), stopped.clone());
        async move {
            loop {
                tokio::select! {
                    heard = hearing.next() => if heard.is_none() { return } else { notice.notify_one() },
                    () = stopped.fired() => return,
                }
            }
        }
    };
    let putting_back = put_back::every(
        Arc::clone(app),
        Arc::new(TokioTime::new()),
        PUT_BACK_AFTER,
        vec!["policy-to-worker"],
        notice,
        stopped.clone(),
        |line| eprintln!("a put-back of the run's reports: {line}"),
    );
    Ok(tokio::spawn(async move {
        tokio::join!(
            commands.serve(async move { stopped.fired().await }),
            forwarding,
            putting_back
        );
    }))
}

#[cfg(test)]
#[path = "store.test.rs"]
mod tests;
