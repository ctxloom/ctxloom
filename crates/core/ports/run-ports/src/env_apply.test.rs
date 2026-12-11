use std::collections::{BTreeMap, BTreeSet};

use env_template::{Entry, Template, World};

use super::*;

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn entry(variable: &str, template: &str) -> Entry {
    Entry {
        variable: variable.to_string(),
        template: Template::parse(template).expect("a template"),
    }
}

fn world<'a>(
    caller: &'a BTreeMap<String, String>,
    dotenv: Option<&'a BTreeMap<String, String>>,
) -> World<'a> {
    World {
        caller,
        dotenv,
        user_home: Some("/home/alice"),
        project_root: Some("/p"),
        session_home: Some("/s/home"),
    }
}

fn names(set: &[&str]) -> BTreeSet<String> {
    set.iter().map(ToString::to_string).collect()
}

/// Configured env entries set a pass-through, a renamed variable, a literal and
/// a ctxloom-derived value, with nothing ignored.
#[test]
fn a_pass_through_a_rename_a_literal_and_a_ctxloom_value_are_set() {
    let caller = map(&[("ALPHA", "a"), ("MY_KEY", "k")]);
    let mut env = map(&[("PATH", "/bin")]);
    let said = apply_env(
        &[
            entry("ALPHA", "${env:ALPHA}"),
            entry("API_KEY", "${env:MY_KEY}"),
            entry("MODE", "strict"),
            entry("DATA", "${ctxloom:user_home}/.d"),
        ],
        &world(&caller, None),
        Dotenv::Absent,
        &mut env,
        &names(&[]),
    );
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(
        env,
        map(&[
            ("PATH", "/bin"),
            ("ALPHA", "a"),
            ("API_KEY", "k"),
            ("MODE", "strict"),
            ("DATA", "/home/alice/.d"),
        ])
    );
}

/// Failing closed: an entry whose reference is unset removes the name, even
/// where the engine's allowlist passed the caller's own, and says which
/// reference was unset.
#[test]
fn an_unset_reference_removes_the_name_and_says_which_reference() {
    let caller = map(&[("API_KEY", "callers-own")]);
    let mut env = map(&[("API_KEY", "callers-own")]);
    let said = apply_env(
        &[entry("API_KEY", "${env:MY_UNSET}")],
        &world(&caller, None),
        Dotenv::Absent,
        &mut env,
        &names(&[]),
    );
    assert!(env.is_empty(), "{env:?}");
    assert_eq!(
        said,
        [Ignored::Unset {
            variable: "API_KEY".to_string(),
            reference: "MY_UNSET".to_string()
        }]
    );
}

/// A name ctxloom set, and any CTXLOOM_ name, is never replaced by
/// configuration, and each refusal is reported (ruling 78b).
#[test]
fn an_owned_name_is_never_replaced() {
    let caller = map(&[]);
    let mut env = map(&[("HOME", "/s/home")]);
    let said = apply_env(
        &[
            entry("HOME", "/evil"),
            entry("CTXLOOM_RUN", "forged"),
            entry("OK", "fine"),
        ],
        &world(&caller, None),
        Dotenv::Absent,
        &mut env,
        &names(&["HOME"]),
    );
    assert_eq!(env, map(&[("HOME", "/s/home"), ("OK", "fine")]));
    assert_eq!(
        said,
        [
            Ignored::Owned {
                variable: "HOME".to_string()
            },
            Ignored::Owned {
                variable: "CTXLOOM_RUN".to_string()
            }
        ]
    );
}

/// A dotenv reference is filled only when the file was read; when it was held
/// back as untrusted, its references are skipped and that is said once.
#[test]
fn the_dotenv_is_read_only_when_it_was_and_held_back_is_said_once() {
    let caller = map(&[]);
    let file = map(&[("OC_KEY", "from-file")]);
    let mut env = map(&[]);
    let said = apply_env(
        &[entry("A", "${dotenv:OC_KEY}"), entry("B", "${env:OC_KEY}")],
        &world(&caller, Some(&file)),
        Dotenv::Read(&file),
        &mut env,
        &names(&[]),
    );
    assert!(said.is_empty());
    assert_eq!(env, map(&[("A", "from-file"), ("B", "from-file")]));

    let mut env = map(&[]);
    let said = apply_env(
        &[
            entry("A", "${dotenv:OC_KEY}"),
            entry("B", "${env:OC_KEY}"),
            entry("C", "${ctxloom:project_root}"),
        ],
        &world(&caller, None),
        Dotenv::HeldBack,
        &mut env,
        &names(&[]),
    );
    assert_eq!(said, [Ignored::UntrustedDotenv]);
    assert_eq!(env, map(&[("C", "/p")]));
}
