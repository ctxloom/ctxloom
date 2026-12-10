//! Errors: text is `ctxloom: error: <message>` then its fix as a `note:`;
//! under json the refusal is the `error` of the one document on stdout, and
//! nothing is on stderr.

use serde_json::Value;

use super::run;

/// `error` is a line: its message, code and severity, and its fix, where the
/// error has a remedy, as its one `INFO` child with no code.
fn assert_error(error: &Value, what: &str) {
    assert!(
        error["code"].as_str().is_some_and(|c| !c.is_empty()),
        "{what}: {error}"
    );
    assert!(
        error["message"].as_str().is_some_and(|m| !m.is_empty()),
        "{what}: {error}"
    );
    assert_eq!(error["severity_text"], "ERROR", "{what}: {error}");
    assert!(error["ext"]["args"].is_object(), "{what}: {error}");
    assert!(
        error["ext"]["exit"].as_u64().is_some_and(|e| e >= 10),
        "{what}: {error}"
    );
    for child in error["children"].as_array().expect("children") {
        assert!(child["message"].as_str().is_some_and(|m| !m.is_empty()));
    }
}

/// A refusal under json is the one document on stdout, its `error` the
/// refusal's line, and nothing on stderr.
#[test]
fn test_a_refusal_under_json_is_the_error_of_the_one_document_on_stdout() {
    let ran = run(&["--format", "json", "test", "refuse"]);
    assert_eq!(ran.code, 48, "{}", ran.said());
    assert_eq!(ran.stderr, "", "nothing on stderr under json");
    let document = ran.document();
    assert!(document["value"].is_null(), "{}", ran.said());
    assert!(document["type"].is_null(), "{}", ran.said());
    assert_eq!(document["notes"], serde_json::json!([]), "{}", ran.said());
    assert_error(&document["error"], "a refusal");
    assert_eq!(document["error"]["ext"]["exit"], 48, "{}", ran.said());
}

/// A usage error under `--format json`, either spelling, is the `error` of the one document on stdout, with nothing on stderr.
#[test]
fn test_a_usage_error_under_json_is_the_error_of_the_one_document() {
    for args in [
        &["--format", "json", "frobnicate"][..],
        &["--format=json", "frobnicate"],
    ] {
        let ran = run(args);
        assert_eq!(ran.code, 48, "{args:?}: {}", ran.said());
        assert_eq!(ran.stderr, "", "{args:?}");
        assert_error(&ran.document()["error"], "a usage error");
    }
}

/// A refusal's text form leads with the same message its json form carries.
#[test]
fn test_the_error_s_message_is_the_text_error_s() {
    let json = run(&["--format", "json", "test", "refuse"]);
    let text = run(&["--format", "text", "test", "refuse"]);
    let message = json.envelope()["message"]
        .as_str()
        .expect("a message")
        .to_string();
    assert_eq!(
        text.stderr.lines().next(),
        Some(format!("ctxloom: error: {message}").as_str()),
        "{}",
        text.said()
    );
}

/// A refusal under text goes to stderr as the error line then a `note:` fix, with nothing on stdout and no JSON.
#[test]
fn test_a_refusal_under_text_is_the_message_then_its_fix() {
    let ran = run(&["--format", "text", "test", "refuse"]);
    assert_eq!(ran.code, 48, "{}", ran.said());
    assert_eq!(ran.stdout, "", "no document under text");
    assert!(ran.stderr.starts_with("ctxloom: error: "), "{}", ran.said());
    assert!(
        ran.stderr.lines().any(|l| l.starts_with("  note: ")),
        "{}",
        ran.said()
    );
    assert!(serde_json::from_str::<Value>(&ran.stderr).is_err());
}

/// Owner ruling: the error carries the remedy, the same text as the `  note:`
/// line of the text format.
#[test]
fn test_the_error_s_fix_is_the_text_error_s_note_line() {
    let json = run(&["--format", "json", "test", "refuse"]);
    let text = run(&["--format", "text", "test", "refuse"]);
    let fix = json.envelope()["children"][0]["message"]
        .as_str()
        .expect("a fix among the error's children")
        .to_string();
    assert!(
        text.stderr.lines().any(|l| l == format!("  note: {fix}")),
        "{}",
        text.said()
    );
}

/// An error with no remedy in the catalog has no children.
#[test]
fn test_an_error_without_a_remedy_has_no_children() {
    let ran = run(&["--format", "json", "test", "findings"]);
    let error = ran.envelope();
    assert_error(&error, "an error without a remedy");
    assert_eq!(error["children"], serde_json::json!([]), "{}", ran.said());
    assert_eq!(error["ext"]["exit"], 49, "{}", ran.said());
}

/// With no `--format`, an error off a terminal is the json document's `error`, refusals and usage errors alike.
#[test]
fn test_off_a_terminal_an_error_is_the_document_with_no_explicit_format() {
    // D28: json off a terminal. No --format; stdout is a pipe here.
    for args in [&["test", "refuse"][..], &["frobnicate"]] {
        let ran = run(args);
        assert_eq!(ran.code, 48, "{args:?}: {}", ran.said());
        assert_eq!(ran.stderr, "", "{args:?}");
        assert_error(&ran.document()["error"], "an error off a terminal");
    }
}
