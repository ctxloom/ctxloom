//! A foreign writer's answers and its flow; the steps' paths and kill points are the station's.

use daemon_proto::v1;

use super::ForeignAnswer;

/// A foreign answer says the notices of the read that planned it before its own, for both uninstall and materialize.
#[test]
fn an_answer_says_the_reads_notices_before_its_own() {
    let notice = |code: &str| v1::Notice {
        code: code.to_string(),
        ..v1::Notice::default()
    };
    let fine = ForeignAnswer::Uninstalled(v1::UninstallManageResponse {
        notices: vec![notice("own")],
        ..v1::UninstallManageResponse::default()
    });
    let ForeignAnswer::Uninstalled(said) = fine.saying(vec![notice("read")]) else {
        panic!("not an uninstall")
    };
    let codes: Vec<&str> = said.notices.iter().map(|n| n.code.as_str()).collect();
    assert_eq!(codes, ["read", "own"]);
    let ForeignAnswer::Materialized(said) =
        ForeignAnswer::Materialized(v1::MaterializeResponse::default())
            .saying(vec![notice("read")])
    else {
        panic!("not a materialize")
    };
    assert_eq!(said.notices.len(), 1);
}

/// A foreign writer that plans to leave the one file `/p/CLAUDE.md`.
struct Leaves;

impl super::ForeignPlans for Leaves {
    fn plan(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &client_args::Flags,
        _: super::ForeignAsk<'_>,
    ) -> Result<super::ForeignPlanned, crate::ApiError> {
        Ok(super::ForeignPlanned {
            answer: ForeignAnswer::Uninstalled(v1::UninstallManageResponse::default()),
            files: vec![super::ForeignPut {
                path: "/p/CLAUDE.md".to_string(),
                bytes: Some(b"claimed\n".to_vec()),
                executable: false,
                keep: String::new(),
            }],
        })
    }
}

fn uninstall(id: &str) -> v1::UninstallManageRequest {
    v1::UninstallManageRequest {
        project: "projects/calm-quiet-heron".to_string(),
        request_id: id.to_string(),
        caller: Some(v1::Caller {
            cwd: crate::server::tests::ROOT.to_string(),
            ..v1::Caller::default()
        }),
        ..v1::UninstallManageRequest::default()
    }
}

/// A foreign write is keyed by its request id: one that is no UUID is refused
/// as written, not replaced by a fresh id, and nothing is made; the same UUID
/// sent twice is made once.
#[tokio::test]
async fn a_foreign_write_under_a_request_id_that_is_no_uuid_is_refused_and_makes_nothing() {
    use crate::Calls;
    let w = crate::library_writes::harness::writing().await;
    let api = w.api.writing_foreign(std::sync::Arc::new(Leaves));
    let (_, invalid): (_, v1::RequestIdInvalid) =
        crate::server::tests::refused(api.uninstall_manage(uninstall("r-1")).await);
    assert_eq!(invalid.request_id, "r-1");
    assert!(w.operations.log.lock().unwrap().is_empty(), "nothing made");
}

/// Retrying a foreign write under the same request id makes its files once, not twice.
#[tokio::test]
async fn a_foreign_write_retried_under_its_request_id_is_made_once() {
    use crate::Calls;
    let w = crate::library_writes::harness::writing().await;
    let api = w.api.writing_foreign(std::sync::Arc::new(Leaves));
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789d2";
    api.uninstall_manage(uninstall(id)).await.unwrap();
    let made = w.operations.log.lock().unwrap().len();
    assert!(made > 0, "the first is made");
    api.uninstall_manage(uninstall(id)).await.unwrap();
    assert_eq!(w.operations.log.lock().unwrap().len(), made, "not twice");
}
