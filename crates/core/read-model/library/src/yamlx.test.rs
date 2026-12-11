//! Ported from Go's `internal/shared/keymatch/keymatch_test.go` (the matcher);
//! `key_line` has no Go counterpart (Go's YAML nodes carry their lines).

use super::*;

/// A misspelt key gets the nearest known key as a suggestion, and nothing when no key is
/// close enough.
#[test]
fn test_nearest_suggests_within_the_budget_only() {
    let known = ["hooks", "mcp", "notes"];
    assert_eq!(nearest("hoooks", &known), "hooks");
    assert_eq!(nearest("note", &known), "notes");
    assert_eq!(nearest("zzzzzz", &known), "");
    // The budget is a third of the key's length, at least one: one edit
    // allowed for a short key, none for a longer distance.
    assert_eq!(nearest("mc", &known), "mcp");
    assert_eq!(nearest("cp", &known), "mcp");
    assert_eq!(nearest("xyz", &known), "");
}

/// When several known keys are equally near, the first listed is suggested.
#[test]
fn test_the_first_of_equally_near_keys_wins() {
    assert_eq!(nearest("tag", &["tags", "tab"]), "tags");
}

/// A key's line is found by its path through maps and lists, and an unknown path falls
/// back to line one.
#[test]
fn test_key_line_finds_nested_keys() {
    let text = "version: 1\nmcp:\n  m:\n    command: x\n    note: y\nhooks:\n  pre_tool:\n    - command: a\n      bogus: 1\n";
    assert_eq!(key_line(text, &["version"]), 1);
    assert_eq!(key_line(text, &["mcp", "m", "note"]), 5);
    assert_eq!(key_line(text, &["hooks", "pre_tool", "[]", "bogus"]), 9);
    assert_eq!(key_line(text, &["nope"]), 1);
}

/// Blank and comment lines between a parent and its child do not hide the child's line.
#[test]
fn test_key_line_steps_over_blank_and_comment_lines() {
    let text = "mcp:\n# top comment\n\n  m:\n\n# c\n    command: x\n";
    assert_eq!(key_line(text, &["mcp", "m", "command"]), 7);
    assert_eq!(key_line(text, &["mcp", "m"]), 4);
}

/// A `---` document start is accepted even after blank or comment lines, which the
/// underlying YAML reader does not do itself.
#[test]
fn test_a_document_start_after_blank_and_comment_lines_is_taken_in_stride() {
    for text in [
        "---\na: b\n",
        "# c\n---\na: b\n",
        "\n---\na: b\n",
        "\n# c\n\n---\na: b\n",
    ] {
        let value = parse(text).unwrap_or_else(|e| panic!("{text:?}: {e:?}"));
        assert_eq!(
            value.get("a").and_then(Value::as_str),
            Some("b"),
            "{text:?}"
        );
    }
}

/// Booleans read in every YAML 1.1 spelling and any case, null reads as false, and
/// anything else is refused with a message naming what was found.
#[test]
fn test_a_boolean_takes_every_yaml_spelling() {
    let s = |t: &str| Value::Scalar(t.to_string());
    for yes in ["true", "TRUE", "yes", "on", "y", "Y"] {
        assert_eq!(boolean(&s(yes)), Ok(true), "{yes}");
    }
    for no in ["false", "False", "no", "off", "n", "N"] {
        assert_eq!(boolean(&s(no)), Ok(false), "{no}");
    }
    assert_eq!(boolean(&Value::Null), Ok(false));
    assert_eq!(
        boolean(&s("maybe")),
        Err("expected a boolean, found \"maybe\"".to_string())
    );
    assert_eq!(
        boolean(&Value::Seq(Vec::new())),
        Err("expected a boolean, found a list".to_string())
    );
}

/// A refusal describes the found value as nothing, a scalar, a list or a mapping.
#[test]
fn test_a_refusal_names_the_kind_of_value_found() {
    assert_eq!(kind(&Value::Null), "nothing");
    assert_eq!(kind(&Value::Scalar("x".into())), "a scalar");
    assert_eq!(kind(&Value::Seq(Vec::new())), "a list");
    assert_eq!(kind(&Value::Map(Vec::new())), "a mapping");
}

/// The edit-distance budget for a suggestion is a third of the key's length, at least one
/// and at most two.
#[test]
fn test_the_budget_is_a_third_of_the_keys_length_between_one_and_two() {
    assert_eq!(nearest("abc", &["axx"]), "");
    assert_eq!(nearest("abc", &["axc"]), "axc");
    assert_eq!(nearest("abcdef", &["abcxyf"]), "abcxyf");
    assert_eq!(nearest("abcdef", &["abxyzf"]), "");
    assert_eq!(nearest("abcdefghi", &["abcdefgxy"]), "abcdefgxy");
    assert_eq!(nearest("abcdefghi", &["abcdexyzi"]), "");
    assert_eq!(nearest("abcdefghijkl", &["abcdefghixyz"]), "");
    assert_eq!(nearest("abcdefghijkl", &["abcdefghijxy"]), "abcdefghijxy");
}
