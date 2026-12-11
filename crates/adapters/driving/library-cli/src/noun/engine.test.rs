//! `engine`'s tests, beside its verbs.

mod read {
    use crate::tests::*;

    /// `engine show` prints the engine's settings with the layer that set each, and each bound agent's resolved settings.
    #[test]
    fn test_engine_show_prints_the_settings_their_layers_and_each_agents_resolution() {
        let ran = go(
            &["engine", "show", "claude-code"],
            TEXT,
            &[ENGINE_HOME, ENGINE_PROJECT],
        );
        assert_eq!(ran.code(), 16);
        assert_eq!(
            ran.out,
            "claude-code\n  command: /opt/claude (layer-0.yaml)\n  session_home: session (default)\n  runtime: container-rootless (layer-0.yaml)\n  env: HTTPS_PROXY (from env:HTTPS_PROXY) (layer-0.yaml)\n  approval_timeout: 5m (default)\n  auth: not-needed use none (layer-0.yaml)\n  agents:\n    dev\n      model: haiku (layer-1.yaml)\n      effort: engine default, no flag passed (default)\n      permissions: {defaultMode: acceptEdits} (default)\n        passed to claude-code verbatim; ctxloom does not check it\n      runtime: host (layer-1.yaml; replaces layer-0.yaml container-rootless: weakens isolation)\n      env: HTTPS_PROXY (layer-0.yaml)\n      session_home: session (default)\n    same\n      model: engine default, no flag passed (default)\n      effort: engine default, no flag passed (default)\n      permissions: {defaultMode: acceptEdits} (default)\n        passed to claude-code verbatim; ctxloom does not check it\n      runtime: container-rootless (layer-1.yaml)\n      env: HTTPS_PROXY (layer-0.yaml)\n      session_home: session (default)\n    strict\n      model: engine default, no flag passed (default)\n      effort: engine default, no flag passed (default)\n      permissions: {defaultMode: acceptEdits} (default)\n        passed to claude-code verbatim; ctxloom does not check it\n      runtime: container-rootful (layer-1.yaml; replaces layer-0.yaml container-rootless: weakens isolation)\n      env: HTTPS_PROXY (layer-0.yaml)\n      session_home: session (default)\n"
        );
    }

    /// `engine list` prints every engine, naming its agents only where it has some.
    #[test]
    fn test_engine_list_prints_every_engine_and_only_the_agents_it_has() {
        let ran = go(&["engine", "list"], TEXT, &[ENGINE_HOME, ENGINE_PROJECT]);
        assert_eq!(ran.code(), 16);
        assert_eq!(
            ran.out,
            "claude-code\n  command: /opt/claude (layer-0.yaml)\n  session_home: session (default)\n  runtime: container-rootless (layer-0.yaml)\n  env: HTTPS_PROXY (from env:HTTPS_PROXY) (layer-0.yaml)\n  approval_timeout: 5m (default)\n  auth: not-needed use none (layer-0.yaml)\n  agents: dev, same, strict\nmock\n  command: mock (default)\n  session_home: session (default)\n  runtime: container-rootless (layer-0.yaml)\n  env: none (default)\n  approval_timeout: 5m (default)\n  auth: not-needed use none (default)\nmock-launch\n  command: mock-launch (default)\n  session_home: session (default)\n  runtime: container-rootless (layer-0.yaml)\n  env: none (default)\n  approval_timeout: 5m (default)\n  auth: not-needed use none (default)\nmock-lossy\n  command: mock-lossy (default)\n  session_home: session (default)\n  runtime: container-rootless (layer-0.yaml)\n  env: none (default)\n  approval_timeout: 5m (default)\n  auth: not-needed use none (default)\nmock-noskills\n  command: mock-noskills (default)\n  session_home: session (default)\n  runtime: container-rootless (layer-0.yaml)\n  env: none (default)\n  approval_timeout: 5m (default)\n  auth: not-needed use none (default)\nopencode\n  command: opencode (default)\n  session_home: host (layer-0.yaml)\n  runtime: container-rootless (layer-0.yaml)\n  env: none (default)\n  approval_timeout: 5m (default)\n  auth: not-needed use provider-keys (default)\n  agents: plain\n"
        );
    }

    /// A bare `engine` lists as `engine list` does, and json carries the engine resources named under the project.
    #[test]
    fn test_a_bare_engine_lists_and_json_carries_the_same_rows() {
        let bare = go(&["engine"], JSON, &[ENGINE_HOME, ENGINE_PROJECT]);
        let list = go(&["engine", "list"], JSON, &[ENGINE_HOME, ENGINE_PROJECT]);
        assert_eq!(bare.out, list.out);
        // OD-40: the AIP resources, named under the project the daemon names.
        assert_eq!(
            bare.json()["engines"][0]["name"],
            "projects/calm-otter/engines/claude-code"
        );
        let show = go(
            &["engine", "show", "opencode"],
            JSON,
            &[ENGINE_HOME, ENGINE_PROJECT],
        );
        assert_eq!(
            show.json()["engine"]["name"],
            "projects/calm-otter/engines/opencode"
        );
        assert_eq!(show.json()["engine"]["session_home"]["value"], "host");
    }

