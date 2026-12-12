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

/// The ask-expiry policy is the daemon's alone: `register` leaves it out and `register_ask_expiry` adds it.
#[test]
fn test_the_ask_expiry_policy_is_registered_apart_from_the_rest() {
    let mut registry = Registry::new();
    super::register(&mut registry);
    let named = |registry: &Registry| {
        registry
            .catalog()
            .policy_names()
            .any(|name| name == "ctxloom-policies::approval_expiry")
    };
    assert!(!named(&registry));
    super::register_ask_expiry(&mut registry);
    assert!(named(&registry));
}
