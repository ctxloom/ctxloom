//! The faults of the command line: their codes, args and words.

use super::*;

fn output() -> CliFault {
    CliFault::Output {
        ext_err_txt: "broken pipe".to_string(),
    }
}

fn not_applied() -> CliFault {
    CliFault::EngineNotApplied {
        engine: "mock".to_string(),
    }
}

/// Each CLI fault reports its stable code and names its one argument, so messages and
/// diagnostics key on them.
#[test]
fn each_fault_has_its_code_and_args() {
    assert_eq!(output().code(), "setup-cli-output");
    assert_eq!(not_applied().code(), "setup-cli-engine-not-applied");
    assert_eq!(output().args().len(), 1);
    assert_eq!(output().args()[0].0, "ext_err_txt");
    assert_eq!(not_applied().args().len(), 1);
    assert_eq!(not_applied().args()[0].0, "engine");
}

/// A fault displays as its code plus args, and the en-US catalog holds its human words.
#[test]
fn each_fault_displays_its_code_and_args_and_has_its_words_in_the_catalog() {
    assert_eq!(
        output().to_string(),
        "setup-cli-output ext_err_txt=\"broken pipe\""
    );
    assert_eq!(
        not_applied().to_string(),
        "setup-cli-engine-not-applied engine=mock"
    );
    let catalog = presentation::Catalog::en_us(&[EN_US]).expect("a catalog");
    assert_eq!(
        catalog.message(&output()),
        "could not write the answer: broken pipe"
    );
    assert_eq!(
        catalog.message(&not_applied()),
        "--engine mock cannot be applied: .ctxloom already exists, and the engine is only recorded while scaffolding it"
    );
}

/// The diagnostic samples list every CLI fault once, each with its own code, so a new fault
/// cannot ship without a sample.
#[test]
fn the_samples_cover_every_fault_with_distinct_codes() {
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert_eq!(
        codes,
        vec![
            "setup-cli-output",
            "setup-cli-unknown-engine",
            "setup-cli-engine-not-applied",
            "setup-cli-token-not-exported",
            "setup-cli-runtime-question",
            "setup-cli-runtime-question-host-only",
            "setup-cli-runtime-containers-absent",
            "setup-cli-runtime-container-unavailable",
            "setup-cli-doctor-found",
            "setup-cli-remote-not-added",
            "setup-cli-not-created",
            "setup-cli-stale-binding-not-released"
        ]
    );
}

/// The missing-token notice carries its code, the variables/export/command args its fix needs,
/// and its catalog words.
#[test]
fn the_token_notice_has_its_code_args_and_words_and_fix() {
    let notice = CliFault::TokenNotExported;
    assert_eq!(notice.code(), "setup-cli-token-not-exported");
    let args: Vec<&str> = notice.args().iter().map(|(k, _)| *k).collect();
    assert_eq!(args, vec!["variables", "export", "command"]);
    let catalog = presentation::Catalog::en_us(&[EN_US]).expect("a catalog");
    assert_eq!(
        catalog.message(&notice),
        "delegated agents need a token, and none is exported (CLAUDE_CODE_OAUTH_TOKEN)"
    );
}

/// The runtime questions warn that host is not isolated, and the refusals say why containers
/// are not offered.
#[test]
fn the_runtime_words_say_host_is_not_isolated_and_why_containers_are_absent() {
    let catalog = presentation::Catalog::en_us(&[EN_US]).expect("a catalog");
    let both = CliFault::RuntimeQuestion {
        choices: "host, container-rootless or container-rootful".to_string(),
    };
    assert_eq!(
        catalog.message(&both),
        "Run agents on the host or in containers? Answer host, container-rootless or container-rootful. Host is not isolated: the agent runs as you, with your files."
    );
    assert_eq!(
        catalog.message(&CliFault::RuntimeQuestionHostOnly),
        "Run agents on the host? Host is not isolated: the agent runs as you, with your files."
    );
    let absent = CliFault::RuntimeContainersAbsent {
        reason: "no podman".to_string(),
    };
    assert_eq!(
        catalog.message(&absent),
        "containers are not offered: no podman"
    );
    let refused = CliFault::RuntimeContainerUnavailable {
        runtime: "container-rootless".to_string(),
        reason: "no podman".to_string(),
    };
    assert_eq!(
        catalog.message(&refused),
        "container-rootless was asked for, but this machine fails the container check: no podman"
    );
}
