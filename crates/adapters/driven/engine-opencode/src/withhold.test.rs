use std::collections::BTreeMap;

use run_ports::Engine;
use surface_ports::McpServer;

use crate::Opencode;

fn reading(name: &str, variable: &str) -> McpServer {
    let mut server = McpServer {
        name: name.into(),
        command: "cmd".into(),
        ..McpServer::default()
    };
    server
        .env
        .insert("T".into(), format!("${{env:{variable}}}"));
    server
}

fn env(value: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("KEY".to_string(), value.to_string())])
}

/// A value holding a double quote, a backslash or a line break would be pasted as text into opencode's JSON config and break it: the server reading it is withheld, and the notice names the server, the variable and the character.
#[test]
fn test_a_value_that_breaks_the_config_withholds_the_server_naming_the_character() {
    for (value, why) in [
        ("a\"b", "quote"),
        ("a\\b", "backslash"),
        ("a\nb", "newline"),
        ("a\rb", "newline"),
    ] {
        let said = Opencode::new().withhold(&[reading("docs", "KEY")], &env(value));
        assert_eq!(said.len(), 1, "{value:?}");
        assert_eq!(said[0].server, "docs");
        assert_eq!(said[0].variable, "KEY");
        assert_eq!(said[0].advice.code(), "engine-opencode-value-unreadable");
        let args: Vec<String> = said[0]
            .advice
            .args()
            .into_iter()
            .map(|(name, v)| format!("{name}={v:?}"))
            .collect();
        assert!(
            args.iter()
                .any(|a| a.starts_with("why=") && a.contains(why)),
            "{args:?}"
        );
        assert!(
            args.iter()
                .all(|a| !a.contains("a\\\"b") && !a.contains("a\\nb")),
            "the value is never said: {args:?}"
        );
    }
}

/// Every place a server reads a variable counts: args, url and headers as well as env.
#[test]
fn test_args_url_and_headers_are_read_too() {
    let mut a = McpServer {
        name: "a".into(),
        command: "c".into(),
        args: vec!["--k=${env:KEY}".into()],
        ..McpServer::default()
    };
    let mut b = McpServer {
        name: "b".into(),
        url: "https://h/?k=${env:KEY}".into(),
        ..McpServer::default()
    };
    let mut c = McpServer {
        name: "c".into(),
        url: "https://h".into(),
        ..McpServer::default()
    };
    c.headers.insert("A".into(), "Bearer ${env:KEY}".into());
    a.env.clear();
    b.env.clear();
    let said = Opencode::new().withhold(&[a, b, c], &env("\""));
    let names: Vec<&str> = said.iter().map(|w| w.server.as_str()).collect();
    assert_eq!(names, ["a", "b", "c"]);
}

/// A clean value, an unset variable, a server that reads nothing, and a value in the environment that no server reads are all carried as before.
#[test]
fn test_clean_unset_and_unread_values_withhold_nothing() {
    let engine = Opencode::new();
    assert!(engine
        .withhold(&[reading("docs", "KEY")], &env("it's: fine/ok"))
        .is_empty());
    assert!(engine
        .withhold(&[reading("docs", "KEY")], &BTreeMap::new())
        .is_empty());
    let plain = McpServer {
        name: "plain".into(),
        command: "c".into(),
        ..McpServer::default()
    };
    assert!(engine.withhold(&[plain], &env("\"")).is_empty());
    assert!(engine
        .withhold(&[reading("docs", "OTHER")], &env("\""))
        .is_empty());
}

/// Only the offending server is named.
#[test]
fn test_only_the_server_reading_the_bad_value_is_named() {
    let said = Opencode::new().withhold(
        &[reading("good", "OK"), reading("bad", "KEY")],
        &BTreeMap::from([
            ("OK".to_string(), "fine".to_string()),
            ("KEY".to_string(), "\\".to_string()),
        ]),
    );
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].server, "bad");
}
