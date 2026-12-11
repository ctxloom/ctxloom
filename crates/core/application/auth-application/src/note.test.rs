//! The catalog test for this crate (CLAUDE.md, "Errors are localizable"):
//! every code is prefixed with the crate's name, every sample has a message,
//! and a message uses exactly its error's args.

use std::collections::BTreeSet;

use super::*;

presentation::english_for!(&[crate::EN_US.1]);

/// The `$variables` of the message `id`: its own lines, up to the next
/// message.
fn message_vars(id: &str) -> Option<BTreeSet<String>> {
    let mut lines = EN_US
        .1
        .lines()
        .skip_while(|l| !l.starts_with(&format!("{id} =")));
    let first = lines.next()?;
    let rest = lines.take_while(|l| l.starts_with(' ') || l.is_empty());
    let text: Vec<&str> = std::iter::once(first).chain(rest).collect();
    let text = text.join("\n");
    let mut found = BTreeSet::new();
    let mut tail = text.as_str();
    while let Some(at) = tail.find('$') {
        let name: String = tail[at + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if !name.is_empty() {
            found.insert(name);
        }
        tail = &tail[at + 1..];
    }
    Some(found)
}

/// Every diagnostic sample's code carries the crate prefix, and its catalog message uses
/// exactly the variables its args supply and renders to real English.
#[test]
fn test_every_code_is_prefixed_and_its_message_uses_exactly_its_args() {
    let samples = diagnostic_samples();
    assert!(!samples.is_empty());
    for sample in &samples {
        let code = sample.code();
        assert!(code.starts_with("auth-application-"), "{code}");
        let args: BTreeSet<String> = sample.args().iter().map(|(k, _)| k.to_string()).collect();
        assert_eq!(message_vars(code).as_ref(), Some(&args), "{code}");
        let english = sample.english();
        assert!(
            !english.is_empty() && english != code,
            "{code}: {english:?}"
        );
        assert!(
            !english.contains('$') && !english.contains('{'),
            "{code}: {english:?}"
        );
    }
}

/// Every message in the catalog has a diagnostic sample, so no message ships unrendered by the
/// catalog test.
#[test]
fn test_every_message_of_the_catalog_has_a_sample() {
    let sampled: BTreeSet<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    let messages: BTreeSet<String> = EN_US
        .1
        .lines()
        .filter(|l| l.starts_with("auth-application-"))
        .filter_map(|l| l.split_once(" =").map(|(id, _)| id.to_string()))
        .filter(|id| !id.ends_with("-fix"))
        .collect();
    assert_eq!(sampled, messages);
}

/// The Claude remedy lives in the catalog under its own code, in the words the doctor row's
/// tests pin.
#[test]
fn test_the_claude_remedy_is_its_catalog_message() {
    assert_eq!(Note::ClaudeRemedy.code(), "auth-application-claude-remedy");
    assert_eq!(
        said(&Note::ClaudeRemedy),
        "run `claude setup-token` and export CLAUDE_CODE_OAUTH_TOKEN (or store it in your secret manager)"
    );
}

/// A child agent's remedy names the one variable to export, or one of several, with the claude
/// setup-token hint where it applies.
#[test]
fn test_a_child_remedy_names_one_variable_or_one_of_several() {
    assert_eq!(
        said(&Note::ChildRemedyOne {
            variable: "A".to_string(),
            engine: "claude-code".to_string()
        }),
        "for a child agent, export A, or name the variable it reads in engines.claude-code.auth.<type>.env and export that"
    );
    assert_eq!(
        said(&Note::ChildRemedyManyClaude {
            variables: "A, B".to_string(),
            engine: "claude-code".to_string()
        }),
        "for a child agent, export one of A, B, or name the variable it reads in engines.claude-code.auth.<type>.env and export that (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN)"
    );
}
