use crate::v1;

#[test]
fn a_resource_rides_in_its_responses_one_field_and_comes_back() {
    let daemon = v1::Daemon {
        name: "daemon".into(),
        ..Default::default()
    };
    let wire = v1::GetDaemonResponse::from(daemon.clone());
    assert_eq!(wire.daemon.as_ref(), Some(&daemon));
    assert_eq!(v1::Daemon::try_from(wire), Ok(daemon.clone()));
    // The same resource answers `StopDaemon` in a message of its own.
    let stopped = v1::StopDaemonResponse::from(daemon.clone());
    assert_eq!(v1::Daemon::try_from(stopped), Ok(daemon));
}

#[test]
fn a_response_without_its_message_is_the_daemons_fault_named_by_the_response() {
    let empty = v1::GetBundleResponse::default();
    let refused = v1::Bundle::try_from(empty).unwrap_err();
    assert_eq!(refused, super::Unanswered("GetBundleResponse"));
    assert_eq!(
        refused.to_string(),
        "GetBundleResponse answered without its message"
    );
}

#[test]
fn a_search_answers_the_pages_a_list_does() {
    let listed = v1::ListSessionsResponse {
        sessions: vec![v1::Session::default()],
        next_page_token: "t".into(),
    };
    let found = v1::SearchSessionsResponse::from(listed.clone());
    assert_eq!(v1::ListSessionsResponse::from(found), listed);
}
