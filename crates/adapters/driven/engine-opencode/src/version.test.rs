use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use run_ports::{Engine, Planned};

use super::{pinned_version, probe_version, version_notice};
use crate::{Opencode, OpencodeNotice, EN_US, PRESEED_LOCK};

fn named(code: &str, notice: Option<OpencodeNotice>) -> Vec<(String, String)> {
    let notice = notice.unwrap_or_else(|| panic!("no notice, wanted {code}"));
    assert_eq!(notice.code(), code);
    notice
        .args()
        .into_iter()
        .map(|(name, value)| (name.to_string(), format!("{value:?}")))
        .collect()
}

/// The pinned version is the one the preseeded lock names for the plugin package: one source, not a copy.
#[test]
fn test_the_pinned_version_is_read_from_the_preseed_lock() {
    let pinned = pinned_version();
    assert!(!pinned.is_empty());
    let named = format!("\"@opencode-ai/plugin\":\"{pinned}\"");
    assert!(PRESEED_LOCK.contains(named.as_str()), "{pinned}");
}

/// A binary that says the pinned version draws no notice.
#[test]
fn test_a_matching_version_says_nothing() {
    assert!(version_notice(Ok(pinned_version().to_string())).is_none());
}

/// A binary that says another version draws a warning naming the version pinned and the one found.
#[test]
fn test_a_mismatched_version_warns_with_pinned_and_found() {
    let args = named(
        "engine-opencode-version-mismatch",
        version_notice(Ok("1.0.0".to_string())),
    );
    let names: Vec<&str> = args.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["pinned", "found"], "{args:?}");
    assert!(args[0].1.contains(pinned_version().as_str()), "{args:?}");
    assert!(args[1].1.contains("1.0.0"), "{args:?}");
}

/// A version that cannot be read is its own warning, naming the version pinned and why it could not be read.
#[test]
fn test_an_unreadable_version_warns_on_its_own_code() {
    let args = named(
        "engine-opencode-version-unreadable",
        version_notice(Err("no such file".to_string())),
    );
    let names: Vec<&str> = args.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["pinned", "why"], "{args:?}");
    assert!(args[1].1.contains("no such file"), "{args:?}");
}

fn planned() -> Planned {
    Planned {
        agent: "dev".to_string(),
        model: "p/m".to_string(),
        ..Planned::default()
    }
}

/// An engine reading a mismatched version through its injected source says so at launch, and a matching one says nothing.
#[test]
fn test_advise_reports_the_injected_version() {
    let pinned = pinned_version().to_string();
    let mismatched = Opencode::new().reading_version(Arc::new(|_| Ok("0.0.1".to_string())));
    let said = mismatched.advise(&planned());
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].code(), "engine-opencode-version-mismatch");
    let matched = Opencode::new().reading_version(Arc::new(move |_| Ok(pinned.clone())));
    assert!(matched.advise(&planned()).is_empty());
    let unreadable = Opencode::new().reading_version(Arc::new(|_| Err("boom".to_string())));
    assert_eq!(
        unreadable.advise(&planned())[0].code(),
        "engine-opencode-version-unreadable"
    );
}

/// An engine given no version source checks nothing.
#[test]
fn test_advise_without_a_version_source_checks_nothing() {
    assert!(Opencode::new().advise(&planned()).is_empty());
}

/// Probing a program that is not there is an error, not a panic or a version.
#[test]
fn test_probing_a_missing_program_is_an_error() {
    let error = probe_version("/nonexistent/ctxloom-test-opencode").unwrap_err();
    assert!(
        error.contains("/nonexistent/ctxloom-test-opencode"),
        "{error}"
    );
}

/// Both version notices have a message and a fix line in the catalog.
#[test]
fn test_the_version_notices_have_messages() {
    let (_, catalog) = EN_US;
    for id in [
        "engine-opencode-version-mismatch",
        "engine-opencode-version-mismatch-fix",
        "engine-opencode-version-unreadable",
        "engine-opencode-version-unreadable-fix",
    ] {
        assert!(
            catalog.lines().any(|l| l.starts_with(&format!("{id} ="))),
            "{id}"
        );
    }
}

/// A configured command is what the version source is asked about, so the binary that will launch is the one judged; none configured asks with the empty command.
#[test]
fn test_advise_probes_the_configured_command() {
    use std::sync::Mutex;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let engine = Opencode::new().reading_version(Arc::new(move |command| {
        seen.lock().unwrap().push(command.to_string());
        Ok(pinned_version())
    }));
    let configured = Planned {
        command: "/opt/oc/opencode-x".to_string(),
        ..planned()
    };
    engine.advise(&configured);
    engine.advise(&planned());
    assert_eq!(*asked.lock().unwrap(), ["/opt/oc/opencode-x", ""]);
}
