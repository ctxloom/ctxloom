//! The station RPCs as the daemon answers them, over the real aggregates
//! (`TestEdge`): the host's site when none is named, the status of a held
//! site, and a takeover said in the station domain's own diagnostics.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use coded_diagnostic::Diagnostic;
use daemon_api::{ApiError, Stations};
use daemon_application::{Liveness, Monotonic, StationHosts, TakeOver};
use daemon_proto::v1;
use run_launcher::fakes::TestEdge;
use run_ports::{Token, TokenSource};
use station::StationRejection;

use super::StationDesk;

#[derive(Default)]
struct Counting(AtomicU8);

impl TokenSource for Counting {
    fn mint(&self) -> Token {
        Token::from_bytes([self.0.fetch_add(1, Ordering::SeqCst) + 1; 32])
    }
}

struct Still;

impl Monotonic for Still {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

#[derive(Clone, Default)]
struct Spawns(Arc<Mutex<Vec<String>>>);

impl StationHosts for Spawns {
    fn start(&self, site: &str, _: &Token) -> Result<u32, String> {
        self.0.lock().unwrap().push(site.to_string());
        Ok(9)
    }
}

fn desk() -> (StationDesk<TestEdge, Spawns>, Spawns) {
    let edge = Arc::new(TestEdge::new());
    let liveness = Arc::new(Liveness::new(Arc::new(Still)));
    let spawns = Spawns::default();
    let takeover = TakeOver::new(
        Arc::clone(&edge),
        edge.stations(),
        Arc::clone(&liveness),
        Arc::new(Counting::default()),
        spawns.clone(),
        30,
        None,
    );
    (
        StationDesk {
            takeover,
            stations: edge.stations(),
            liveness,
        },
        spawns,
    )
}

fn takeover(site: &str, even_if_live: bool, id: &str) -> v1::TakeOverStationRequest {
    v1::TakeOverStationRequest {
        site: site.to_string(),
        even_if_live,
        request_id: id.to_string(),
        caller: Some(v1::Caller::default()),
    }
}

const REQUEST: &str = "0191a4c0-7b1e-7000-8000-000000000001";
const ANOTHER: &str = "0191a4c0-7b1e-7000-8000-000000000002";

/// A request that names no site is about the host's: the answer says which, and that nothing
/// attached to it.
#[tokio::test]
async fn test_a_status_with_no_site_named_is_the_hosts_and_unattached() {
    let (desk, _) = desk();
    let said = desk
        .status(v1::GetSiteStatusRequest::default())
        .await
        .unwrap();
    assert_eq!(said.site, station::host_site());
    assert!(!said.attached && said.epoch == 0 && said.renewed_seconds_ago.is_none());
}

/// A takeover that names no site takes the host's; once attached the status says the epoch and
/// that it is held, and a process was started for the site.
#[tokio::test]
async fn test_a_takeover_with_no_site_named_attaches_the_hosts_station() {
    let (desk, spawns) = desk();
    let said = desk.take_over(takeover("", false, REQUEST)).await.unwrap();
    assert_eq!(
        (said.epoch, said.ended_epoch, said.duplicate),
        (1, None, false)
    );
    let status = desk
        .status(v1::GetSiteStatusRequest::default())
        .await
        .unwrap();
    assert!(status.attached);
    assert_eq!(status.epoch, 1);
    assert_eq!(*spawns.0.lock().unwrap(), [station::host_site()]);
}

/// A holder that is still heard is refused in the station domain's own diagnostic, carrying its
/// epoch, so the CLI says its fix line; forcing it takes the site.
#[tokio::test]
async fn test_a_takeover_of_a_renewing_holder_is_refused_station_held_and_forced_it_succeeds() {
    let (desk, _) = desk();
    desk.take_over(takeover("", false, REQUEST)).await.unwrap();
    desk.liveness.renewed(
        &station::host_site(),
        &daemon_application::station_holder(&station::host_site(), 1),
    );
    let refused = desk
        .take_over(takeover("", false, ANOTHER))
        .await
        .unwrap_err();
    assert_eq!(
        refused,
        ApiError::diagnosed(&StationRejection::StationHeld { epoch: 1 })
    );
    assert_eq!(
        refused.code(),
        StationRejection::StationHeld { epoch: 1 }.code()
    );
    let forced = desk.take_over(takeover("", true, ANOTHER)).await.unwrap();
    assert_eq!((forced.epoch, forced.ended_epoch), (2, Some(1)));
}

/// The same request again is a DUPLICATE, said as such; a request id that is no id is refused.
#[tokio::test]
async fn test_a_takeover_request_seen_again_is_a_duplicate_and_a_bad_id_is_refused() {
    let (desk, spawns) = desk();
    desk.take_over(takeover("", false, REQUEST)).await.unwrap();
    let again = desk.take_over(takeover("", false, REQUEST)).await.unwrap();
    assert!(
        again.duplicate && again.attached && again.epoch == 1,
        "{again:?}"
    );
    assert_eq!(spawns.0.lock().unwrap().len(), 1, "one process");
    let bad = desk.take_over(takeover("", false, "not-an-id")).await;
    assert!(matches!(bad, Err(ApiError::Refused(_))), "{bad:?}");
}