    /// `engine show` json is the `Engine` message's proto3 JSON exactly: defaults left out, auth state as the enum name, agent rows by `agent`, permissions as the object itself.
    #[test]
    fn test_engine_show_json_is_the_engine_resource() {
        let show = go(
            &["engine", "show", "claude-code"],
            JSON,
            &[ENGINE_HOME, ENGINE_PROJECT],
        );
        let engine = show.json()["engine"].clone();
        assert_eq!(engine["name"], "projects/calm-otter/engines/claude-code");
        assert_eq!(
            engine["command"],
            serde_json::json!({"value": "/opt/claude", "source": "layer-0.yaml"})
        );
        assert_eq!(
            engine["auth"],
            serde_json::json!({"use": "none", "blocks": {}, "source": "layer-0.yaml", "state": "STATE_NOT_NEEDED"})
        );
        // OD-41: how long an ask waits, as written, with its layer.
        assert_eq!(
            engine["approval_timeout"],
            serde_json::json!({"value": "5m", "source": "default"})
        );
        assert_eq!(
            engine["agents"][0],
            serde_json::json!({
                "agent": "dev",
                "model": {"value": "haiku", "source": "layer-1.yaml"},
                "effort": {"source": "default"},
                "permissions": {"value": {"defaultMode": "acceptEdits"}, "source": "default"},
                "runtime": {
                    "value": "host",
                    "source": "layer-1.yaml",
                    "overrides": "container-rootless",
                    "overrides_source": "layer-0.yaml",
                    "change": "weakens",
                },
                "env": {
                    "value": ["HTTPS_PROXY"],
                    "source": "layer-0.yaml",
                    "keys": [{"variable": "HTTPS_PROXY", "source": "layer-0.yaml", "from": "env:HTTPS_PROXY"}],
                },
                "session_home": {"value": "session", "source": "default"},
            })
        );
    }

    /// Engine names are rooted where the daemon says (`users/me` outside a project), and with no daemon text fails as json does.
    #[test]
    fn test_engine_names_are_rooted_where_the_names_say_and_no_daemon_answers_none() {
        let home = go_named(&["engine", "show", "opencode"], JSON, &Home);
        assert_eq!(home.json()["engine"]["name"], "users/me/engines/opencode");
        let text = go_named(&["engine", "list"], TEXT, &Unreachable);
        assert_eq!(text.exit, Err("daemon-api-unreached:32".to_string()));
        let json = go_named(&["engine", "list"], JSON, &Unreachable);
        assert_eq!(json.exit, Err("daemon-api-unreached:32".to_string()));
    }

    /// An agent that makes a launch more contained than the layers below says it strengthens isolation, and an engine no agent is bound to says it has none.
    #[test]
    fn test_engine_show_says_when_an_agent_strengthens_isolation_and_when_there_is_none() {
        let layers = [
            "schema_version: 9\nruntime: host\n",
            "schema_version: 9\nagents:\n  tight:\n    engine: claude-code\n    runtime: container-rootless\n    profiles: [dev]\n",
        ];
        let ran = go(&["engine", "show", "claude-code"], TEXT, &layers);
        assert!(
            ran.out.contains(
                "      runtime: container-rootless (layer-1.yaml; replaces layer-0.yaml host: strengthens isolation)\n"
            ),
            "{}",
            ran.out
        );
        let none = go(&["engine", "show", "opencode"], TEXT, &layers);
        assert!(none.out.ends_with("  agents: none\n"), "{}", none.out);
    }
}

mod api {
    use crate::api::tests::json_of;
    use library_application::AuthSetting;
    use serde_json::json;

    fn setting(selected: &str, state: &'static str) -> AuthSetting {
        AuthSetting {
            selected: selected.to_string(),
            blocks: json!({"api-key": {"env": {"A": "${env:A}"}}}),
            source: "engine".to_string(),
            state,
        }
    }

    /// An auth setting serializes as its type, blocks and source, with each state as the enum's name and an unknown state left out.
    #[test]
    fn test_an_auth_setting_is_its_type_blocks_and_state_the_enum() {
        assert_eq!(
            json_of(&library_api::resources::engine_auth(&setting(
                "api-key", "present"
            ))),
            json!({"use": "api-key", "blocks": {"api-key": {"env": {"A": "${env:A}"}}}, "source": "engine", "state": "PRESENT"})
        );
        assert_eq!(
            json_of(&library_api::resources::engine_auth(&setting(
                "", "missing"
            )))["state"],
            json!("MISSING")
        );
        assert_eq!(
            json_of(&library_api::resources::engine_auth(&setting(
                "none",
                "not-needed"
            )))["state"],
            json!("NOT_NEEDED")
        );
        assert!(json_of(&library_api::resources::engine_auth(&setting(
            "x",
            "unheard-of"
        )))
        .get("state")
        .is_none());
    }
}

// Step 10a U2: each read's request carries the command's global flags.
mod asks {
    use crate::tests::{asked_once, degraded};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// Engine reads carry the command's global flags and ask for the right resource.
    #[test]
    fn test_engine_reads_carry_the_globals() {
        let (under, show) = asked_once::<v1::GetEngineRequest>(&["engine", "show", "claude-code"]);
        assert_eq!(under, "/engines/claude-code");
        assert_eq!(show.caller_globals().cloned(), degraded());
        let (_, list) = asked_once::<v1::ListEnginesRequest>(&["engine", "list"]);
        assert_eq!(list.caller_globals().cloned(), degraded());
    }
}
