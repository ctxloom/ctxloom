//! The station RPC as the daemon answers it, over the real aggregates (`TestEdge`): the host's
//! site when none is named, and the status of an attached site.

use std::sync::Arc;

use daemon_api::Stations;
use daemon_application::{LaunchStation, Launched, Presented, StationAttach, StationHosts};
use daemon_proto::v1;
use run_launcher::fakes::TestEdge;
use run_ports::{Token, TokenSource};
use station::StationKind;

use super::StationDesk;

struct Fresh;

impl TokenSource for Fresh {
    fn mint(&self) -> Token {
        Token::from_bytes([5; 32])
    }
}

#[derive(Clone)]
struct Spawns;

impl StationHosts for Spawns {
    fn start(&self, _: &str, _: &Token) -> Result<u32, String> {
        Ok(9)
    }
}

fn desk() -> (StationDesk, Arc<TestEdge>) {
    let edge = Arc::new(TestEdge::new());
    (
        StationDesk {
            stations: edge.stations(),
        },
        edge,
    )
}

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
    assert!(!said.attached && !said.retired && said.attached_at.is_none());
}

/// Once a station is attached to the host's site, the status says it is held and when.
#[tokio::test]
async fn test_a_status_says_a_site_a_station_attached_to_is_held() {
    let (desk, edge) = desk();
    let site = station::host_site();
    LaunchStation::new(Arc::clone(&edge), edge.stations(), Arc::new(Fresh), Spawns)
        .launch(&site)
        .await
        .map(|launched| assert_eq!(launched, Launched::Started { pid: 9 }))
        .unwrap();
    StationAttach::new(Arc::clone(&edge), Arc::new(Fresh))
        .exchange(Presented {
            site: &site,
            bootstrap: &Token::from_bytes([5; 32]),
            kind: StationKind::Host,
            parent: "",
        })
        .await
        .unwrap();
    let status = desk
        .status(v1::GetSiteStatusRequest::default())
        .await
        .unwrap();
    assert!(status.attached);
    assert!(status.attached_at.is_some());
}
