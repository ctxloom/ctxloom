use super::*;

#[test]
fn test_allow_tool_request_reports_its_parent_id_flags_and_registered_root() {
    let request = v1::AllowToolRequest {
        parent: "projects/p".to_string(),
        request_id: "id-1".to_string(),
        validate_only: true,
        etag: "7".to_string(),
        ..v1::AllowToolRequest::default()
    };
    assert_eq!(request.target(), "projects/p");
    assert_eq!(request.request_id(), "id-1");
    assert!(request.validate_only());
    assert_eq!(request.etag(), "7");
    assert!(request.at_registered_root());
}

#[test]
fn test_macro_request_with_etag_reports_its_fields() {
    let request = v1::DeleteBundleRequest {
        name: "projects/p/bundles/b".to_string(),
        request_id: "id-2".to_string(),
        validate_only: true,
        etag: "9".to_string(),
        ..v1::DeleteBundleRequest::default()
    };
    assert_eq!(request.target(), "projects/p/bundles/b");
    assert_eq!(request.request_id(), "id-2");
    assert!(request.validate_only());
    assert_eq!(request.etag(), "9");
}

#[test]
fn test_macro_request_without_etag_reports_none_and_applies_by_default() {
    let request = v1::CreateBundleRequest {
        parent: "projects/p".to_string(),
        ..v1::CreateBundleRequest::default()
    };
    assert_eq!(request.target(), "projects/p");
    assert!(!request.validate_only());
    assert_eq!(request.etag(), "");
    assert!(!request.at_registered_root());
}

#[test]
fn test_nested_target_is_read_and_set_through_the_inner_message() {
    let mut request = v1::UpdateBundleRequest::default();
    assert_eq!(request.target(), "");
    request.set_target("projects/p/bundles/b".to_string());
    assert_eq!(request.target(), "projects/p/bundles/b");
}

#[test]
fn test_set_request_id_is_read_back() {
    let mut request = v1::CreateBundleRequest::default();
    request.set_request_id("abc".to_string());
    assert_eq!(request.request_id(), "abc");
}
