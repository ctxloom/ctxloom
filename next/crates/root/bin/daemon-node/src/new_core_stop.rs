//! `daemon stop` for the runs of the new core: they are counted, and with the agents each is ended through its session (StopSession), which
//! asks its run to stop; no process is looked for.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use angzarr_store_sqlite::SqliteStore;
use session::domain::{SessionClient, SessionRoot};
use session_views::{Listed, Views};
use worker_ports::{CallId, DaemonStopped, DoorError, PersonFailure, Reply};

type Shop = angzarr_embedded_host::App<Arc<SqliteStore>>;

/// What the stop of a session gives its run before the daemon ends it: the time of the setting `stop.wait`'s default. [inferred]
const GRACE: Duration = Duration::from_secs(10);
/// How long `daemon stop` waits, after asking, for the runs to end.
const WAIT: Duration = Duration::from_secs(15);

fn unavailable(why: impl std::fmt::Display) -> PersonFailure {
    PersonFailure::Unavailable(DoorError::new(why.to_string()))
}

/// A run that lives: its session has a run and has not ended.
fn runs(rows: &[Listed]) -> Vec<&Listed> {
    rows.iter()
        .filter(|r| !r.run.is_empty() && r.state != "ended" && r.state != "refused")
        .collect()
}

pub(crate) async fn stop_all(
    views: &Views,
    app: &Arc<Shop>,
    clock: &Arc<dyn worker_ports::Clock>,
    call: &CallId,
    with_agents: bool,
) -> Reply<DaemonStopped> {
    let rows = views.list().await.map_err(unavailable)?;
    let living: Vec<String> = runs(&rows).iter().map(|r| r.session.clone()).collect();
    if !with_agents {
        return Ok(DaemonStopped {
            ended: 0,
            running: u32::try_from(living.len()).unwrap_or(u32::MAX),
        });
    }
    let until = clock
        .now()
        .checked_add(GRACE)
        .map_or(Timestamp::UNIX_EPOCH, |at| {
            Timestamp::UNIX_EPOCH
                .checked_add(at.since_epoch())
                .unwrap_or(Timestamp::UNIX_EPOCH)
        });
    for session in &living {
        let id =
            worker_rules::call_command(&format!("{}:{session}", call.as_str()), "stop-session");
        // A session that has ended meanwhile refuses nothing that matters: it is counted below as it stands.
        let _ = SessionClient::new(Arc::clone(app))
            .stop_session(SessionRoot::of(Uuid::from_bytes(
                worker_rules::session_root(session),
            )))
            .until(until)
            .send(Uuid::from_bytes(id), WAIT)
            .await;
    }
    let ended_all = |rows: &[Listed]| {
        living.iter().all(|s| {
            rows.iter()
                .filter(|r| &r.session == s)
                .all(|r| r.state == "ended" || r.state == "refused")
        })
    };
    let _ = tokio::time::timeout(WAIT, views.until(ended_all)).await;
    let rows = views.list().await.map_err(unavailable)?;
    let running = living.iter().filter(|s| !ended_all_of(&rows, s)).count();
    Ok(DaemonStopped {
        ended: u32::try_from(living.len() - running).unwrap_or(u32::MAX),
        running: u32::try_from(running).unwrap_or(u32::MAX),
    })
}

fn ended_all_of(rows: &[Listed], session: &str) -> bool {
    rows.iter()
        .filter(|r| r.session == session)
        .all(|r| r.state == "ended" || r.state == "refused")
}
