//! The launch environment, as far as credentials go: names exported with a
//! value, and never the values.

use std::ffi::OsString;

use super::*;

fn env(vars: &[(&str, &str)]) -> ProcessEnv {
    ProcessEnv::of(
        vars.iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v))),
    )
}

/// A variable set to a value counts as exported.
#[test]
fn a_variable_with_a_value_is_exported() {
    assert!(env(&[("CLAUDE_CODE_OAUTH_TOKEN", "x")]).is_exported("CLAUDE_CODE_OAUTH_TOKEN"));
}

/// A variable set to the empty string counts as not exported, which is how auth.feature unsets one.
#[test]
fn a_variable_set_to_nothing_is_not_exported() {
    assert!(!env(&[("CLAUDE_CODE_OAUTH_TOKEN", "")]).is_exported("CLAUDE_CODE_OAUTH_TOKEN"));
}

/// A variable absent from the environment is not exported.
#[test]
fn a_variable_that_is_not_set_is_not_exported() {
    assert!(!env(&[("OTHER", "x")]).is_exported("CLAUDE_CODE_OAUTH_TOKEN"));
}

/// Only the exact name matches; a longer name that merely starts with it does not.
#[test]
fn the_name_is_matched_whole() {
    let env = env(&[("CLAUDE_CODE_OAUTH_TOKEN_EXTRA", "x")]);
    assert!(!env.is_exported("CLAUDE_CODE_OAUTH_TOKEN"));
}

/// A credential whose value is not valid Unicode still counts as exported; only its presence matters.
#[test]
fn a_value_that_is_not_unicode_still_counts_as_exported() {
    let env = ProcessEnv::of([(
        OsString::from("CLAUDE_CODE_OAUTH_TOKEN"),
        os::not_unicode("t"),
    )]);
    assert!(env.is_exported("CLAUDE_CODE_OAUTH_TOKEN"));
}

/// A snapshot exports exactly the names holding a non-empty value, including non-Unicode ones.
#[test]
fn a_snapshot_is_read_for_the_names_that_have_a_value() {
    let snapshot = EnvSnapshot::of([
        (OsString::from("SET"), OsString::from("x")),
        (OsString::from("EMPTY"), OsString::new()),
        (OsString::from("BYTES"), os::not_unicode("t")),
    ]);
    let env = ProcessEnv::from_snapshot(&snapshot);
    assert!(env.is_exported("SET") && env.is_exported("BYTES"));
    assert!(!env.is_exported("EMPTY") && !env.is_exported("UNSET"));
}
