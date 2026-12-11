//! A view as its API message.

use serde_json::json;

use library_api::resources::document;
use library_api::resources::settings;
use library_application::AgentSettings;

pub(crate) fn json_of<M: serde::Serialize>(message: &M) -> serde_json::Value {
    serde_json::to_value(message).expect("serializes")
}

/// A document is printed as written, whether object, list, word, number, boolean or null.
#[test]
fn test_a_document_is_its_value_whatever_its_kind() {
    for written in [
        json!({"defaultMode": "plan", "allow": ["Bash(git:*)"], "n": 2, "f": 1.5, "on": true, "none": null}),
        json!(["Bash", 2, {"deny": "WebFetch"}]),
        json!("plan"),
        json!(7),
        json!(false),
        json!(null),
    ] {
        assert_eq!(json_of(&document(&written)), written);
    }
}

/// An agent's permissions document that is not an object reaches `engine show`'s JSON as written, not left out.
#[test]
fn test_a_permissions_document_that_is_no_object_is_printed_as_written() {
    let agent = |value: serde_json::Value| AgentSettings {
        model: library_application::SourcedValue {
            value: None,
            source: "default".to_string(),
        },
        effort: library_application::SourcedValue {
            value: None,
            source: "default".to_string(),
        },
        permissions: library_application::PermissionsSetting {
            value: Some(value),
            source: "agent".to_string(),
            line: String::new(),
        },
        runtime: library_application::RuntimeSetting {
            value: "host".to_string(),
            source: "default".to_string(),
            overrides: None,
            overrides_source: None,
            change: None,
        },
        session_home: library_application::SourcedValue {
            value: "session".to_string(),
            source: "default".to_string(),
        },
        session_home_by_agent: false,
        approval_timeout: library_application::SourcedValue {
            value: "5m".to_string(),
            source: "default".to_string(),
        },
        env: library_application::EnvSetting {
            value: Vec::new(),
            source: "default".to_string(),
            keys: Vec::new(),
        },
    };
    assert_eq!(
        json_of(&settings(&agent(json!(["Bash", "Read"]))))["permissions"],
        json!({"value": ["Bash", "Read"], "source": "agent"})
    );
    assert_eq!(
        json_of(&settings(&agent(json!("plan"))))["permissions"],
        json!({"value": "plan", "source": "agent"})
    );
}
