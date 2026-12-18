use angzarr_embedded::Registry;

/// `register` puts the message-to-turn policy on the registry.
#[test]
fn test_register_adds_the_message_to_turn_policy() {
    let mut registry = Registry::new();
    super::register(&mut registry);
    assert!(registry
        .catalog()
        .policy_names()
        .any(|name| name == "policy-message-to-turn"));
}

/// The alarm policies run in the daemon's core alone: `register` leaves them out, and each
/// family has an entry of its own that adds exactly its policies.
#[test]
fn test_the_alarm_policies_are_registered_apart_from_the_rest() {
    let named = |registry: &Registry, wanted: &str| {
        registry.catalog().policy_names().any(|name| name == wanted)
    };
    let mut registry = Registry::new();
    super::register(&mut registry);
    for alarm in [
        "policy-arms-expiry",
        "policy-scheduler-runs-ask-delivery",
        "policy-arms-title-retry",
        "policy-owed-lease",
        "policy-scheduler-sessions-owed-delivery",
        "policy-title-handed",
        "policy-scheduler-sessions-title-handed-delivery",
    ] {
        assert!(!named(&registry, alarm), "{alarm}");
    }
    let mut registry = Registry::new();
    super::register_ask_expiry(&mut registry);
    assert!(named(&registry, "policy-arms-expiry"));
    assert!(named(&registry, "policy-scheduler-runs-ask-delivery"));
    let mut registry = Registry::new();
    super::register_title_retry(&mut registry);
    assert!(named(&registry, "policy-arms-title-retry"));
    let mut registry = Registry::new();
    super::register_owed_lease(&mut registry);
    assert!(named(&registry, "policy-owed-lease"));
    assert!(named(&registry, "policy-scheduler-sessions-owed-delivery"));
    let mut registry = Registry::new();
    super::register_title_handed(&mut registry);
    assert!(named(&registry, "policy-title-handed"));
    assert!(named(
        &registry,
        "policy-scheduler-sessions-title-handed-delivery"
    ));
}

/// Every policy the proto declares is registered by exactly one entry: `register` and the
/// alarm families together hold the generated registration's whole set, so a policy added to
/// the proto and left out of every entry turns this red.
#[test]
fn test_every_generated_policy_is_in_exactly_one_entry() {
    let names = |register: fn(&mut Registry)| {
        let mut registry = Registry::new();
        register(&mut registry);
        let mut names: Vec<String> = registry
            .catalog()
            .policy_names()
            .map(str::to_string)
            .collect();
        names.sort();
        names
    };
    let mut all = Registry::new();
    super::wiring::register(&mut all).unwrap();
    let mut every: Vec<String> = all.catalog().policy_names().map(str::to_string).collect();
    every.sort();
    let mut entries: Vec<String> = [
        super::register as fn(&mut Registry),
        super::register_ask_expiry,
        super::register_title_retry,
        super::register_owed_lease,
        super::register_title_handed,
    ]
    .into_iter()
    .flat_map(names)
    .collect();
    entries.sort();
    assert_eq!(entries, every);
}
