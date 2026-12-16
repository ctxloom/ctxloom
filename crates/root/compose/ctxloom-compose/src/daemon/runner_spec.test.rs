//! The engine's child spec on the runner protocol's wire, and back: a runner
//! starts its engine as the daemon planned it.

use std::collections::BTreeMap;
use std::time::Duration;

use daemon_proto::runner as v1;
use run_ports::{AuthSetting, ChildPermissions, ChildSpec, EngineSettings, SessionHome};

use super::{child_spec_of, child_spec_wire, launch_context_wire};

fn spec(auth: AuthSetting, session_home: SessionHome, permissions: ChildPermissions) -> ChildSpec {
    ChildSpec {
        home: "/work/.ctxloom/sessions/owl/home".to_string(),
        context_path: "/work/.ctxloom/sessions/owl/context.md".to_string(),
        env: BTreeMap::from([("PATH".to_string(), "/usr/bin".to_string())]),
        user_home: Some("/home/u".to_string()),
        cwd: Some("/work".to_string()),
        model: "opus".to_string(),
        effort: "high".to_string(),
        settings: EngineSettings {
            command: "/usr/bin/claude".to_string(),
            session_home,
            auth,
            env: vec![
                env_template::Entry::of_line("TOKEN=${env:GH_TOKEN}").unwrap(),
                env_template::Entry::pass_through("LANG"),
            ],
            approval_timeout: Duration::from_millis(90_500),
            host_ports: vec![5432],
        },
        resume: Some("a1b2".to_string()),
        session_id: None,
        permissions,
    }
}

/// Every child-spec field, every credential source, both homes and both answers to a permission ask survive the runner wire unchanged, so a runner starts the engine as the daemon planned.
#[test]
fn a_child_spec_reads_back_as_it_was_sent() {
    let sources = [
        AuthSetting::Builtin,
        AuthSetting::None,
        AuthSetting::Login,
        AuthSetting::Source {
            env: vec!["ANTHROPIC_API_KEY".to_string()],
            file: Some("/home/u/.claude/.credentials.json".to_string()),
        },
    ];
    for auth in sources {
        for (home, permissions) in [
            (SessionHome::Session, ChildPermissions::Refuse),
            (SessionHome::Host, ChildPermissions::Allow),
        ] {
            let sent = spec(auth.clone(), home, permissions);
            assert_eq!(child_spec_of(child_spec_wire(&sent)), sent);
        }
    }
}

/// A spec that says nothing of a choice reads as the safe one: asks refused, the session's own home, the built-in credential and the default approval timeout.
#[test]
fn a_child_spec_silent_on_a_choice_reads_as_the_safe_default() {
    let read = child_spec_of(v1::ChildSpec::default());

    assert_eq!(read.permissions, ChildPermissions::Refuse);
    assert_eq!(read.settings, EngineSettings::default());
}

/// A hosted child's launch of run `run`'s second incarnation.
fn launch(run: &str) -> run_ports::Launch {
    let mut launch = run_ports::Launch::new(
        run_ports::LaunchKind::Child,
        "claude-code",
        run_ports::Stdio::StreamJson,
        run_ports::TurnCommand {
            program: "/usr/bin/claude".to_string(),
            args: vec!["--input-format".to_string(), "stream-json".to_string()],
            env: BTreeMap::from([("PATH".to_string(), "/usr/bin".to_string())]),
            stdin: Vec::new(),
            cwd: Some("/work".to_string()),
        },
    );
    launch.at.run = run.to_string();
    launch.at.incarnation = 2;
    launch
}

/// The launch context a spawned runner is offered names the run and
/// incarnation its launch is of, faces the engine as driven, is not a one-turn
/// run, and carries the launch and the child spec the runner starts the engine
/// from.
#[test]
fn the_launch_context_carries_the_runs_incarnation_launch_and_child_spec() {
    let run = "5f0c7a52-1111-5111-8111-000000000001";
    let child = spec(
        AuthSetting::Builtin,
        SessionHome::Session,
        ChildPermissions::Refuse,
    );
    let context = launch_context_wire(&launch(run), &child, runner_core::Outage::default())
        .expect("it reads");
    assert_eq!(context.incarnation, "2");
    assert_eq!(context.run_root, run);
    assert_eq!(context.face(), v1::Face::Driven);
    let carried = context.launch.expect("the launch");
    assert_eq!(carried.program, "/usr/bin/claude");
    assert_eq!(carried.at.expect("its address").run, run);
    assert_eq!(child_spec_of(context.child.expect("the child spec")), child);
    assert!(!context.one_turn);
}

/// The outage settings the daemon is configured with travel in the launch context, to the second.
#[test]
fn the_launch_context_carries_the_outage_settings_it_was_given() {
    let run = "5f0c7a52-1111-5111-8111-000000000001";
    let child = spec(
        AuthSetting::Builtin,
        SessionHome::Session,
        ChildPermissions::Refuse,
    );
    let outage = runner_core::Outage {
        notice_after: Duration::from_secs(45),
        grace: Duration::from_secs(600),
    };

    let context = launch_context_wire(&launch(run), &child, outage).expect("it reads");

    let carried = context.outage.expect("the outage settings");
    assert_eq!(carried.notice_after.expect("notice_after").seconds, 45);
    assert_eq!(carried.grace.expect("grace").seconds, 600);
}
