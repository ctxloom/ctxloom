use angzarr_embedded::Registry;

/// `register` adds no policy to the registry while every module is a stub.
#[test]
fn test_register_adds_no_policy_yet() {
    let mut registry = Registry::new();
    super::register(&mut registry);
    assert_eq!(registry.catalog().policy_names().count(), 0);
}
