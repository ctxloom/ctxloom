use super::*;

fn ids(options: &[ApprovalOption]) -> Vec<&str> {
    options.iter().map(|o| o.id.as_str()).collect()
}

/// A Bash ask offers allow-once, allow-session, allow-always and deny, the allow rules
/// naming the command.
#[test]
fn a_bash_ask_offers_four_options_about_its_command() {
    let options = claude_options("Bash", r#"{"command":"rm -rf build/","description":"x"}"#);
    assert_eq!(
        ids(&options),
        ["allow-once", "allow-session", "allow-always", "deny"]
    );
    let rules: Vec<&str> = options.iter().map(|o| o.rule.as_str()).collect();
    assert_eq!(
        rules,
        ["", "Bash(rm -rf build/)", "Bash(rm -rf build/)", ""]
    );
    let kinds: Vec<OptionKind> = options.iter().map(|o| o.kind).collect();
    assert_eq!(
        kinds,
        [
            OptionKind::AllowOnce,
            OptionKind::AllowSession,
            OptionKind::AllowAlways,
            OptionKind::RejectOnce
        ]
    );
    assert!(options
        .iter()
        .all(|o| o.label.is_empty() && o.engine_option_id.is_empty()));
}

/// An edit-style tool's session and always rules name its file or notebook path.
#[test]
fn a_path_tools_rule_is_its_path() {
    for (tool, input, rule) in [
        (
            "Edit",
            r#"{"file_path":"src/main.rs"}"#,
            "Edit(src/main.rs)",
        ),
        ("Write", r#"{"file_path":"NOTES.md"}"#, "Write(NOTES.md)"),
        ("Read", r#"{"file_path":"a"}"#, "Read(a)"),
        ("MultiEdit", r#"{"file_path":"b"}"#, "MultiEdit(b)"),
        (
            "NotebookEdit",
            r#"{"notebook_path":"n.ipynb"}"#,
            "NotebookEdit(n.ipynb)",
        ),
    ] {
        let options = claude_options(tool, input);
        assert_eq!(options.len(), 4, "{tool}");
        assert_eq!(options[1].rule, rule, "{tool}");
    }
}

/// A tool with no rule shape, or input that lacks its key or is not JSON, offers only
/// allow-once and deny, never a rule that would over-grant.
#[test]
fn any_other_tool_or_an_input_without_its_key_offers_allow_once_and_deny_alone() {
    for (tool, input) in [
        ("mcp__github__create_issue", r#"{"title":"flaky test"}"#),
        ("Bash", r#"{"description":"no command"}"#),
        ("Bash", "not json"),
        ("Edit", r#"{"notebook_path":"n"}"#),
        ("Bash", r#"{"command":7}"#),
    ] {
        assert_eq!(
            ids(&claude_options(tool, input)),
            ["allow-once", "deny"],
            "{tool} {input}"
        );
    }
}

/// Each option kind is worded as the API names it.
#[test]
fn a_kind_is_worded_as_the_api_says_it() {
    assert_eq!(kind_word(OptionKind::AllowOnce), "allow_once");
    assert_eq!(kind_word(OptionKind::AllowSession), "allow_session");
    assert_eq!(kind_word(OptionKind::AllowAlways), "allow_always");
    assert_eq!(kind_word(OptionKind::RejectOnce), "reject_once");
    assert_eq!(kind_word(OptionKind::RejectAlways), "reject_always");
}

/// A token-shaped secret: random-looking, so the one mask reads it.
const TOKEN: &str = "sk-9fQ2xZ7LmV8bT3nR1cY6wK4pD0aHjE5uG"; // gitleaks:allow

fn excerpt_value(excerpt: &str) -> serde_json::Value {
    serde_json::from_str(excerpt).expect("the excerpt of a tool with a path or command is JSON")
}

/// An input excerpt is cut at the byte bound on a character boundary, while its size
/// and SHA-256 describe the whole input.
#[test]
fn an_input_is_bounded_on_a_character_with_its_size_and_digest() {
    let small = bounded("WebFetch", "abc");
    assert_eq!(small.excerpt, "abc");
    assert_eq!(small.bytes, 3);
    assert_eq!(
        small.sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let big = "\u{e9}".repeat(EXCERPT_BYTES);
    let cut = bounded("WebFetch", &big);
    assert_eq!(cut.bytes, (EXCERPT_BYTES * 2) as u64);
    assert_eq!(cut.excerpt.len(), EXCERPT_BYTES);
    let odd = format!("a{}", "\u{e9}".repeat(EXCERPT_BYTES));
    assert_eq!(bounded("WebFetch", &odd).excerpt.len(), EXCERPT_BYTES - 1);
    let exact = "x".repeat(EXCERPT_BYTES + 1);
    assert_eq!(bounded("WebFetch", &exact).excerpt.len(), EXCERPT_BYTES);
}

/// A Bash ask keeps only its command text, so a person can judge it, with the size of
/// the whole input.
#[test]
fn a_bash_ask_keeps_its_command_text_for_a_person_to_judge() {
    let input = r#"{"command":"cargo test --workspace","description":"run the tests","timeout":5}"#;
    let kept = bounded("Bash", input);
    assert_eq!(
        excerpt_value(&kept.excerpt),
        serde_json::json!({"command": "cargo test --workspace"})
    );
    assert_eq!(kept.bytes, input.len() as u64);
}

/// A secret token inside a Bash command is masked in the excerpt while the surrounding
/// command stays readable.
#[test]
fn a_bash_command_has_a_token_in_it_masked() {
    let input = serde_json::json!({"command": format!("curl -H 'X-Key: {TOKEN}' https://x.test")});
    let kept = bounded("Bash", &input.to_string());
    assert!(!kept.excerpt.contains(TOKEN), "{}", kept.excerpt);
    let command = excerpt_value(&kept.excerpt)["command"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(command.starts_with("curl -H"), "{command}");
    assert!(command.contains("[masked:"), "{command}");
    assert!(command.ends_with("https://x.test"), "{command}");
}

/// A long Bash command is cut to the excerpt bound, while the recorded size is the
/// whole input's.
#[test]
fn a_bash_command_is_cut_to_the_excerpt_bound_before_it_is_kept() {
    let input = serde_json::json!({"command": "x ".repeat(EXCERPT_BYTES)});
    let kept = bounded("Bash", &input.to_string());
    let command = excerpt_value(&kept.excerpt)["command"]
        .as_str()
        .unwrap()
        .len();
    assert!(command <= EXCERPT_BYTES, "{command}");
    assert_eq!(kept.bytes, input.to_string().len() as u64);
}

/// A file-writing tool's excerpt holds its path only, never the content or edit text
/// that may carry a secret.
#[test]
fn a_file_writing_tool_is_kept_as_its_path_and_never_its_body() {
    for (tool, key) in [
        ("Write", "file_path"),
        ("Edit", "file_path"),
        ("MultiEdit", "file_path"),
        ("NotebookEdit", "notebook_path"),
    ] {
        let input = serde_json::json!({
            key: "/work/.env",
            "content": format!("API_KEY={TOKEN}"),
            "old_string": TOKEN,
            "new_string": "x",
            "new_source": TOKEN,
        })
        .to_string();
        let kept = bounded(tool, &input);
        assert!(!kept.excerpt.contains(TOKEN), "{tool}: {}", kept.excerpt);
        assert_eq!(
            excerpt_value(&kept.excerpt),
            serde_json::json!({ key: "/work/.env" }),
            "{tool}"
        );
        assert_eq!(kept.bytes, input.len() as u64, "{tool}");
        assert_eq!(kept.sha256, bounded("WebFetch", &input).sha256, "{tool}");
    }
}

/// A file-writing tool whose input is not JSON keeps no excerpt, since nothing can be
/// told apart from a secret.
#[test]
fn a_file_writing_tool_whose_input_is_no_json_keeps_no_text_at_all() {
    let kept = bounded("Write", &format!("not json {TOKEN}"));
    assert_eq!(kept.excerpt, "");
    assert_eq!(kept.bytes, format!("not json {TOKEN}").len() as u64);
}

/// Any other tool's excerpt is kept but has secret tokens masked.
#[test]
fn any_other_tool_has_a_token_in_its_excerpt_masked() {
    let input = serde_json::json!({"url": "https://x.test", "prompt": TOKEN}).to_string();
    let kept = bounded("WebFetch", &input);
    assert!(!kept.excerpt.contains(TOKEN), "{}", kept.excerpt);
    assert!(kept.excerpt.contains("https://x.test"), "{}", kept.excerpt);
}

/// A Bash input with no command key is treated as plain text and has tokens masked.
#[test]
fn a_bash_ask_with_no_command_is_masked_as_any_other_text() {
    let kept = bounded("Bash", &format!("garbled {TOKEN}"));
    assert!(!kept.excerpt.contains(TOKEN), "{}", kept.excerpt);
    assert!(kept.excerpt.starts_with("garbled"), "{}", kept.excerpt);
}
