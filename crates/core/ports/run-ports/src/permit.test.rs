use std::collections::BTreeMap;

use super::*;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// The names ctxloom set for the engine are those the adapter computed or the
/// run added, not names passed through as the caller gave them (ruling 78b).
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

/// A primary's own child-credential variables are offered, under carrier names,
/// to the processes it starts, so a child it launches can be judged and given
/// the same credential.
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

/// Only the names asked for are carried; a primary-only credential is not.
#[test]
fn carriers_for_names_only_what_it_is_asked_for() {
    let caller = env(&[("ANTHROPIC_AUTH_TOKEN", "primary-only")]);
    assert!(carriers_for(&caller, &["CLAUDE_CODE_OAUTH_TOKEN"]).is_empty());
}

/// A child's launch is given a carried credential under its own name, only for
/// the names it asks for, never another and never a retired permit.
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

/// A credential counts as set by its own name or else by its carrier, the
/// spelling used is said, a retired permit is no spelling, and no names means
/// none.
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
