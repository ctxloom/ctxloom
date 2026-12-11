//! `ExportStore` is served by the root's `StoreExports` and by nothing else:
//! what it answers is what the call answers, and a daemon wired with none
//! says so.

use std::sync::{Arc, Mutex};

use daemon_proto::v1;

use super::StoreExports;
use crate::server::tests::fixture;
use crate::{Answer, ApiError, Calls};

/// Remembers the paths it was asked to export to, and answers one file.
#[derive(Default)]
struct Held(Mutex<Vec<String>>);

impl StoreExports for Held {
    fn export(&self, r: v1::ExportStoreRequest) -> Answer<'_, v1::ExportStoreResponse> {
        self.0.lock().unwrap().push(r.path.clone());
        Box::pin(async move {
            Ok(v1::ExportStoreResponse {
                path: r.path,
                files: vec!["manifest.json".to_string()],
                records: 3,
                streams: 2,
                digested: 1,
            })
        })
    }
}

/// An export, asked through the served call, reaches the `StoreExports` the daemon is wired with,
/// with the path as asked, and answers what it answers.
#[tokio::test]
async fn test_export_store_is_answered_by_the_exports_the_daemon_is_wired_with() {
    let held = Arc::new(Held::default());
    let f = fixture(vec![]);
    let api = f
        .restarted()
        .await
        .exporting(Arc::clone(&held) as Arc<dyn StoreExports>);
    let answer = Calls::export_store(
        &api,
        v1::ExportStoreRequest {
            path: "/out/x".to_string(),
            request_id: "r".to_string(),
            caller: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        (
            answer.path.as_str(),
            answer.records,
            answer.streams,
            answer.digested
        ),
        ("/out/x", 3, 2, 1)
    );
    assert_eq!(*held.0.lock().unwrap(), ["/out/x"]);
}

/// A daemon wired with no `StoreExports` fails the export and names the RPC that has no root.
#[tokio::test]
async fn test_export_store_with_no_exports_wired_fails_naming_the_rpc() {
    let f = fixture(vec![]);
    let error = f
        .restarted()
        .await
        .export_store(v1::ExportStoreRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(&error, ApiError::Failed { detail } if detail.contains("ExportStore")));
}
