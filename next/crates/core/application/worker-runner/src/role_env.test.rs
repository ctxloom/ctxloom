//! A role's `env:` entries applied to the environment of the agent's program: any name, from the command's environment or the project's
//! `.env`; ctxloom's own names win; what cannot be filled is said by name, and a value is in no line that is said.

use std::collections::{BTreeMap, BTreeSet};

use engine_ports::{EnvEntry, EnvTemplate, ProjectDotenv};

use super::{said, RoleEnv};

fn entry(variable: &str, template: &str) -> EnvEntry {
    EnvEntry {
        variable: variable.to_owned(),
        template: EnvTemplate::parse(template).expect("a template"),
    }
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn a_variable_of_the_commands_environment_and_one_of_the_projects_dotenv_come_in_by_any_name() {
    let role = RoleEnv::new(
        vec![
            entry("EDITION", "${env:SOME_OUTSIDE_NAME}"),
            entry("FROM_FILE", "${dotenv:KEY_IN_THE_FILE}"),
            entry("MADE_OF_TWO", "a-${env:SOME_OUTSIDE_NAME}-b"),
        ],
        ProjectDotenv::Read(map(&[("KEY_IN_THE_FILE", "test-from-the-file")])),
        None,
        None,
    );
    let caller = map(&[("SOME_OUTSIDE_NAME", "blue"), ("UNNAMED", "test-secret-1")]);
    let mut env = BTreeMap::new();
    let told = role.apply(&caller, &mut env, &BTreeSet::new());
    assert_eq!(
        env,
        map(&[
            ("EDITION", "blue"),
            ("FROM_FILE", "test-from-the-file"),
            ("MADE_OF_TWO", "a-blue-b")
        ])
    );
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn what_the_role_does_not_name_does_not_come_in() {
    let role = RoleEnv::new(
        vec![entry("EDITION", "${env:BLUE}")],
        ProjectDotenv::Read(map(&[("NOT_NAMED", "test-secret-2")])),
        None,
        None,
    );
    let caller = map(&[("BLUE", "blue"), ("TOKEN_OF_THE_PERSON", "test-secret-3")]);
    let mut env = BTreeMap::new();
    role.apply(&caller, &mut env, &BTreeSet::new());
    assert_eq!(env, map(&[("EDITION", "blue")]));
}

#[test]
fn a_name_that_cannot_be_filled_is_left_out_and_said_by_name_and_never_by_value() {
    let role = RoleEnv::new(
        vec![
            entry("A", "${env:NOT_SET_ANYWHERE}"),
            entry("B", "${env:SET}"),
        ],
        ProjectDotenv::Absent,
        None,
        None,
    );
    let caller = map(&[("SET", "test-secret-4")]);
    let mut env = map(&[("A", "left-over")]);
    let told = role.apply(&caller, &mut env, &BTreeSet::new());
    assert_eq!(env, map(&[("B", "test-secret-4")]));
    let lines = said(&told);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains('A') && lines[0].contains("NOT_SET_ANYWHERE"),
        "{lines:?}"
    );
    assert!(!lines.join("\n").contains("test-secret-4"));
    // The same, before anything starts: the names that cannot be filled, and nothing of the values.
    assert_eq!(role.unfilled(&caller).len(), 1);
}

#[test]
fn a_name_that_ctxloom_sets_itself_is_not_replaced_and_the_start_says_so() {
    let role = RoleEnv::new(
        vec![entry("CTXLOOM_DOOR", "${env:X}"), entry("PATH", "${env:X}")],
        ProjectDotenv::Absent,
        None,
        None,
    );
    let caller = map(&[("X", "test-secret-5")]);
    let mut env = map(&[("CTXLOOM_DOOR", "/door"), ("PATH", "/ctxloom/bin")]);
    let owned: BTreeSet<String> = ["PATH".to_owned()].into();
    let told = role.apply(&caller, &mut env, &owned);
    assert_eq!(
        env,
        map(&[("CTXLOOM_DOOR", "/door"), ("PATH", "/ctxloom/bin")])
    );
    let lines = said(&told);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|l| l.contains("sets itself")));
    assert!(!lines.join("\n").contains("test-secret-5"));
}

#[test]
fn a_dotenv_that_is_held_back_is_said_once_and_its_names_are_not_filled() {
    let role = RoleEnv::new(
        vec![entry("A", "${dotenv:K}"), entry("B", "${dotenv:L}")],
        ProjectDotenv::HeldBack(BTreeMap::new()),
        None,
        None,
    );
    let mut env = BTreeMap::new();
    let told = role.apply(&BTreeMap::new(), &mut env, &BTreeSet::new());
    assert!(env.is_empty());
    let lines = said(&told);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains(".env") && lines[0].contains("trust"),
        "{lines:?}"
    );
}

#[test]
fn no_debug_shows_a_value() {
    let role = RoleEnv::new(
        vec![entry("A", "literal-test-secret-6")],
        ProjectDotenv::Read(map(&[("K", "test-secret-7")])),
        Some("/home/x".to_owned()),
        None,
    );
    let shown = format!("{role:?}");
    assert!(!shown.contains("test-secret"), "{shown}");
    assert!(shown.contains('A'), "{shown}");
}
