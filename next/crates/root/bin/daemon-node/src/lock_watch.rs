//! The look at the lock of every run that the session has as running, ending or settling: it follows no event and changes nothing in its
//! own right. It reports a fact. The lock is the one that the runner of the run holds, whoever started that runner (the daemon, or a
//! person's own command for a one-off request): the system lets go of it the moment its holder is gone, however it went, and the wait is
//! on the system, so nothing polls. The runs are those that the list `looks` has, which is made from the session's own phase, not from
//! the runs that the runners told of themselves. A lock that is free is a runner that is lost, and the session records `RunnerLost` (the
//! third loss of one session is its giving up), which has a runner started that settles it. At a start of the daemon every run that
//! lived is looked at, a settling one too.
//!
//! A run that is settling is not looked at again while the daemon lives: the lock is free before the runner that settles has taken it,
//! and a second look would count that as a loss. What the daemon started and has seen exit is told when it exits, and that covers a
//! runner that settles and is lost itself; a runner that another daemon started is found at the next start `[inferred]`.

use std::collections::HashSet;
use std::sync::Arc;

use angzarr_embedded::angzarr_bus::Stop;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Payload as _;
use session::domain::{SessionClient, SessionRoot};
use session_app::Runners;
use session_views::Views;

use crate::new_core::Shop;

/// Begins the watch, on a task of its own, until `stopped`.
pub(crate) fn begin(
    app: &Arc<Shop>,
    views: &Views,
    runners: &Arc<dyn Runners>,
    stopped: &Stop,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(watch(
        Arc::clone(app),
        views.clone(),
        Arc::clone(runners),
        stopped.clone(),
    ))
}

/// Watches until `stopped`.
async fn watch(app: Arc<Shop>, views: Views, runners: Arc<dyn Runners>, stopped: Stop) {
    let mut watched: HashSet<String> = HashSet::new();
    let mut first = true;
    loop {
        // A run that is settling is looked at only at the daemon's start.
        let fresh = |(run, _, phase): &(String, String, String)| {
            !watched.contains(run)
                && (matches!(phase.as_str(), "starting" | "running" | "ending")
                    || (first && phase == "settling"))
        };
        let looks = tokio::select! {
            biased;
            () = stopped.fired() => return,
            looks = views.until_looks(|looks| looks.iter().any(fresh)) => match looks {
                Ok(looks) => looks,
                Err(_) => return,
            },
        };
        let wanted: Vec<(String, String, bool)> = looks
            .iter()
            .filter(|look| fresh(look))
            .map(|(run, session, phase)| {
                (run.clone(), session.clone(), first && phase == "starting")
            })
            .collect();
        first = false;
        for (run, session, found_starting) in wanted {
            watched.insert(run.clone());
            tokio::spawn(lost(
                Arc::clone(&app),
                Arc::clone(&runners),
                views.clone(),
                session,
                run,
                found_starting,
            ));
        }
    }
}

/// How often a run that is starting is asked whether its runner has taken the lock yet. What is left for it: a runner that the daemon
/// itself started (a child's, a settling one). The runner of her own command is kept by the door's call that stays open (see
/// `keep_start`), which says by itself when it is gone, so that the look is not what finds a command that died before its lock.
pub(crate) const TOOK_LOOK: std::time::Duration = std::time::Duration::from_millis(200);

/// Waits for the lock of `session` to be free, and says that the runner of `run` is gone.
async fn lost(
    app: Arc<Shop>,
    runners: Arc<dyn Runners>,
    views: Views,
    session: String,
    run: String,
    found_starting: bool,
) {
    // A run that was starting when the daemon began, and whose lock is free: the call that asked for it died with the daemon, and a
    // runner that is on its way has the grace to take the lock. After it the start is over, as for a runner that never came.
    if found_starting {
        tokio::time::sleep(crate::worker_door::START_GRACE).await;
        let starting = views.looks().await.is_ok_and(|looks| {
            looks
                .iter()
                .any(|(r, _, phase)| *r == run && phase == "starting")
        });
        if starting && !runners.runner_took_lock(&session, &run) {
            record_gone(&app, &session, &run, &format!("{run}/never-came")).await;
            return;
        }
    }
    // A run that is starting has no runner to lose until one has taken the lock: it is looked at from then on, for as long as the run is
    // looked at at all. The system tells when the lock is let go of; what tells that it was taken is what the runner writes of itself.
    while !runners.runner_took_lock(&session, &run) {
        let still = views
            .looks()
            .await
            .is_ok_and(|looks| looks.iter().any(|(r, _, _)| *r == run));
        if !still {
            return;
        }
        tokio::time::sleep(TOOK_LOOK).await;
    }
    let waited = {
        let session = session.clone();
        tokio::task::spawn_blocking(move || runners.wait_until_free(&session)).await
    };
    if !matches!(waited, Ok(true)) {
        return;
    }
    // One fact for each loss: it is named by the run and by how many losses of it are on record, so that the same loss seen again (the
    // daemon began again) is recognised, and the next one, which comes after a settling that was lost, is another.
    let seen = losses(&app, &session, &run).await;
    record_gone(&app, &session, &run, &format!("{run}/gone/{seen}")).await;
}

/// How many losses of the runner of `run` the session has on record.
async fn losses(app: &Arc<Shop>, session: &str, run: &str) -> usize {
    let cover = angzarr_embedded::v1::Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::session_root(session))),
        edition: None,
    };
    let pages = app.events(&cover).await.unwrap_or_default();
    pages
        .iter()
        .filter_map(|page| {
            angzarr_embedded::angzarr_router::page_event(page)
                .and_then(|any| session::domain::SessionEvent::from_any(any).ok())
        })
        .filter(|e| matches!(e, session::domain::SessionEvent::RunnerLost(l) if l.run == run))
        .count()
}

/// Records that the runner of `run` is gone, under `id` (a repeat counts once). A fact that fails is tried again, a few times.
pub(crate) async fn record_gone(app: &Arc<Shop>, session: &str, run: &str, id: &str) {
    for attempt in 1..=5u32 {
        let sent = SessionClient::new(Arc::clone(app))
            .record_runner_gone(SessionRoot::of(Uuid::from_bytes(
                worker_rules::session_root(session),
            )))
            .run(run.to_owned())
            .send(id, std::time::Duration::from_secs(10))
            .await;
        match sent {
            Ok(_) => return,
            Err(e) => {
                eprintln!("lock watch: the loss of the runner of {run} could not be recorded ({attempt}): {e}");
                tokio::time::sleep(std::time::Duration::from_millis(500 * u64::from(attempt)))
                    .await;
            }
        }
    }
}
