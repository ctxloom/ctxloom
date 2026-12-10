//! The engine's child spec on the runner protocol's wire, and back: a runner
//! starts its engine as the daemon planned it.

use std::collections::BTreeMap;
use std::time::Duration;

use daemon_proto::runner as v1;
use run_ports::{AuthSetting, ChildPermissions, ChildSpec, EngineSettings, SessionHome};

use super::{child_spec_of, child_spec_wire};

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
