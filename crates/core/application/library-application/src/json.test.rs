//! The configuration's values as JSON and in YAML's flow form.

use serde_json::json;
use tidemark_files::{Loader as _, Value};

use super::{flow, permissions, scalar};

fn doc(text: &str) -> Value {
    tidemark_yaml::Yaml::default()
        .read(&mut text.as_bytes())
        .expect("a document")
        .tree()
        .clone()
}

// mutants: a scalar reads as the type it looks like (Go's yaml decode:
// booleans, integers, else text).
#[test]
fn test_a_scalar_reads_as_what_it_looks_like() {
    assert_eq!(scalar("true"), json!(true));
    assert_eq!(scalar("false"), json!(false));
    assert_eq!(scalar("12"), json!(12));
    assert_eq!(scalar("-3"), json!(-3));
    assert_eq!(scalar("abc"), json!("abc"));
    assert_eq!(scalar("True"), json!("True"));
    assert_eq!(scalar("1.5"), json!("1.5"));
}

// mutants: a permissions block is an object of typed values, nesting kept;
// anything else is `{}`.
#[test]
fn test_a_permissions_block_is_an_object_and_anything_else_is_empty() {
    let block = doc(
        "approver: human\nlimit: 3\nsafe: true\nlist: [a, b]\nnothing:\nclaude-code:\n  mode: plan\n",
    );
    assert_eq!(
        permissions(&block),
        json!({
            "approver": "human",
            "limit": 3,
            "safe": true,
            "list": ["a", "b"],
            "nothing": null,
            "claude-code": {"mode": "plan"},
        })
    );
    assert_eq!(permissions(&doc("[a, b]\n")), json!({}));
    assert_eq!(permissions(&doc("plain\n")), json!({}));
    assert_eq!(permissions(&Value::Null), json!({}));
}

// Ruling 67: a value on one line in YAML's flow form, keys sorted as the
// config writer writes them: what is shown is what is written.
#[test]
fn test_a_value_in_flow_form_sorts_its_keys_as_written() {
    assert_eq!(
        flow(&doc(
            "model: haiku\neffort: low\npermissions:\n  mode: plan\n"
        )),
        "{effort: low, model: haiku, permissions: {mode: plan}}"
    );
    assert_eq!(flow(&doc("[a, b]\n")), "[a, b]");
    assert_eq!(flow(&doc("plain\n")), "plain");
    assert_eq!(flow(&doc("{}\n")), "{}");
    assert_eq!(flow(&doc("a:\n")), "{a: null}");
    assert_eq!(flow(&Value::Null), "null");
}

// Owner rulings 135, 137: an engine's permissions document is handed on as
// JSON in the order it was written, nesting and lists kept, each scalar as
// what it reads as; a key or a text that needs escaping is escaped.
#[test]
fn test_a_document_is_json_text_in_the_order_it_was_written() {
    use super::{document, document_text};
    let written = doc(
        "z: deny\n\"*\": ask\nallow: [Read, \"Bash(git *)\"]\nflag: true\nn: 7\nnested:\n  b: 1\n  a: [x]\nquote: 'say \"hi\"'\n",
    );
    let text = document_text(&written);
    assert_eq!(
        text,
        r#"{"z":"deny","*":"ask","allow":["Read","Bash(git *)"],"flag":true,"n":7,"nested":{"b":1,"a":["x"]},"quote":"say \"hi\""}"#
    );
    // The same document, read back, is the JSON of [`document`].
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(parsed, document(&written));
}
