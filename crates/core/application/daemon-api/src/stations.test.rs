//! The station RPC is served by the root's `Stations` and by nothing else: a daemon wired
//! with none answers UNIMPLEMENTED, as an older daemon would, so the command says its fix.

use std::sync::Arc;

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
                attached_at: Some(Default::default()),
                ..v1::GetSiteStatusResponse::default()
            })
        })
    }
}

/// A daemon wired with no station use case answers the RPC UNIMPLEMENTED, naming the method, and
/// not a generic failure.
#[tokio::test]
async fn test_a_daemon_wired_with_no_stations_answers_unimplemented() {
    let f = fixture();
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
}

/// With a station use case wired, the RPC reaches it.
#[tokio::test]
async fn test_a_wired_station_use_case_answers_the_rpc() {
    let f = fixture();
    let with = f
        .restarted()
        .await
        .stationing_with(|| Arc::new(Answering) as Arc<dyn Stations>);
    let said = with
        .get_site_status(v1::GetSiteStatusRequest {
            site: "s".to_string(),
            caller: None,
        })
        .await
        .unwrap();
    assert_eq!(said.site, "s");
    assert!(said.attached_at.is_some());
}
