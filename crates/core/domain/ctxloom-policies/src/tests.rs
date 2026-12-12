use angzarr_embedded::Registry;

/// `register` puts the message-to-turn policy on the registry.
#[test]
fn test_register_adds_the_message_to_turn_policy() {
    let mut registry = Registry::new();
    super::register(&mut registry);
    assert!(registry
        .catalog()
        .policy_names()
        .any(|name| name == "ctxloom-policies::message_to_turn"));
}

/// `register` puts the ask-expiry policy on the registry.
#[test]
fn test_register_adds_the_ask_expiry_policy() {
    let mut registry = Registry::new();
    super::register(&mut registry);
    assert!(registry
        .catalog()
        .policy_names()
        .any(|name| name == "ctxloom-policies::approval_expiry"));
}
