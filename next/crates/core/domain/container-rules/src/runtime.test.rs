//! ISO-WALL-004: which runtime makes the container.

use super::*;

fn facts(runtime: Runtime, answers: bool, rootless: bool) -> RuntimeFacts {
    RuntimeFacts {
        runtime,
        answers,
        rootless,
    }
}

#[test]
fn podman_is_taken_before_docker_when_both_are_without_rights() {
    let found = [
        facts(Runtime::Docker, true, true),
        facts(Runtime::Podman, true, true),
    ];
    assert_eq!(choose(&found), Ok(Runtime::Podman));
}

#[test]
fn docker_alone_without_rights_is_taken() {
    assert_eq!(
        choose(&[facts(Runtime::Docker, true, true)]),
        Ok(Runtime::Docker)
    );
}

#[test]
fn docker_with_administrators_rights_is_refused_naming_the_rights() {
    let refused = choose(&[facts(Runtime::Docker, true, false)]).unwrap_err();
    assert_eq!(
        refused,
        RulesError::RuntimeWithRights {
            runtime: "docker".into()
        }
    );
}

#[test]
fn a_podman_with_rights_is_passed_over_for_a_docker_without() {
    let found = [
        facts(Runtime::Podman, true, false),
        facts(Runtime::Docker, true, true),
    ];
    assert_eq!(choose(&found), Ok(Runtime::Docker));
}

#[test]
fn a_podman_that_does_not_answer_leaves_a_rootless_docker() {
    let found = [
        facts(Runtime::Podman, false, true),
        facts(Runtime::Docker, true, true),
    ];
    assert_eq!(choose(&found), Ok(Runtime::Docker));
}

#[test]
fn no_runtime_at_all_is_refused() {
    assert_eq!(choose(&[]), Err(RulesError::NoRuntime));
}

#[test]
fn runtimes_that_do_not_answer_are_named() {
    let found = [
        facts(Runtime::Docker, false, true),
        facts(Runtime::Podman, false, true),
    ];
    assert_eq!(
        choose(&found),
        Err(RulesError::NoRuntimeAnswers {
            runtimes: "docker, podman".into()
        })
    );
}
