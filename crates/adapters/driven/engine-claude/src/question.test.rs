use super::question_args;

fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// A question's arguments name the model and give the program no tools, no MCP servers, no kept session, no slash commands, no setting sources and no hooks.
#[test]
fn a_question_has_no_tools_no_servers_no_session_and_no_settings_of_the_user() {
    let args = question_args("haiku");
    assert_eq!(after(&args, "--model"), Some("haiku"));
    assert_eq!(
        after(&args, "--tools"),
        Some(""),
        "none of the program's own tools"
    );
    assert!(args.contains(&"--strict-mcp-config".to_owned()));
    assert_eq!(after(&args, "--mcp-config"), Some(r#"{"mcpServers":{}}"#));
    assert!(args.contains(&"--no-session-persistence".to_owned()));
    assert!(args.contains(&"--disable-slash-commands".to_owned()));
    assert_eq!(after(&args, "--setting-sources"), Some(""));
    let settings: serde_json::Value =
        serde_json::from_str(after(&args, "--settings").expect("settings")).expect("json");
    assert_eq!(settings["hooks"], serde_json::json!({}), "no hook");
}

/// A question's arguments carry no flag that lets a tool run unasked, resumes a session, or adds to the system prompt.
#[test]
fn a_question_is_never_given_a_way_to_make_a_tool_run_without_asking() {
    let args = question_args("haiku").join(" ");
    for forbidden in [
        "--dangerously-skip-permissions",
        "--allowedTools",
        "--permission-prompt-tool",
        "bypassPermissions",
        "--resume",
        "--continue",
        "--append-system-prompt",
    ] {
        assert!(!args.contains(forbidden), "{forbidden}");
    }
}
