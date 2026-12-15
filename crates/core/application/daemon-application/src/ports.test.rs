//! The ports' value types: what their Debug withholds, and what a launch's
//! record gives back.

use std::collections::BTreeMap;

use run_ports::{Sealing, TestSealing};

use super::{child_env_field, ChildInputs, Program};

/// Review 4: a launcher's inputs hold its environment and its user's
/// settings, either of which may hold a credential; the Debug names each
/// variable and shows no value.
#[test]
fn test_a_childs_inputs_debug_names_its_variables_and_shows_no_value() {
    let handed = ChildInputs {
        env: BTreeMap::from([("TOKEN".to_string(), "fixture-not-shown".to_string())]),
        launcher: BTreeMap::from([("SETTINGS".to_string(), "hidden-too".to_string())]),
        agent: "reviewer".to_string(),
        project: String::new(),
        program: None,
        native_denied: Vec::new(),
        delegation_limit: None,
    };
    let shown = format!("{handed:?}");
    assert!(
        shown.contains("TOKEN") && shown.contains("SETTINGS"),
        "{shown}"
    );
    assert!(!shown.contains("fixture-not-shown"), "{shown}");
    assert!(!shown.contains("hidden-too"), "{shown}");
    assert!(shown.contains("reviewer"), "{shown}");
}

fn entry(name: &str, sealed: &[u8], plain: &str) -> sessions::ChildEnvEntry {
    sessions::ChildEnvEntry {
        name: name.to_string(),
        sealed: sealed.to_vec(),
        plain: plain.to_string(),
    }
}

/// What a launch recorded is what a start reads: a sealed value opened for its
/// variable, a plain one (a path that places her settings) as it is, the
/// program and the agent.
#[test]
fn a_launch_recorded_reads_back_as_the_childs_inputs() {
    let launched = sessions::AgentLaunch {
        agent: "reviewer".to_string(),
        client_program: Some(sessions::ChildProgram {
            name: "ctxloom".to_string(),
            directory: "/opt/ctxloom".to_string(),
        }),
        settings_places: vec![entry("CLAUDE_CONFIG_DIR", &[], "/home/a/.claude")],
        env: vec![entry(
            "TOKEN",
            &TestSealing
                .seal("", &child_env_field("TOKEN"), b"sk-secret")
                .unwrap(),
            "",
        )],
        ..Default::default()
    };
    let read = ChildInputs::of_launched(&launched, "", &TestSealing).unwrap();
    assert_eq!(read.env["TOKEN"], "sk-secret");
    assert_eq!(read.launcher["CLAUDE_CONFIG_DIR"], "/home/a/.claude");
    assert_eq!(read.agent, "reviewer");
    assert_eq!(
        read.program,
        Some(Program {
            name: "ctxloom".to_string(),
            dir: "/opt/ctxloom".to_string()
        })
    );
}

/// A value sealed for another variable does not open: a child is never given
/// a secret moved from one name to another.
#[test]
fn a_value_sealed_for_another_variable_is_refused() {
    let moved = TestSealing
        .seal("", &child_env_field("OTHER"), b"sk-secret")
        .unwrap();
    let launched = sessions::AgentLaunch {
        env: vec![entry("TOKEN", &moved, "")],
        ..Default::default()
    };
    assert!(ChildInputs::of_launched(&launched, "", &TestSealing).is_err());
}

/// A launch that named no program and no places gives none.
#[test]
fn a_launch_recording_no_program_gives_none() {
    let read =
        ChildInputs::of_launched(&sessions::AgentLaunch::default(), "", &TestSealing).unwrap();
    assert_eq!(read, ChildInputs::default());
}

/// A program named by its file name alone (no directory) is still a program:
/// either part named is one.
#[test]
fn a_program_named_without_a_directory_is_still_the_program() {
    let launched = sessions::AgentLaunch {
        client_program: Some(sessions::ChildProgram {
            name: "ctxloom".to_string(),
            directory: String::new(),
        }),
        ..Default::default()
    };
    let read = ChildInputs::of_launched(&launched, "", &TestSealing).unwrap();
    assert_eq!(
        read.program,
        Some(Program {
            name: "ctxloom".to_string(),
            dir: String::new(),
        })
    );
}

/// A hold flushed whole is one with nothing set aside AND nothing left: either
/// one alone is not whole.
#[test]
fn a_hold_is_whole_only_with_nothing_set_aside_and_nothing_left() {
    use super::HoldFlushed;
    assert!(HoldFlushed::default().whole());
    let set_aside = HoldFlushed {
        set_aside: 1,
        ..Default::default()
    };
    assert!(!set_aside.whole());
    let left = HoldFlushed {
        left: Some("a newer ctxloom's record".to_string()),
        ..Default::default()
    };
    assert!(!left.whole());
}

/// R9: what a child's engine denies it is its launch's grant; a launch with no
/// grant is an owned child's (denied its engine's subagents and messaging)
/// when an owner launched it, and a root's (denied nothing) when none did.
#[test]
fn a_launch_reads_back_the_native_tools_its_grant_denies() {
    let granted = sessions::AgentLaunch {
        grant: Some(sessions::Grant {
            delegation_limit: 2,
            native_denied: vec![sessions::NativeTool::Subagents],
        }),
        ..Default::default()
    };
    let read = ChildInputs::of_launched(&granted, "", &TestSealing).unwrap();
    assert_eq!(read.native_denied, [run_ports::NativeTool::Subagents]);
    assert_eq!(read.delegation_limit, Some(2));

    let owner = sessions::SessionRef {
        project_id: "p".to_string(),
        session: "o".to_string(),
    };
    let owned = sessions::AgentLaunch {
        owner: Some(owner),
        ..Default::default()
    };
    let read = ChildInputs::of_launched(&owned, "", &TestSealing).unwrap();
    assert_eq!(
        read.native_denied,
        [
            run_ports::NativeTool::NativeMessaging,
            run_ports::NativeTool::Subagents,
            run_ports::NativeTool::AskUser
        ]
    );

    assert_eq!(
        read.delegation_limit,
        Some(sessions::DEFAULT_DELEGATION_LIMIT)
    );

    let root = sessions::AgentLaunch::default();
    let read = ChildInputs::of_launched(&root, "", &TestSealing).unwrap();
    assert!(read.native_denied.is_empty());
    assert_eq!(read.delegation_limit, None);
}
