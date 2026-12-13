//! The station RPCs are served by the root's `Stations` and by nothing else: a daemon wired
//! with none answers UNIMPLEMENTED, as an older daemon would, so the command says its fix.

use std::sync::Arc;
use std::time::Duration;

use daemon_proto::v1;

use super::Stations;
use crate::server::tests::fixture;
use crate::{Answer, ApiError};

/// Answers a status of its own.
struct Answering;

impl Stations for Answering {
    fn status(&self, r: v1::GetSiteStatusRequest) -> Answer<'_, v1::GetSiteStatusResponse> {
        Box::pin(async move {
            Ok(v1::GetSiteStatusResponse {
                site: r.site,
                epoch: 5,
                ..v1::GetSiteStatusResponse::default()
            })
        })
    }

    fn take_over(&self, _: v1::TakeOverStationRequest) -> Answer<'_, v1::TakeOverStationResponse> {
        Box::pin(async { Ok(v1::TakeOverStationResponse::default()) })
    }
}

struct Still;

impl daemon_application::Monotonic for Still {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

/// A daemon wired with no station use cases answers both RPCs UNIMPLEMENTED, naming the
/// method, and not a generic failure.
#[tokio::test]
async fn test_a_daemon_wired_with_no_stations_answers_unimplemented() {
    let f = fixture(vec![]);
    let api = f.restarted().await;
    let status = api
        .get_site_status(v1::GetSiteStatusRequest::default())
        .await
        .unwrap_err();
    assert_eq!(
        status,
        ApiError::Unimplemented {
            method: "GetSiteStatus".to_string()
        }
    );
    let taken = api
        .take_over_station(v1::TakeOverStationRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(taken, ApiError::Unimplemented { method } if method == "TakeOverStation"));
}

/// The stations are built from the API's own liveness: with none kept, none are served; with
/// one, the RPCs reach what was built.
#[tokio::test]
async fn test_the_stations_are_served_only_where_the_api_keeps_a_liveness() {
    let f = fixture(vec![]);
    let without = f
        .restarted()
        .await
        .stationing_with(|_, _| Arc::new(Answering) as Arc<dyn Stations>);
    assert!(matches!(
        without
            .get_site_status(v1::GetSiteStatusRequest::default())
            .await,
        Err(ApiError::Unimplemented { .. })
    ));
    let liveness = Arc::new(daemon_application::Liveness::new(Arc::new(Still)));
    let with = f
        .restarted()
        .await
        .renewing(liveness)
        .stationing_with(|_, _| Arc::new(Answering) as Arc<dyn Stations>);
    let said = with
        .get_site_status(v1::GetSiteStatusRequest {
            site: "s".to_string(),
            caller: None,
        })
        .await
        .unwrap();
    assert_eq!((said.site.as_str(), said.epoch), ("s", 5));
}
