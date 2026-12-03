//! A wiring error's text and arguments: what the catalog renders it from.

use std::fmt::Write as _;

use coded_diagnostic::{Arg, Diagnostic};

use super::LibError;

fn text(args: Vec<(&str, Arg)>) -> String {
    let mut text = String::new();
    for (name, arg) in args {
        let _ = write!(text, "{name}={arg:?};");
    }
    text
}

#[test]
fn an_error_displays_as_its_code_and_arguments_not_as_nothing() {
    let shown = LibError::NoHome {
        variable: "HOME".to_string(),
    }
    .to_string();
    assert!(shown.contains("ctxloom-compose-no-home"), "{shown}");
    assert!(shown.contains("HOME"), "{shown}");
}

#[test]
fn each_error_carries_the_arguments_its_message_names() {
    let no_home = LibError::NoHome {
        variable: "HOME".to_string(),
    };
    assert!(text(no_home.args()).contains("variable"));
    assert!(text(no_home.args()).contains("HOME"));
    let bad = LibError::BadSession {
        session: "jolly".to_string(),
        detail: "why".to_string(),
    };
    let args = text(bad.args());
    assert!(args.contains("session") && args.contains("jolly"), "{args}");
    assert!(
        args.contains("ext_err_txt") && args.contains("why"),
        "{args}"
    );
    let runtime = LibError::NoRuntime {
        detail: "no threads".to_string(),
    };
    let args = text(runtime.args());
    assert!(
        args.contains("ext_err_txt") && args.contains("no threads"),
        "{args}"
    );
    for sample in super::diagnostic_samples() {
        assert!(
            !sample.args().is_empty(),
            "{} carries its arguments",
            sample.code()
        );
    }
}

#[test]
fn the_samples_are_the_same_whether_or_not_test_support_is_built() {
    // A cargo feature is additive: it adds code, never a variant. The test
    // commands' own errors are `TestError`s, not `LibError`s.
    let codes: Vec<String> = super::diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "ctxloom-compose-no-home",
            "ctxloom-compose-bad-session",
            "ctxloom-compose-output",
            "ctxloom-compose-no-runtime",
            "ctxloom-compose-daemon-other-home",
            "ctxloom-compose-project-root-needed",
            "ctxloom-compose-project-unnamed",
            "ctxloom-compose-daemon-instance-held",
            "ctxloom-compose-daemon-hung",
            "ctxloom-compose-checkout",
            "ctxloom-compose-scan",
            "ctxloom-compose-devcontainer-ambiguous",
            "ctxloom-compose-devcontainer-unreadable",
            "ctxloom-compose-hook-input-too-large",
            "ctxloom-compose-held-set-aside",
        ]
    );
}

// Owner ruling 2026-11-14: a dry run's names in a project nothing has named
// are a decline (48), naming the root; every other wiring error failed (32).
#[test]
fn a_dry_runs_names_in_an_unnamed_project_are_a_decline_naming_its_root() {
    use cli_support::{Exit, ExitClass};
    let unnamed = LibError::ProjectUnnamed {
        root: "/work/app".to_string(),
    };
    assert_eq!(unnamed.exit(), Exit::REFUSED);
    assert!(text(unnamed.args()).contains("/work/app"));
    let other = LibError::NoRuntime {
        detail: "why".to_string(),
    };
    assert_eq!(other.exit(), Exit::FAILED);
}

// An ambiguous devcontainer is a decline (48): the project's state forbids
// choosing, and a retry changes nothing. One that cannot be read failed (32).
#[test]
fn an_ambiguous_devcontainer_is_a_decline_and_an_unreadable_one_a_failure() {
    use cli_support::{Exit, ExitClass};
    let ambiguous = LibError::DevcontainerAmbiguous {
        paths: "a, b".to_string(),
    };
    assert_eq!(ambiguous.exit(), Exit::REFUSED);
    let unreadable = LibError::DevcontainerUnreadable {
        path: "/p".to_string(),
        detail: "why".to_string(),
    };
    assert_eq!(unreadable.exit(), Exit::FAILED);
}
