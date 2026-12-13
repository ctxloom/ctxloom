//! A run no runner ever attaches, and an incarnation owed that no run is ever
//! enqueued for, are bounded by the daemon's lease watch: each is ended
//! `orphaned` (unproven, as a lapse is) once the lease time has passed since
//! the daemon first saw it, so neither holds its session `running` until a
//! restart.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::Payload;
use run_launcher::fakes::TestEdge;
use runs::RunEvent;

use crate::tests::{
    ended, events, mint, ports, session_events, take_lease, Passing, Plans, StoreClock,
    LEASE_SECONDS,
};
use crate::{Daemon, Folds, Liveness};

const OPENER: &str = "5f0c7a52-4444-5444-8444-000000000004";
const PARENT: &str = "5f0c7a52-4444-5444-8444-000000000005";
const FRONTEND: &str = "frontend:4242";

struct Rig {
    edge: Arc<TestEdge>,
    clock: Passing,
    daemon: Daemon<TestEdge>,
}

impl Rig {
    fn new() -> Rig {
        let edge = Arc::new(TestEdge::new());
        let clock = Passing::default();
        let liveness = Arc::new(Liveness::new(Arc::new(clock.clone())));
        let daemon = Daemon::new(crate::Ports {
            folds: Folds {
                launches: edge.launches(),
                ..Folds::default()
            },
            ..ports(&edge, Vec::new(), Plans::default(), Box::new(|_| {}))
        })
        .clocked(Arc::new(clock.clone()))
        .dated(Arc::new(StoreClock(Arc::clone(&edge))))
        .keeping_liveness(liveness);
        Rig {
            edge,
            clock,
            daemon,
        }
    }

    async fn round(&mut self) {
        self.daemon
            .tick(&self.edge.store, self.edge.catalog(), false)
            .await;
    }

    /// Time passes on the daemon's clock and the store's.
    fn pass(&self, seconds: u32) {
        *self.clock.0.lock().unwrap() += Duration::from_secs(u64::from(seconds));
        self.edge.advance(seconds);
    }

    /// `OPENER`'s first run enqueued by an opener that then died: no runner,
    /// and no lease unless `holder` took one.
    async fn enqueued_by_an_opener(&self, holder: Option<&str>) {
        mint(&self.edge, OPENER, "opener", "claude-code", None).await;
        runs_application::Enqueuer::new(Arc::clone(&self.edge))
            .enqueue(runs_application::EnqueueRequest {
                session: OPENER.to_string(),
                owner: None,
                harp: String::new(),
                footprint: Default::default(),
                open_incarnation: None,
                incarnation: 1,
                mode: runs::RunMode::Interactive,
                evidence: runs_application::Evidence::passing("claude-code"),
                grant: None,
                spec: None,
                location: None,
            })
            .await
            .unwrap();
        if let Some(holder) = holder {
            take_lease(&self.edge, OPENER, holder).await;
        }
    }

    async fn run_ends(&self) -> Vec<runs::EndCause> {
        events(&self.edge, &run_cover())
            .await
            .into_iter()
            .filter_map(|any| match RunEvent::from_any(&any) {
                Ok(RunEvent::RunEnded(ended)) => Some(ended.cause),
                _ => None,
            })
            .collect()
    }

    async fn incarnations_ended(&self, session: &str) -> Vec<(u32, String)> {
        ended(&session_events(&self.edge, session).await)
    }

    /// Whether `session` still holds its incarnation open, as its record says.
    async fn open(&mut self, session: &str) -> bool {
        self.round().await;
        self.daemon
            .board
            .projector()
            .board()
            .session(session)
            .is_some_and(|state| state.open_incarnation.is_some())
    }
}

fn run_cover() -> angzarr_embedded::v1::Cover {
    angzarr_embedded::v1::Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(OPENER, 1)),
        edition: None,
    }
}

