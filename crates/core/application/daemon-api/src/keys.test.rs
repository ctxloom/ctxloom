//! The key RPCs are served by the root's `Keys` and by nothing else: what it
//! answers is what the call answers, and a daemon wired with none says so.

use std::sync::{Arc, Mutex};

use daemon_proto::v1;

use super::Keys;
use crate::server::tests::fixture;
use crate::{Answer, ApiError};

/// Remembers what it was asked, and answers a key id of its own.
#[derive(Default)]
struct Held(Mutex<Vec<String>>);

impl Keys for Held {
    fn export(&self, r: v1::ExportSealKeyRequest) -> Answer<'_, v1::ExportSealKeyResponse> {
        self.0
            .lock()
            .unwrap()
            .push(format!("export {} {}", r.project, r.path));
        Box::pin(async {
            Ok(v1::ExportSealKeyResponse {
                key_id: "k-e".to_string(),
            })
        })
    }

    fn import(&self, r: v1::ImportSealKeyRequest) -> Answer<'_, v1::ImportSealKeyResponse> {
        self.0
            .lock()
            .unwrap()
            .push(format!("import {} {}", r.project, r.path));
        Box::pin(async {
            Ok(v1::ImportSealKeyResponse {
                key_id: "k-i".to_string(),
                installed: true,
            })
        })
    }

    #[cfg(feature = "purge")]
    fn replace(&self, r: v1::ReplaceSealKeyRequest) -> Answer<'_, v1::ReplaceSealKeyResponse> {
        self.0
            .lock()
            .unwrap()
            .push(format!("replace {} {}", r.project, r.path));
        Box::pin(async {
            Ok(v1::ReplaceSealKeyResponse {
                key_id: "k-r".to_string(),
            })
        })
    }
}

/// Export and import of the seal key reach the `Keys` root the daemon is wired with, with the project and path as asked, and answer what it answers.
#[tokio::test]
async fn the_key_calls_are_answered_by_the_keys_the_daemon_is_wired_with() {
    let held = Arc::new(Held::default());
    let f = fixture(vec![]);
    let api = f
        .restarted()
        .await
        .keying(Arc::clone(&held) as Arc<dyn Keys>);
    let request = |project: &str, path: &str| (project.to_string(), path.to_string());
    let (project, path) = request("demo", "/out/k");
    let exported = api
        .export_seal_key(v1::ExportSealKeyRequest {
            project: project.clone(),
            path: path.clone(),
            request_id: "r".to_string(),
            caller: None,
        })
        .await
        .unwrap();
    assert_eq!(exported.key_id, "k-e");
    let imported = api
        .import_seal_key(v1::ImportSealKeyRequest {
            project,
            path,
            request_id: "r".to_string(),
            caller: None,
        })
        .await
        .unwrap();
    assert_eq!(
        (imported.key_id.as_str(), imported.installed),
        ("k-i", true)
    );
    assert_eq!(
        *held.0.lock().unwrap(),
        ["export demo /out/k", "import demo /out/k"]
    );
}

/// A daemon wired with no `Keys` fails a key call and names the RPC that has no root.
#[tokio::test]
async fn a_daemon_wired_with_no_keys_fails_the_key_calls_and_says_which() {
    let f = fixture(vec![]);
    let error = f
        .restarted()
        .await
        .export_seal_key(v1::ExportSealKeyRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(&error, ApiError::Failed { detail } if detail.contains("ExportSealKey")));
}

/// In a purge build a seal key replace reaches the wired `Keys` root and answers its key id.
#[cfg(feature = "purge")]
#[tokio::test]
async fn a_replace_is_answered_by_the_keys_in_a_purge_build() {
    let held = Arc::new(Held::default());
    let f = fixture(vec![]);
    let api = f
        .restarted()
        .await
        .keying(Arc::clone(&held) as Arc<dyn Keys>);
    let replaced = api
        .replace_seal_key(v1::ReplaceSealKeyRequest {
            project: "demo".to_string(),
            path: "/in/k".to_string(),
            request_id: "r".to_string(),
            caller: None,
        })
        .await
        .unwrap();
    assert_eq!(replaced.key_id, "k-r");
    assert_eq!(*held.0.lock().unwrap(), ["replace demo /in/k"]);
}

/// A root that implements the two key moves alone, as one built without
/// `purge` does while a test build unifies the feature into this crate.
#[cfg(feature = "purge")]
struct MovesOnly;

#[cfg(feature = "purge")]
impl Keys for MovesOnly {
    fn export(&self, _: v1::ExportSealKeyRequest) -> Answer<'_, v1::ExportSealKeyResponse> {
        Box::pin(async { Ok(v1::ExportSealKeyResponse::default()) })
    }

    fn import(&self, _: v1::ImportSealKeyRequest) -> Answer<'_, v1::ImportSealKeyResponse> {
        Box::pin(async { Ok(v1::ImportSealKeyResponse::default()) })
    }
}

/// A `Keys` root that implements only export and import answers a replace with a failure instead of succeeding silently.
#[cfg(feature = "purge")]
#[tokio::test]
async fn a_root_that_replaces_nothing_answers_a_failure_to_a_replace() {
    let answered = MovesOnly
        .replace(v1::ReplaceSealKeyRequest::default())
        .await;
    assert!(matches!(answered, Err(ApiError::Failed { .. })));
}
