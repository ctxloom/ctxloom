//! The readiness probes: the list the daemon computes, and what running it
//! over a store says.

use angzarr_embedded::testing::{FaultyStore, MemoryStore};
use daemon_proto::v1::readiness_probe::Outcome;

use super::{passed, Probes, EVENT_STORE};

/// The code of the store error a failed read raises, as the store's own
/// catalog names it.
const STORE_UNAVAILABLE: &str = "angzarr-ports-store-unavailable";

fn outcomes(report: &[daemon_proto::v1::ReadinessProbe]) -> Vec<(String, i32)> {
    report
        .iter()
        .map(|probe| (probe.service.clone(), probe.outcome))
        .collect()
}

/// The event store is in every daemon's probe list and is pending before anything ran, so a
/// starting daemon's status shows what it waits on.
#[test]
fn the_event_store_is_always_probed_and_pending_before_it_runs() {
    let list = Probes::computed().pending();
    assert_eq!(
        outcomes(&list),
        vec![(EVENT_STORE.to_string(), Outcome::Pending as i32)]
    );
    assert!(!passed(&list), "a pending probe is not a pass");
}

/// A store that answers its health check passes the probe, and the probe writes nothing to it.
#[tokio::test]
async fn a_healthy_store_passes_its_probe() {
    let store = FaultyStore::new(MemoryStore::new());
    let report = Probes::computed().run(&store).await;
    assert_eq!(
        outcomes(&report),
        vec![(EVENT_STORE.to_string(), Outcome::Passed as i32)]
    );
    assert!(passed(&report));
    assert!(store.writes().is_empty());
}

/// A store whose health read fails fails the probe and reports the store's own error code as the
/// reason.
#[tokio::test]
async fn a_store_whose_health_fails_fails_its_probe_and_says_why() {
    let store = FaultyStore::new(MemoryStore::new());
    store.fail_read(1);
    let report = Probes::computed().run(&store).await;
    assert_eq!(
        outcomes(&report),
        vec![(EVENT_STORE.to_string(), Outcome::Failed as i32)]
    );
    assert!(!passed(&report));
    let why = report[0].why.as_ref().expect("it says why");
    assert_eq!(why.code, STORE_UNAVAILABLE, "{why:?}");
}

/// Readiness passes only when every probe passed; one failure among passes fails it.
#[test]
fn one_failed_probe_among_passes_is_not_a_pass() {
    let one = |outcome: Outcome| daemon_proto::v1::ReadinessProbe {
        service: "x".to_string(),
        outcome: outcome as i32,
        why: None,
    };
    assert!(passed(&[one(Outcome::Passed), one(Outcome::Passed)]));
    assert!(!passed(&[one(Outcome::Passed), one(Outcome::Failed)]));
}
