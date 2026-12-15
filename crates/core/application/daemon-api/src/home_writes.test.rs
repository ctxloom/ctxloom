//! The predefined home write set the user narrows: `ListHomeWrites` lists it
//! as the enqueue folds it, `UpdateHomeWrite` records the narrowing as a keyed
//! fact, and an entry the set does not hold is refused.

use angzarr_embedded::v1::Cover;
use daemon_api_contract::{rejection_of, ApiError, ApiRejection, Rejection};
use daemon_proto::v1;
use run_ports::Edge;

use crate::server::tests::{fixture, World};
use crate::Api;

const DISTILL: &str = "distill-target";
const FIRST: &str = "0195f0a4-7b1e-7000-8000-000000000001";
const SECOND: &str = "0195f0a4-7b1e-7000-8000-000000000002";
const THIRD: &str = "0195f0a4-7b1e-7000-8000-000000000003";

fn api() -> Api<World> {
    fixture(vec!["calm-quiet-heron"]).api
}

fn update(entry: &str, disabled: bool, request_id: &str) -> v1::UpdateHomeWriteRequest {
    v1::UpdateHomeWriteRequest {
        entry: entry.to_string(),
        disabled,
        request_id: request_id.to_string(),
    }
}

async fn narrowings(api: &Api<World>) -> usize {
    let cover = Cover {
        aggregate: user_settings::SETTINGS_DOMAIN.to_string(),
        root: Some(user_settings::settings_root()),
        edition: None,
    };
    api.parts.edge.events(&cover, 0).await.unwrap().len()
}

/// The set lists whole, each entry with its ops and limit, enabled until the user narrows it.
#[tokio::test]
async fn list_shows_the_set_enabled_until_narrowed() {
    let listed = api()
        .list_home_writes(v1::ListHomeWritesRequest::default())
        .await
        .unwrap();
    assert_eq!(
        listed.home_writes,
        [v1::HomeWrite {
            name: DISTILL.to_string(),
            ops: vec!["replace-file".to_string()],
            max_changes: 1,
            disabled: false,
        }]
    );
}

/// A narrowing and its widening are each recorded once, and the listing reads what the enqueue folds.
#[tokio::test]
async fn a_narrowing_and_a_widening_are_recorded_and_listed() {
    let api = api();
    let narrowed = api
        .update_home_write(update(DISTILL, true, FIRST))
        .await
        .unwrap();
    assert_eq!(
        (narrowed.entry.as_str(), narrowed.disabled),
        (DISTILL, true)
    );
    let listed = api
        .list_home_writes(v1::ListHomeWritesRequest::default())
        .await
        .unwrap();
    assert!(listed.home_writes[0].disabled);
    assert_eq!(
        runs_application::disabled_home_writes(&*api.parts.edge).await,
        [DISTILL]
    );
    let widened = api
        .update_home_write(update(DISTILL, false, SECOND))
        .await
        .unwrap();
    assert!(!widened.disabled);
    assert!(runs_application::disabled_home_writes(&*api.parts.edge)
        .await
        .is_empty());
    assert_eq!(narrowings(&api).await, 2);
}

/// A retry under the same request id, and the same narrowing under a new one, change nothing and answer as the first did.
#[tokio::test]
async fn a_retry_and_a_repeat_are_no_ops() {
    let api = api();
    api.update_home_write(update(DISTILL, true, FIRST))
        .await
        .unwrap();
    let retried = api
        .update_home_write(update(DISTILL, true, FIRST))
        .await
        .unwrap();
    let repeated = api
        .update_home_write(update(DISTILL, true, SECOND))
        .await
        .unwrap();
    assert!(retried.disabled && repeated.disabled);
    assert_eq!(narrowings(&api).await, 1);
    api.update_home_write(update(DISTILL, false, THIRD))
        .await
        .unwrap();
    let again = api
        .update_home_write(update(DISTILL, false, THIRD))
        .await
        .unwrap();
    assert!(!again.disabled);
    assert_eq!(narrowings(&api).await, 2);
}

/// An entry the set does not hold is refused, naming the entries it holds, and nothing is recorded.
#[tokio::test]
async fn an_unknown_entry_is_refused_and_records_nothing() {
    let api = api();
    let refused = api
        .update_home_write(update("everything", true, FIRST))
        .await
        .unwrap_err();
    let ApiError::Refused(refusal) = refused else {
        panic!("a typed refusal, not {refused:?}");
    };
    assert_eq!(
        rejection_of(&refusal.refusal),
        Some(Rejection::Api(ApiRejection::UnknownHomeWrite {
            entry: "everything".to_string(),
            known: vec![DISTILL.to_string()],
        }))
    );
    assert_eq!(narrowings(&api).await, 0);
}

/// A request id that is no UUID is refused as every write's is.
#[tokio::test]
async fn a_request_id_that_is_no_uuid_is_refused() {
    let refused = api()
        .update_home_write(update(DISTILL, true, "r-1"))
        .await
        .unwrap_err();
    assert!(matches!(refused, ApiError::Refused(_)));
}
