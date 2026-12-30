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

// fail closed: an unset reference removes the name, even where the engine's
// allowlist passed the caller's own of that name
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

// ruling 78b: a name ctxloom set, and any CTXLOOM_* name, is never replaced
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

// A session of the earlier ctxloom has TASKLOOM_HOME at ctxloom's own
// directory: the entry that gives taskloom its place gives the new one, and
// the launch says the old value was set aside; a caller who named another
// place hears nothing.
#[test]
fn a_taskloom_home_at_ctxlooms_own_directory_is_set_aside_and_said() {
    let caller = map(&[("TASKLOOM_HOME", "/home/alice/.ctxloom")]);
    let entries = [entry("TASKLOOM_HOME", "${ctxloom:taskloom_home}")];
    let mut env = map(&[("TASKLOOM_HOME", "/home/alice/.ctxloom")]);
    let said = apply_env(
        &entries,
        &world(&caller, None),
        Dotenv::Absent,
        &mut env,
        &names(&[]),
    );
    assert_eq!(env, map(&[("TASKLOOM_HOME", "/home/alice/.taskloom")]));
    assert_eq!(
        said,
        [Ignored::DataDirSetAside {
            variable: "TASKLOOM_HOME".to_string(),
            value: "/home/alice/.ctxloom".to_string()
        }]
    );
    let hers = map(&[("TASKLOOM_HOME", "/data/tl")]);
    let mut env = BTreeMap::new();
    let said = apply_env(
        &entries,
        &world(&hers, None),
        Dotenv::Absent,
        &mut env,
        &names(&[]),
    );
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(env, map(&[("TASKLOOM_HOME", "/data/tl")]));
    let mut env = BTreeMap::new();
    let none = [entry("OTHER", "x")];
    let said = apply_env(
        &none,
        &world(&caller, None),
        Dotenv::Absent,
        &mut env,
        &names(&[]),
    );
    assert!(said.is_empty(), "nothing reads taskloom's place: {said:?}");
}