/// An opener that enqueued a run and died before attaching a runner or taking
/// a lease leaves it owed for good; once the lease time has passed since the
/// daemon first saw it, the run ends `launch-orphaned` and its incarnation
/// ends `orphaned`, so its session is no longer running.
#[tokio::test]
async fn test_a_run_no_opener_ever_attaches_is_ended_orphaned_after_the_bound() {
    let mut rig = Rig::new();
    rig.enqueued_by_an_opener(None).await;
    rig.round().await;
    rig.pass(LEASE_SECONDS);
    rig.round().await;
    assert!(rig.run_ends().await.is_empty(), "not within its time");
    assert!(rig.open(OPENER).await);
    rig.pass(1);
    rig.round().await;
    assert_eq!(rig.run_ends().await, [runs::EndCause::LaunchOrphaned]);
    assert_eq!(
        rig.incarnations_ended(OPENER).await,
        [(1, "orphaned".to_string())]
    );
    assert!(!rig.open(OPENER).await, "its session can be resumed");
}

/// Once ended, further rounds record nothing more: the end is keyed, so a
/// second round, or a sweep, is a duplicate.
#[tokio::test]
async fn test_an_unvisited_run_is_ended_once() {
    let mut rig = Rig::new();
    rig.enqueued_by_an_opener(None).await;
    rig.round().await;
    rig.pass(LEASE_SECONDS + 1);
    for _ in 0..4 {
        rig.round().await;
    }
    assert_eq!(rig.run_ends().await.len(), 1);
    assert_eq!(rig.incarnations_ended(OPENER).await.len(), 1);
}

/// A run a frontend holds the lease of is the lapse watch's: the bound leaves
/// it alone however long it is owed a runner while its holder renews.
#[tokio::test]
async fn test_a_run_a_frontend_holds_is_not_ended_by_the_bound() {
    let mut rig = Rig::new();
    rig.enqueued_by_an_opener(Some(FRONTEND)).await;
    rig.round().await;
    for _ in 0..3 {
        rig.pass(LEASE_SECONDS);
        // The holder says it is alive.
        rig.daemon
            .liveness
            .as_ref()
            .unwrap()
            .renewed(&crate::lease::run_text(OPENER, 1), FRONTEND);
        rig.round().await;
    }
    assert!(rig.run_ends().await.is_empty());
    assert!(rig.incarnations_ended(OPENER).await.is_empty());
}

/// An owner-less session that owes an incarnation no run is ever enqueued for
/// (its opener died between the two) is ended `orphaned` once the lease time
/// has passed since the daemon first saw it owed.
#[tokio::test]
async fn test_an_incarnation_owed_that_no_run_is_enqueued_for_is_ended_after_the_bound() {
    let mut rig = Rig::new();
    mint(&rig.edge, OPENER, "opener", "claude-code", None).await;
    rig.round().await;
    rig.pass(LEASE_SECONDS);
    rig.round().await;
    assert!(rig.incarnations_ended(OPENER).await.is_empty());
    assert!(rig.open(OPENER).await);
    rig.pass(1);
    rig.round().await;
    assert_eq!(
        rig.incarnations_ended(OPENER).await,
        [(1, "orphaned".to_string())]
    );
    assert!(!rig.open(OPENER).await, "its session can be resumed");
}

/// The end reads UNPROVEN, as a lapse's does: the board neither says the
/// session's run is open nor that it ended, because no holder reported.
#[tokio::test]
async fn test_an_incarnation_ended_for_want_of_a_run_reads_unproven() {
    let mut rig = Rig::new();
    mint(&rig.edge, OPENER, "opener", "claude-code", None).await;
    rig.round().await;
    rig.pass(LEASE_SECONDS + 1);
    rig.round().await;
    rig.round().await;
    let board = rig.daemon.board.projector().board();
    assert_eq!(board.run_open("calm-otter", "opener"), None);
}

/// A child with an owner is the daemon plan's to start, not an opener's: the
/// bound never ends its owed incarnation `orphaned` (the plan's own start
/// ends it, for the reason it has).
#[tokio::test]
async fn test_a_childs_owed_incarnation_is_not_bounded() {
    let mut rig = Rig::new();
    mint(&rig.edge, PARENT, "parent", "claude-code", None).await;
    mint(&rig.edge, OPENER, "child", "claude-code", Some(PARENT)).await;
    rig.round().await;
    rig.pass(LEASE_SECONDS * 5);
    rig.round().await;
    rig.round().await;
    assert!(rig
        .incarnations_ended(OPENER)
        .await
        .iter()
        .all(|(_, cause)| cause != sessions::CAUSE_ORPHANED));
}
