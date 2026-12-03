//! The options a claude ask offers (owner, after P0: built by ctxloom, not
//! taken from claude's suggestions), and an ask's input bounded for the
//! journal.
//!
//! The rule an ask implies is the tool and its exact input (Q5):
//! `Bash(<command>)` for Bash, `<Tool>(<path>)` for a tool that takes a
//! file's path (Read, Write, Edit, MultiEdit: `file_path`; NotebookEdit:
//! `notebook_path`). Such an ask offers `allow-once`, `allow-session`,
//! `allow-always` and `deny`; any other tool has no rule and offers
//! `allow-once` and `deny` alone. The one vocabulary of every engine (Q2)
//! adds `deny-always` (ACP's `reject_always`).

use sha2::{Digest, Sha256};

use crate::{ApprovalOption, OptionKind};

/// Run the tool, this once.
pub const ALLOW_ONCE: &str = "allow-once";
/// Run it, and the same call again unasked, for the rest of the session.
pub const ALLOW_SESSION: &str = "allow-session";
/// As `allow-session`, and the rule written into the agent's permissions.
pub const ALLOW_ALWAYS: &str = "allow-always";
/// Do not run it.
pub const DENY: &str = "deny";
/// Never run it (ACP's `reject_always`).
pub const DENY_ALWAYS: &str = "deny-always";

/// How much of an ask's input (a command's text, or any other tool's input)
/// is journaled as its excerpt.
pub const EXCERPT_BYTES: usize = 4096;

/// The tools whose rule is their path, and the input key that holds it.
const PATH_TOOLS: [(&str, &str); 5] = [
    ("Read", "file_path"),
    ("Write", "file_path"),
    ("Edit", "file_path"),
    ("MultiEdit", "file_path"),
    ("NotebookEdit", "notebook_path"),
];

/// The rule the ask of `tool` with the input `input_json` implies: none for
/// a tool of neither kind, or an input without its key.
fn rule_of(tool: &str, input_json: &str) -> Option<String> {
    let input: serde_json::Value = serde_json::from_str(input_json).ok()?;
    let key = match tool {
        "Bash" => "command",
        _ => PATH_TOOLS.iter().find(|(name, _)| *name == tool)?.1,
    };
    let value = input.get(key)?.as_str()?;
    Some(format!("{tool}({value})"))
}

fn option(id: &str, kind: OptionKind, rule: &str) -> ApprovalOption {
    ApprovalOption {
        id: id.to_string(),
        kind,
        label: String::new(),
        rule: rule.to_string(),
        engine_option_id: String::new(),
    }
}

/// The options of a claude ask of `tool` with the input `input_json`, in
/// the order offered: four about its rule, or `allow-once` and `deny` alone
/// when it implies none. The labels are the CLI's to say.
pub fn claude_options(tool: &str, input_json: &str) -> Vec<ApprovalOption> {
    match rule_of(tool, input_json) {
        Some(rule) => vec![
            option(ALLOW_ONCE, OptionKind::AllowOnce, ""),
            option(ALLOW_SESSION, OptionKind::AllowSession, &rule),
            option(ALLOW_ALWAYS, OptionKind::AllowAlways, &rule),
            option(DENY, OptionKind::RejectOnce, ""),
        ],
        None => vec![
            option(ALLOW_ONCE, OptionKind::AllowOnce, ""),
            option(DENY, OptionKind::RejectOnce, ""),
        ],
    }
}

/// An option's kind as the API words it (`allow_once`, ...).
pub fn kind_word(kind: OptionKind) -> &'static str {
    match kind {
        OptionKind::AllowOnce => "allow_once",
        OptionKind::AllowSession => "allow_session",
        OptionKind::AllowAlways => "allow_always",
        OptionKind::RejectOnce => "reject_once",
        OptionKind::RejectAlways => "reject_always",
    }
}

/// The tools whose input holds a file's new content: their excerpt is the
/// path alone. A person judges them by where they write, and a body (a
/// `.env`, a key) is the text most likely to hold a secret and the least
/// useful to read in a journal that is kept for good.
const BODY_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// An ask's input as it is journaled: an excerpt (see [`bounded`]), the
/// input's size and its SHA-256 (hex), both of the whole raw input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bounded {
    pub excerpt: String,
    pub bytes: u64,
    pub sha256: String,
}

/// `text` cut to its first [`EXCERPT_BYTES`], on a character's boundary.
fn cut(text: &str) -> &str {
    let mut end = text.len().min(EXCERPT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `text` as free text is journaled: masked (a block that looks like a random
/// token is replaced by its marker, `secret-mask`'s one reading), then cut. It
/// is masked first so a token the cut would split is never kept in part.
fn masked_cut(text: &str) -> String {
    cut(&secret_mask::mask(text).text).to_string()
}

/// `value` with every string in it masked, each on its own: the mask reads
/// blocks cut on whitespace, so a compact JSON line is one block and would be
/// judged, and hidden, whole.
fn masked_strings(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::String(text) => Value::String(secret_mask::mask(&text).text),
        Value::Array(items) => Value::Array(items.into_iter().map(masked_strings).collect()),
        Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(key, item)| (key, masked_strings(item)))
                .collect(),
        ),
        other => other,
    }
}

/// The JSON object of the one `key` with `value`.
fn one_key(key: &str, value: &str) -> String {
    serde_json::json!({ key: value }).to_string()
}

/// The excerpt of the ask of `tool` with the input `input`: a Bash command's
/// text, masked and cut (a person must read it to judge); the path alone of
/// a tool that writes a body ([`BODY_TOOLS`]), and nothing when its input
/// names none; any other tool's input, each string in it masked, then cut.
fn excerpt_of(tool: &str, input: &str) -> String {
    let parsed: Option<serde_json::Value> = serde_json::from_str(input).ok();
    let string_at = |key: &str| {
        parsed
            .as_ref()
            .and_then(|value| value.get(key))
            .and_then(serde_json::Value::as_str)
    };
    if BODY_TOOLS.contains(&tool) {
        let key = PATH_TOOLS
            .iter()
            .find(|(name, _)| *name == tool)
            .map(|(_, key)| *key);
        return key
            .and_then(string_at)
            .map(|path| one_key(key.unwrap_or_default(), path))
            .unwrap_or_default();
    }
    match (tool, string_at("command")) {
        ("Bash", Some(command)) => one_key("command", &masked_cut(command)),
        _ => match parsed {
            Some(value) => cut(&masked_strings(value).to_string()).to_string(),
            None => masked_cut(input),
        },
    }
}

/// The ask of `tool` with the input `input` as it is journaled: its excerpt
/// ([`excerpt_of`]), and the size and SHA-256 of the whole raw input, so what
/// was asked can be told apart without being kept.
pub fn bounded(tool: &str, input: &str) -> Bounded {
    let digest = Sha256::digest(input.as_bytes());
    Bounded {
        excerpt: excerpt_of(tool, input),
        bytes: input.len() as u64,
        sha256: digest.iter().map(|b| format!("{b:02x}")).collect(),
    }
}

#[cfg(test)]
#[path = "options.test.rs"]
mod tests;
