//! `loadout` and `init prompt` under `--format json`: their document and
//! their text are the `value` of ONE envelope with a declared type, so a
//! consumer that reads them back unwraps `value`. The text forms are the
//! raw document and the raw body, unchanged.

use serde_json::Value;

use super::library::Project;

/// The envelope's six keys, in the order the family prints them.
const ENVELOPE_KEYS: [&str; 6] = ["tidemark", "source", "type", "value", "notes", "error"];

/// What `stdout` holds as exactly ONE JSON document: not a stream of lines
/// and not text before or after it.
fn one_document(stdout: &str) -> Value {
    serde_json::from_str(stdout)
        .unwrap_or_else(|e| panic!("stdout is not one JSON document ({e}): {stdout}"))
}

/// Asserts `document` is a successful ctxloom envelope of `type_name`.
fn assert_envelope_of(document: &Value, type_name: &str) {
    let keys: Vec<&str> = document
        .as_object()
        .unwrap_or_else(|| panic!("not an object: {document}"))
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ENVELOPE_KEYS, "{document}");
    assert!(document["tidemark"].is_u64(), "{document}");
    assert_eq!(document["source"], "ctxloom", "{document}");
    assert_eq!(document["type"], type_name, "{document}");
    assert_eq!(document["notes"], serde_json::json!([]), "{document}");
    assert!(document["error"].is_null(), "{document}");
}

/// `loadout --format json` is one Loadout envelope whose value is exactly what the yaml form prints.
#[test]
fn test_loadout_under_json_is_one_envelope_whose_value_is_the_yaml_document() {
    let project = Project::initialized();
    let yaml = project.run(&["loadout", "--format", "yaml"]);
    yaml.succeeds();
    let json = project.run(&["loadout", "--format", "json"]);
    json.succeeds();
    let document = one_document(&json.stdout);
    assert_envelope_of(&document, "ctxloom.cli.v1.Loadout");
    // The consumer unwraps `value` and has exactly what the yaml form prints.
    assert_eq!(document["value"], yaml.stdout.as_str(), "{document}");
}

/// Bare `loadout` prints the bare YAML document, not an envelope, and matches `--format yaml`.
#[test]
fn test_the_loadout_text_form_is_still_the_bare_yaml_document() {
    let project = Project::initialized();
    let bare = project.run(&["loadout"]);
    bare.succeeds();
    assert!(
        angzarr_yaml::parse(&bare.stdout).is_ok(),
        "not yaml: {}",
        bare.stdout
    );
    assert!(
        serde_json::from_str::<Value>(&bare.stdout).is_err(),
        "the bare loadout is an envelope: {}",
        bare.stdout
    );
    assert_eq!(
        bare.stdout,
        project.run(&["loadout", "--format", "yaml"]).stdout
    );
}

/// `init prompt --format json` is one InitPrompt envelope whose value is exactly the text form.
#[test]
fn test_init_prompt_under_json_is_one_envelope_whose_value_is_the_interview_text() {
    let project = Project::initialized();
    let text = project.run(&["init", "prompt", "--format", "text"]);
    text.succeeds();
    let json = project.run(&["init", "prompt", "--format", "json"]);
    json.succeeds();
    let document = one_document(&json.stdout);
    assert_envelope_of(&document, "ctxloom.cli.v1.InitPrompt");
    assert_eq!(document["value"], text.stdout.as_str(), "{document}");
}

/// `init prompt`, bare or as text, prints the raw interview body, not an envelope.
#[test]
fn test_the_init_prompt_text_form_is_still_the_raw_body() {
    let project = Project::initialized();
    for args in [
        &["init", "prompt"][..],
        &["init", "prompt", "--format", "text"],
    ] {
        let ran = project.run(args);
        ran.succeeds();
        assert!(
            ran.stdout.contains("Step 1 \u{2014} Open, orient, scan"),
            "{args:?}: {}",
            ran.stdout
        );
        assert!(
            serde_json::from_str::<Value>(&ran.stdout).is_err(),
            "{args:?} printed an envelope: {}",
            ran.stdout
        );
    }
}
