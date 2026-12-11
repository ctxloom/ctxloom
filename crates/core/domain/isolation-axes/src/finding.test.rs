//! The diagnostics: each says its code and args, and its message uses exactly them.

use super::{diagnostic_samples, EN_US};
use exit_code::Exit;

/// Each diagnostic displays its code and args rather than English, and its catalog
/// message uses exactly those args.
#[test]
fn every_sample_displays_its_code_and_its_message_uses_exactly_its_args() {
    let catalogs: Vec<&str> = vec![EN_US.1];
    let samples = diagnostic_samples();
    assert!(!samples.is_empty());
    for sample in samples {
        let shown = format!("{sample}");
        assert!(shown.starts_with(sample.code()), "{shown}");
        let names: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        assert_eq!(shown.contains('='), !names.is_empty(), "{shown}");
        let line = catalogs
            .iter()
            .flat_map(|c| c.lines())
            .find(|l| l.starts_with(&format!("{} =", sample.code())))
            .unwrap_or_else(|| panic!("{} has no message", sample.code()));
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|r| {
                r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut names = names;
        names.sort_unstable();
        assert_eq!(names, used, "{}", sample.code());
    }
}

/// Every finding code is prefixed with the crate name and every finding exits with the
/// fatal-findings code.
#[test]
fn every_finding_exits_fatal_findings() {
    for sample in diagnostic_samples() {
        assert!(
            sample.code().starts_with("isolation-axes-"),
            "{}",
            sample.code()
        );
    }
    for finding in [
        super::Finding::NoRuntime {
            demanded: super::Ownership::Rootless,
        },
        super::Finding::ImageUnavailable {
            demanded: super::Ownership::Rootful,
        },
    ] {
        assert_eq!(finding.exit(), Exit::FATAL_FINDINGS);
    }
}

/// A finding's args carry the demanded and offered runtimes in their own words for the
/// catalog message.
#[test]
fn the_args_name_the_runtimes_in_their_own_words() {
    use super::{Finding, Ownership};
    use coded_diagnostic::Diagnostic;
    let arg = |finding: &Finding| -> Vec<(String, String)> {
        finding
            .args()
            .into_iter()
            .map(|(n, a)| (n.to_string(), format!("{a:?}")))
            .collect()
    };
    let none = arg(&Finding::NoRuntime {
        demanded: Ownership::Rootless,
    });
    assert!(none[0].1.contains("container-rootless"), "{none:?}");
    let image = arg(&Finding::ImageUnavailable {
        demanded: Ownership::Rootful,
    });
    assert!(image[0].1.contains("container-rootful"), "{image:?}");
    let mismatch = arg(&Finding::OwnershipMismatch {
        demanded: Ownership::Rootless,
        offered: vec![Ownership::Rootful, Ownership::Rootless],
    });
    assert!(
        mismatch[1]
            .1
            .contains("container-rootful, container-rootless"),
        "{mismatch:?}"
    );
}

/// An unknown axis word is a diagnostic of its own that names the axis and carries the
/// word it was given.
#[test]
fn an_unknown_word_says_which_axis_and_the_value() {
    use super::Unknown;
    use coded_diagnostic::Diagnostic;
    let runtime = Unknown::Runtime {
        value: "rkt".to_string(),
    };
    assert_eq!(runtime.code(), "isolation-axes-runtime-unknown");
    assert!(format!("{:?}", runtime.args()[0].1).contains("rkt"));
    let workspace = Unknown::Workspace {
        value: "clone".to_string(),
    };
    assert_eq!(workspace.code(), "isolation-axes-workspace-unknown");
    assert_eq!(runtime.args()[0].0, "value");
    assert_eq!(workspace.args()[0].0, "value");
}

/// The no-runtime remedy names no particular engine and points the user at the
/// container doctor check.
#[test]
fn the_no_runtime_remedy_names_no_engine_and_points_at_the_container_check() {
    let line = EN_US
        .1
        .lines()
        .find(|l| l.starts_with("isolation-axes-no-runtime-fix ="))
        .expect("the remedy has a message");
    let lower = line.to_lowercase();
    assert!(
        !lower.contains("docker") && !lower.contains("podman"),
        "{line}"
    );
    assert!(line.contains("ctxloom doctor --check container"), "{line}");
}
