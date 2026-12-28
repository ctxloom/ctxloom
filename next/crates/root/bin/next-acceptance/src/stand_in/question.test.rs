use super::{given, is_question};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn bare() -> Vec<String> {
    args(&[
        "-p",
        "--model",
        "haiku",
        "--output-format",
        "stream-json",
        "--verbose",
        "--tools",
        "",
        "--strict-mcp-config",
        "--mcp-config",
        r#"{"mcpServers":{}}"#,
        "--settings",
        r#"{"hooks":{}}"#,
        "--no-session-persistence",
    ])
}

#[test]
fn a_question_with_nothing_given_is_a_question_and_gives_nothing() {
    assert!(is_question(&bare()));
    assert_eq!(given(&bare()), Vec::<String>::new());
}

#[test]
fn a_child_is_no_question_and_each_thing_given_to_a_question_is_named() {
    let mut child = bare();
    child.extend(args(&["--input-format", "stream-json"]));
    assert!(!is_question(&child));
    for (flag, word) in [
        (vec!["--allowedTools", "Bash"], "--allowedTools"),
        (
            vec!["--permission-prompt-tool", "x"],
            "--permission-prompt-tool",
        ),
        (vec!["--resume", "abc"], "--resume"),
    ] {
        let mut more = bare();
        more.extend(args(&flag));
        assert!(given(&more).contains(&word.to_owned()), "{flag:?}");
    }
    let mut tools = bare();
    let at = tools.iter().position(|a| a == "--tools").unwrap();
    tools[at + 1] = "Bash".to_owned();
    assert_eq!(given(&tools), ["tools"]);
    let servers = args(&["-p", "--output-format", "stream-json", "--tools", ""]);
    assert!(given(&servers).contains(&"mcp-servers".to_owned()));
    assert!(given(&servers).contains(&"session-on-disk".to_owned()));
    assert!(given(&servers).contains(&"hooks".to_owned()));
}
