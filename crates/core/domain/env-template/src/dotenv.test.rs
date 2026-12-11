use super::*;

/// A dotenv file parses names, comments, the export prefix and bare, single-quoted and
/// double-quoted values with their escape rules.
#[test]
fn test_names_comments_export_and_the_three_value_forms() {
    let got = parse(
        "# a comment\n\nA=bare value # trailing\nexport B=2\nC='single $X \\n'\nD=\"dq \\\"q\\\" \\\\ \\n end\"\nE=\nF = spaced\n",
    );
    let v = |k: &str| got.entries.get(k).map(String::as_str);
    assert_eq!(v("A"), Some("bare value"));
    assert_eq!(v("B"), Some("2"));
    assert_eq!(v("C"), Some("single $X \\n"), "single quotes are literal");
    assert_eq!(v("D"), Some("dq \"q\" \\ \n end"));
    assert_eq!(v("E"), Some(""));
    assert_eq!(v("F"), Some("spaced"));
    assert!(got.skipped.is_empty(), "{got:?}");
}

/// A malformed dotenv line is skipped and reported by line number without stopping the
/// lines after it.
#[test]
fn test_a_malformed_line_is_skipped_and_counted_by_number() {
    let got = parse("OK=1\nno equals here\n=novalue\n1BAD=x\nC=\"unclosed\nD='x' junk\nE=2\n");
    assert_eq!(got.skipped, [2, 3, 4, 5, 6]);
    assert_eq!(
        got.entries.keys().map(String::as_str).collect::<Vec<_>>(),
        ["E", "OK"]
    );
}

/// A later dotenv line overrides an earlier one for the same name, and Debug output
/// never shows a value.
#[test]
fn test_a_later_line_of_a_name_wins_and_debug_names_only() {
    let got = parse("A=first\nA=second-secret-not-real\n");
    assert_eq!(
        got.entries.get("A").map(String::as_str),
        Some("second-secret-not-real")
    );
    assert!(!format!("{got:?}").contains("second-secret"));
}

/// A comment may follow a closing quote, with or without a space, without becoming part
/// of the value.
#[test]
fn test_a_closing_quote_may_be_followed_by_a_comment() {
    let got = parse("A='x' # why\nB=\"y\"#why\n");
    assert_eq!(got.entries.get("A").map(String::as_str), Some("x"));
    assert_eq!(got.entries.get("B").map(String::as_str), Some("y"));
}
