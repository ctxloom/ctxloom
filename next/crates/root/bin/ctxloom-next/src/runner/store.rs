//! One run's App on a file of its own: the run aggregate, the policy that reports it, and, for the run this process
//! began, the reactors.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use angzarr_bus_nats::{CommandReceiver, CommandSender};
use angzarr_embedded::angzarr_bus::Stop;
use angzarr_embedded::v1::Cover;
use angzarr_embedded::{Registry, Remote};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::sqlx::{self, Connection as _};
use angzarr_store_sqlite::{connect, SqliteStore};
use file_system::Fs;
use run::default_run::DefaultRun;
use runner_app::default_asker::DefaultAsker;
use runner_app::default_feeder::DefaultFeeder;
use runner_app::default_starter::DefaultStarter;
use runner_app::default_stopper::DefaultStopper;
use runner_app::default_to_seat::DefaultToSeat;
use runner_app::{Handling, Names};
use runner_wire_nats::hear;
use seat_ports::SeatName;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::error::{boxed, Failure, NextError};

pub type Shop = App<Arc<SqliteStore>>;

/// How long a call to the daemon's seat is given before it is a dead letter to put back. The runner's own: the daemon may be away.
const SEAT_WITHIN: Duration = Duration::from_secs(10);

/// How often what was set aside is put back and caught up by the task of [`receive`], besides at each notice of the daemon.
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
    seat: &SeatName,
    file: &Path,
    what: &str,
    e: angzarr_embedded::StoreError,
) -> Failure {
    match e {
        angzarr_embedded::StoreError::Damaged { .. } => boxed(NextError::RunRecordDamaged {
            seat: seat.to_string(),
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
pub async fn check(fs: &dyn Fs, seat: &SeatName, file: &Path) -> Result<(), Failure> {
    if !fs.exists(file).unwrap_or(false) {
        return Ok(());
    }
    let mut one = connect::reading(file, &connect::Settings::default())
        .await
        .map_err(|e| cannot_open(seat, file, "the run's record", e))?;
    let read = sqlx::query("SELECT count(*) FROM sqlite_master")
        .fetch_one(&mut one)
        .await;
    let _ = one.close().await;
    match read {
        Ok(_) => Ok(()),
        Err(e) => {
            let code = e
                .as_database_error()
                .and_then(|d| d.code())
                .and_then(|c| c.parse::<u64>().ok())
                .map(|c| c & 0xff);
            match code {
                Some(CORRUPT | NOT_A_DATABASE) => Err(boxed(NextError::RunRecordDamaged {
                    seat: seat.to_string(),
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
}

/// The App of the run whose store is `file`.
#[expect(
    clippy::disallowed_methods,
    reason = "the runner is the one writer of its run's own store"
)]
pub async fn open(seat: &SeatName, file: &Path, parts: &Parts<'_>) -> Result<Arc<Shop>, Failure> {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(file, &connect::Settings::default())
            .await
            .map_err(|e| cannot_open(seat, file, "the run's store", e))?,
    ));
    let time = Arc::new(TokioTime::new());
    let mut registry = Registry::new();
    run::register_run(&mut registry, DefaultRun::default).map_err(|e| failed("the run", e))?;
    runner_app::register_to_seat(
        &mut registry,
        DefaultToSeat {
            names: Arc::clone(&parts.names),
        },
    )
    .map_err(|e| failed("the report to the seat", e))?;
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
        .remote("seat", Remote::new(sender).limit(SEAT_WITHIN))
        .map_err(|e| failed("the seat", e))?;
    let app = App::builder(store, registry, TokioTime::new())
        .spawn_on(Arc::new(TokioSpawn::current()))
        .start()
        .await
        .map_err(|e| failed("the run's application", e))?;
    Ok(Arc::new(app))
}

/// Receives the daemon's commands for the run whose stream is `cover`, until `stop`.
pub async fn receive(
    nats: &async_nats::Client,
    app: &Arc<Shop>,
    cover: &Cover,
    stopped: Stop,
) -> Result<JoinHandle<()>, Failure> {
    let commands = CommandReceiver::new(nats.clone(), Arc::clone(app))
        .stream(cover)
        .await
        .map_err(|e| failed("the daemon's commands", e))?;
    // What was set aside for the seat is put back, and the handler caught up, at each notice of the daemon and now and then.
    let mut hearing = hear(nats)
        .await
        .map_err(|e| failed("the daemon's notices", e))?;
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
        &["policy-to-seat"],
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
