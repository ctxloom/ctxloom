//! The look at the lock of every run that is not over: it follows no event and changes nothing in its own right. It reports a fact. The
//! lock is the one that the runner of the run holds, whoever started that runner (the daemon, or a person's own command for a one-off
//! request): the system lets go of it the moment its holder is gone, however it went, and the wait is on the system, so nothing polls.
//! A run that is listed as working or idle is watched once; a lock that is free then is a runner that is lost, and the session records
//! `RunnerLost` (the third loss of one session is its giving up), which has a runner started that settles it. At a start of the daemon
//! the list holds every run that lived, and each is looked at.
//!
//! A run that is settling is not looked at again while the daemon lives: the lock is free before the runner that settles has taken it,
//! and a second look would count that as a loss. A settling runner that is lost too is found at the next start `[inferred]`.

use std::collections::HashSet;
use std::sync::Arc;

use angzarr_embedded::angzarr_bus::Stop;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use session::domain::{SessionClient, SessionRoot};
use session_app::Runners;
use session_views::{Listed, Views};

use crate::new_core::Shop;

fn lives(row: &Listed) -> bool {
    !row.run.is_empty() && matches!(row.state.as_str(), "starting" | "working" | "idle")
}

/// Begins the watch, on a task of its own, until `stopped`.
pub(crate) fn begin(
    app: &Arc<Shop>,
    views: &Views,
    runners: &Arc<dyn Runners>,
    clock: &Arc<dyn worker_ports::Clock>,
    stopped: &Stop,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(watch(
        Arc::clone(app),
        views.clone(),
        Arc::clone(runners),
        Arc::clone(clock),
        stopped.clone(),
    ))
}

/// Watches until `stopped`.
async fn watch(
    app: Arc<Shop>,
    views: Views,
    runners: Arc<dyn Runners>,
    clock: Arc<dyn worker_ports::Clock>,
    stopped: Stop,
) {
    let mut watched: HashSet<String> = HashSet::new();
    loop {
        let rows = tokio::select! {
            biased;
            () = stopped.fired() => return,
            rows = views.until(|rows| rows.iter().any(|r| lives(r) && !watched.contains(&r.run))) => match rows {
                Ok(rows) => rows,
                Err(_) => return,
            },
        };
        for row in rows.iter().filter(|r| lives(r)) {
            if !watched.insert(row.run.clone()) {
                continue;
            }
            tokio::spawn(lost(
                Arc::clone(&app),
                Arc::clone(&runners),
                Arc::clone(&clock),
                row.session.clone(),
                row.run.clone(),
            ));
        }
    }
}

/// Waits for the lock of `session` to be free, and says that the runner of `run` is gone.
async fn lost(
    app: Arc<Shop>,
    runners: Arc<dyn Runners>,
    clock: Arc<dyn worker_ports::Clock>,
    session: String,
    run: String,
) {
    let waited = {
        let session = session.clone();
        tokio::task::spawn_blocking(move || runners.wait_until_free(&session)).await
    };
    if !matches!(waited, Ok(true)) {
        return;
    }
    // One fact for each loss: a loss that comes after a start of the daemon is another one.
    let id = format!("{run}/gone/{}", clock.now().since_epoch().as_nanos());
    let sent = SessionClient::new(app)
        .record_runner_gone(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(&session),
        )))
        .run(run.clone())
        .send(&id, std::time::Duration::from_secs(10))
        .await;
    if let Err(e) = sent {
        eprintln!("lock watch: the loss of the runner of {run} could not be recorded: {e}");
    }
}
