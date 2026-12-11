//! The catalog test for this crate (CLAUDE.md, "Errors are localizable"):
//! every code is prefixed with the crate's name, every sample has a message,
//! and a message uses exactly its error's args.

use std::collections::BTreeSet;

use coded_diagnostic::Report;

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
        assert!(code.starts_with("deps-application-"), "{code}");
        let args: BTreeSet<String> = sample.args().iter().map(|(k, _)| k.to_string()).collect();
        assert_eq!(message_vars(code).as_ref(), Some(&args), "{code}");
        let english = sample.english();
        assert!(
            !english.is_empty() && english != code,
            "{code}: {english:?}"
        );
        assert!(
            !english.contains('$') && !english.contains("{ "),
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
        .filter(|l| l.starts_with("deps-application-"))
        .filter_map(|l| l.split_once(" =").map(|(id, _)| id.to_string()))
        .filter(|id| !id.ends_with("-fix"))
        .collect();
    assert_eq!(sampled, messages);
}

/// An error and a notice display as their code followed by their args, never as English.
#[test]
fn test_display_is_the_code_and_the_args() {
    assert_eq!(
        AppError::Required { what: "n".into() }.to_string(),
        "deps-application-required what=n"
    );
    assert_eq!(
        Notice::RemoteUnregistered { url: "u".into() }.to_string(),
        "deps-application-notice-remote-unregistered url=u"
    );
}

/// What broke (an adapter, a file, a clone, a fetch, a publish, a pull) exits failed, and what
/// the request or state declines exits refused.
#[test]
fn test_an_error_is_failed_or_declined_by_its_kind() {
    use exit_code::{Exit, ExitClass};
    let s = String::new;
    let failed = [
        AppError::Cause(Box::new(AppError::DefaultNeedsName)),
        AppError::File {
            what: s(),
            cause: Report::of(&AppError::DefaultNeedsName),
        },
        AppError::PullFailed {
            count: 1,
            refs: s(),
        },
        AppError::Browse {
            remote: s(),
            cause: Report::of(&AppError::DefaultNeedsName),
        },
        AppError::Publish {
            remote: s(),
            cause: Report::of(&AppError::DefaultNeedsName),
        },
        AppError::DiscoverFailed {
            cause: Report::of(&AppError::DefaultNeedsName),
        },
        AppError::CloneNotRefreshed {
            url: s(),
            cause: Report::of(&AppError::DefaultNeedsName),
        },
        AppError::Unreadable {
            what: s(),
            cause: Report::of(&AppError::DefaultNeedsName),
        },
    ];
    for error in failed {
        assert_eq!(error.exit(), Exit::FAILED, "{error:?}");
    }
    let declined = [
        AppError::cause(AppError::DefaultNeedsName),
        AppError::Required { what: s() },
        AppError::NotRegistered { url: s() },
        AppError::Conflict { items: s() },
        AppError::NoRemoteNamed { name: s() },
        AppError::DefaultNeedsName,
        AppError::NothingToHold {
            name: s(),
            verb: s(),
        },
        AppError::BundleNotFound { name: s() },
        AppError::BadDestination {
            to: s(),
            known: s(),
        },
        AppError::PullRequestNeedsForge {
            remote: s(),
            forge: s(),
        },
        AppError::DiscoverSource { source: s() },
        AppError::EmptyFile { path: s() },
        AppError::NotRemoteReference { reference: s() },
        AppError::RefreshAborted {
            cause: Report::of(&AppError::DefaultNeedsName),
        },
    ];
    for error in declined {
        assert_eq!(error.exit(), Exit::REFUSED, "{error:?}");
    }
}
