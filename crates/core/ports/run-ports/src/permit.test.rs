use std::collections::{BTreeMap, BTreeSet};

use super::*;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

// RED (docs/plans/engine-env-templating.plan.md, folic-kennel): CTXLOOM_PERMIT_<NAME>
// is retired; a permit forwards nothing (its replacement is an `env` entry).
#[test]
fn test_a_retired_permit_forwards_nothing() {
    let caller = env(&[("CTXLOOM_PERMIT_OPENCODE_API_KEY", "v")]);
    let got = permits(&caller, &BTreeSet::new());
    assert!(got.forwarded.is_empty(), "{got:?}");
}

// A retired permit is found, by its name alone, for the run to say; nothing
// else of the environment is.
#[test]
fn a_retired_permit_is_named_and_nothing_else_is() {
    let caller = env(&[
        ("CTXLOOM_PERMIT_OPENCODE_API_KEY", "secret-value-not-real"),
        ("CTXLOOM_PERMIT_ANTHROPIC_AUTH_TOKEN", "t"),
        ("PATH", "/usr/bin"),
        ("CTXLOOM_CHILD_X", "carrier"),
    ]);
    let got = permits(&caller, &BTreeSet::new());
    assert_eq!(
        got.retired,
        [
            "CTXLOOM_PERMIT_ANTHROPIC_AUTH_TOKEN",
            "CTXLOOM_PERMIT_OPENCODE_API_KEY"
        ]
    );
    assert!(permits(&env(&[("PATH", "/usr/bin")]), &BTreeSet::new())
        .retired
        .is_empty());
}

#[test]
fn a_permits_debug_names_the_variables_and_never_a_value() {
    let got = permits(
        &env(&[("CTXLOOM_PERMIT_OPENCODE_API_KEY", "secret-value-not-real")]),
        &BTreeSet::new(),
    );
    let shown = format!("{got:?}");
    assert!(shown.contains("CTXLOOM_PERMIT_OPENCODE_API_KEY"), "{shown}");
    assert!(!shown.contains("secret-value-not-real"), "{shown}");
}

// Ruling 78b: the names ctxloom set for the engine are derived from what was
// set: a value the caller did not give (the adapter computed it), and the
// run's own (`also`); a name passed through as the caller gave it is not.
#[test]
fn the_owned_names_are_derived_from_what_was_set() {
    let caller = env(&[
        ("HOME", "/home/alice"),
        ("PATH", "/ctxloom/bin:/usr/bin"),
        ("LANG", "en_US.UTF-8"),
    ]);
    // What an adapter built: HOME and the XDG base and config dir relocated,
    // PATH and LANG passed through.
    let command = env(&[
        ("HOME", "/s/home"),
        ("XDG_DATA_HOME", "/s/home/xdg/data"),
        ("OPENCODE_CONFIG_DIR", "/s/home"),
        ("PATH", "/ctxloom/bin:/usr/bin"),
        ("LANG", "en_US.UTF-8"),
    ]);
    let owned = owned_names(&caller, &command, &["PATH".to_string()]);
    assert_eq!(
        owned.iter().map(String::as_str).collect::<Vec<_>>(),
        ["HOME", "OPENCODE_CONFIG_DIR", "PATH", "XDG_DATA_HOME"]
    );
}

// A primary's own child-credential variables are offered to the processes it
// starts (its MCP server) as carriers, so a child it launches can be judged
// and given the same credential.
#[test]
fn carriers_for_spells_each_held_name_as_a_carrier() {
    let caller = env(&[
        ("CLAUDE_CODE_OAUTH_TOKEN", "tok"),
        ("ANTHROPIC_API_KEY", ""),
        ("ANTHROPIC_AUTH_TOKEN", "primary-only"),
        ("PATH", "/usr/bin"),
    ]);
    let got = carriers_for(&caller, &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]);
    assert_eq!(
        got,
        env(&[("CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN", "tok")])
    );
}

#[test]
fn carriers_for_names_only_what_it_is_asked_for() {
    let caller = env(&[("ANTHROPIC_AUTH_TOKEN", "primary-only")]);
    assert!(carriers_for(&caller, &["CLAUDE_CODE_OAUTH_TOKEN"]).is_empty());
}

// A child's launch is given a carried credential as its own name, only for
// the names it asks (the engine's child-credential variables), never another.
#[test]
fn carried_gives_only_the_asked_names_that_a_carrier_holds() {
    let caller = env(&[
        ("CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN", "tok"),
        ("CTXLOOM_CHILD_ANTHROPIC_AUTH_TOKEN", "primary-only"),
        ("CTXLOOM_CHILD_ANTHROPIC_API_KEY", ""),
        ("CTXLOOM_PERMIT_ANTHROPIC_API_KEY", "retired"),
    ]);
    let asked = vec![
        "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
        "ANTHROPIC_API_KEY".to_string(),
    ];
    assert_eq!(
        carried(&caller, &asked),
        env(&[("CLAUDE_CODE_OAUTH_TOKEN", "tok")])
    );
}

#[test]
fn a_credential_is_set_by_its_name_else_by_its_carrier_and_the_spelling_is_said() {
    let names = vec!["A".to_string(), "B".to_string()];
    let held = |set: &'static [&'static str]| move |n: &str| set.contains(&n);
    assert_eq!(credential_set(&names, held(&["A"])), Some("A".to_string()));
    assert_eq!(
        credential_set(&names, held(&["CTXLOOM_CHILD_B"])),
        Some("CTXLOOM_CHILD_B".to_string())
    );
    assert_eq!(
        credential_set(&names, held(&["CTXLOOM_CHILD_A", "A"])),
        Some("A".to_string())
    );
    // a retired permit is no spelling of a credential
    assert_eq!(credential_set(&names, held(&["CTXLOOM_PERMIT_A"])), None);
    assert_eq!(credential_set(&names, held(&["C"])), None);
    assert_eq!(credential_set(&[], held(&["A"])), None);
}
