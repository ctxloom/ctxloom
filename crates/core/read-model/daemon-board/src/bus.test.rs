//! The hosting state on the Bus (step 10e Stage 2a): the board served as an
//! EPHEMERAL projector subscription (its marks in memory, every stream folded
//! from sequence 0 on each serve) answers what its streams say, whether it
//! is fed once, fed again from 0 by a process that starts later, or dropped
//! (a crash) between a restart's request and its turn's end. Tests only.

use std::num::NonZeroUsize;
use std::time::Duration;

use angzarr_embedded::angzarr_ports::BoxFuture;

use angzarr_embedded::angzarr_bus::drain_to_heads;
use angzarr_embedded::angzarr_bus::{Bus as _, Credit, Following, Scope, Subscription};
use angzarr_embedded::angzarr_router::router::DynProjectorHandler;
use angzarr_embedded::testing::MemoryStore;
use angzarr_embedded::v1::EventBook;
use angzarr_embedded::{Bus, Host, Kernel, Registry, Store, StreamRef, Time, Write};
use runs::{run_root, RUN_DOMAIN};
use sessions::{RestartReason, SESSION_DOMAIN};

use super::tests::{engine_ended, restart_owed, started, turn_completed, turn_queued};
use crate::tests::{book, minted, root, ID};
use crate::{Agent, Boards};

/// The longest a test waits for the bus to drain; never the pace of a pass.
const BOUND: Duration = Duration::from_secs(10);

/// The subscription's name on the bus (the board's).
const NAME: &str = "daemon-board";

/// A timer that never fires: the bus is drained once and stops.
struct Never;

impl Time for Never {
    fn sleep(&self, _: Duration) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }

    fn now(&self) -> Instant {
        clock()
    }

    fn draw(&self) -> f64 {
        0.5
    }
}

/// The instant [`Time::now`] answers in: the trait's own type, which the core's clock ban would
/// refuse anywhere else. These timers read no clock.
#[expect(
    clippy::disallowed_types,
    reason = "Time::now's signature names std::time::SystemTime; these test timers answer a fixed instant"
)]
type Instant = std::time::SystemTime;

fn clock() -> Instant {
    Instant::UNIX_EPOCH + Duration::from_secs(50)
}

async fn append<S: Store + Sync>(store: &S, b: &EventBook) {
    let cover = b.cover.as_ref().expect("a cover");
    let id = uuid::Uuid::from_slice(&cover.root.as_ref().expect("a root").value).unwrap();
    store
        .write(Write::append(
            &cover.aggregate,
            StreamRef::main(&cover.aggregate, id),
            b.pages[0].sequence.map_or(0, |s| s.sequence),
            &b.pages,
        ))
        .await
        .expect("the append lands");
}

/// Serve `boards` from `store` as an ephemeral subscription until the bus is
/// has handled what it held once, then stop: what a process that starts now does.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
async fn serve(store: &MemoryStore, boards: &Boards) {
    let registry = Registry::new();
    let kernel = Kernel::new(&registry);
    let host = Host::new(store, &kernel, &Never, BOUND, Following::FullScan);
    let mut bus = Bus::new(host);
    let projector: Box<dyn DynProjectorHandler> = Box::new(boards.clone());
    let credit = Credit::new(NonZeroUsize::new(2).expect("some instances"));
    let scope = Scope::of(SESSION_DOMAIN, &[RUN_DOMAIN]);
    // The serve ends once the subscription has handled every event the
    // store held when it began: the bus has no idle to stop at.
    let (stop, report) = drain_to_heads(store, &bus.standing(), &[(NAME, &scope)])
        .await
        .expect("the heads are read");
    bus.subscribe(Subscription::projector(scope, credit, projector).ephemeral())
        .expect("the subscription is accepted");
    tokio::time::timeout(BOUND, bus.serve(stop, report))
        .await
        .expect("the bus drained")
        .expect("the bus served");
}

/// The session minted and owing a restart; its run started with a turn in
/// flight.
async fn parked(store: &MemoryStore) {
    let mut session = minted(Some("owner"));
    session.push(restart_owed(RestartReason::Operator));
    append(store, &book(SESSION_DOMAIN, root(), 0, session)).await;
    let mut run = started();
    run.push(turn_queued());
    append(store, &book(RUN_DOMAIN, run_root(ID, 1), 0, run)).await;
}

/// A restart owed while a turn is in flight stays parked when the board is
/// served from the bus, and becomes due once the turn's end is recorded.
#[tokio::test]
async fn a_restart_owed_is_parked_on_the_bus_until_the_turn_ends() {
    let store = MemoryStore::new();
    parked(&store).await;
    let boards = Boards::default();
    serve(&store, &boards).await;
    assert_eq!(
        boards.board().agent(ID),
        Agent::Parked {
            turn: 2,
            reason: RestartReason::Operator
        }
    );
    assert!(boards.board().restarts_due().is_empty());
    // The turn ends while the subscription is live (a serve of the same
    // process, its fold continuing or restarting from 0 alike).
    append(
        &store,
        &book(RUN_DOMAIN, run_root(ID, 1), 3, vec![turn_completed(2)]),
    )
    .await;
    serve(&store, &boards).await;
    assert_eq!(boards.board().restarts_due().len(), 1);
}

/// A daemon restarted mid-park keeps no mark, so a fresh subscription folds
/// every stream from 0 to the same state: the same restart due, once, and none
/// left after the engine ends.
#[tokio::test]
async fn a_fresh_subscription_after_a_crash_finds_the_same_restart_owed() {
    let store = MemoryStore::new();
    parked(&store).await;
    let first = Boards::default();
    serve(&store, &first).await;
    drop(first);
    append(
        &store,
        &book(RUN_DOMAIN, run_root(ID, 1), 3, vec![turn_completed(2)]),
    )
    .await;
    let second = Boards::default();
    serve(&store, &second).await;
    let due = second.board().restarts_due();
    assert_eq!(due.len(), 1, "{due:?}");
    assert_eq!(due[0].reason, RestartReason::Operator);
    // The engine ended: the same fold says nothing is left to end.
    append(
        &store,
        &book(RUN_DOMAIN, run_root(ID, 1), 4, vec![engine_ended()]),
    )
    .await;
    let third = Boards::default();
    serve(&store, &third).await;
    assert!(third.board().restarts_due().is_empty());
    assert_eq!(
        third.board().agent(ID),
        Agent::Restarting {
            reason: RestartReason::Operator
        }
    );
}
