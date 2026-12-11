use super::{said, Finding, Found};

fn not_loaded(reference: &str) -> Found {
    Found::BundleNotLoaded {
        reference: reference.to_string(),
    }
}

fn unresolved(reference: &str) -> Found {
    Found::BundleUnresolved {
        reference: reference.to_string(),
        why: "not installed".to_string(),
    }
}

/// A finding carries its cause's code and args plus the catalog's words and remedy, not a
/// string a call site wrote; a warning has no remedy.
#[test]
fn test_a_finding_is_its_cause_with_its_words_and_remedy() {
    let failed = Finding::fail("bundle", &not_loaded("kit"));
    assert_eq!(
        failed.cause.to_string(),
        "library-found-bundle-not-loaded reference=kit"
    );
    assert!(
        failed.text.starts_with("failed to load bundle \"kit\""),
        "{}",
        failed.text
    );
    assert_eq!(
        failed.remedy,
        "run `ctxloom deps pull` or fix the bundle ref, or pass --degraded"
    );
    assert_eq!(Finding::warn("bundle", &unresolved("kit")).remedy, "");
}

/// A warning about a subject a failing finding of the same kind already covers is
/// dropped, so one missing bundle is reported once; other subjects and kinds still show.
#[test]
fn test_a_warning_about_what_a_failure_is_about_is_not_said() {
    let failed = Finding::fail("bundle", &not_loaded("x")).about("x");
    let echo = Finding::warn("bundle", &unresolved("x")).about("x");
    let other = Finding::warn("bundle", &unresolved("y")).about("y");
    let plain = Finding::warn("bundle", &unresolved("z"));
    let elsewhere = Finding::warn("ref", &unresolved("x")).about("x");
    let findings = [
        echo,
        failed.clone(),
        other.clone(),
        plain.clone(),
        elsewhere.clone(),
    ];
    assert_eq!(said(&findings), [&failed, &other, &plain, &elsewhere]);
}

/// A warning with no failure about the same subject is reported.
#[test]
fn test_a_warning_alone_is_said() {
    let echo = Finding::warn("bundle", &unresolved("x")).about("x");
    assert_eq!(said(std::slice::from_ref(&echo)), [&echo]);
}
