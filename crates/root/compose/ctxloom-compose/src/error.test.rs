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

/// An error displays as its code and arguments so an uncatalogued one still says something.
#[test]
fn an_error_displays_as_its_code_and_arguments_not_as_nothing() {
    let shown = LibError::NoHome {
        variable: "HOME".to_string(),
    }
    .to_string();
    assert!(shown.contains("ctxloom-compose-no-home"), "{shown}");
    assert!(shown.contains("HOME"), "{shown}");
}

/// Each error exposes the named arguments its message renders, and every sample carries at least one.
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

/// The diagnostic samples list the same codes whether or not test support is built, since a cargo feature adds code and never a variant.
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
            "ctxloom-compose-real-home-in-test",
            "ctxloom-compose-temp-root-on-real-store",
            "ctxloom-compose-test-ended",
            "ctxloom-compose-bare-root",
            "ctxloom-compose-bad-session",
            "ctxloom-compose-output",
            "ctxloom-compose-no-runtime",
            "ctxloom-compose-daemon-other-home",
            "ctxloom-compose-daemon-newer",
            "ctxloom-compose-project-root-needed",
            "ctxloom-compose-project-not-made",
            "ctxloom-compose-project-unnamed",
            "ctxloom-compose-daemon-instance-held",
            "ctxloom-compose-library-migrate",
            "ctxloom-compose-daemon-config-unreadable",
            "ctxloom-compose-container-guest-unusable",
            "ctxloom-compose-container-daemon-unreachable",
            "ctxloom-compose-child-daemon-unreachable",
            "ctxloom-compose-child-daemon-start-refused",
            "ctxloom-compose-daemon-wait-expired",
            "ctxloom-compose-daemon-gave-up",
            "ctxloom-compose-daemon-wait-invalid",
            "ctxloom-compose-checkout",
            "ctxloom-compose-scan",
            "ctxloom-compose-devcontainer-ambiguous",
            "ctxloom-compose-devcontainer-unreadable",
            "ctxloom-compose-hook-input-too-large",
            "ctxloom-compose-held-set-aside",
            "ctxloom-compose-held-set-aside",
            "ctxloom-compose-held-queued",
            "ctxloom-compose-held-draining",
            "ctxloom-compose-held-clear",
            "ctxloom-compose-daemon-waiting",
        ]
    );
}

/// A dry run's names in a project nothing has named are a decline (48) naming the root; other wiring errors failed (32).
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

/// A run in a named root with no `.ctxloom` is a decline (48) naming the root.
#[test]
fn a_run_in_a_root_with_no_project_is_a_decline_naming_its_root() {
    use cli_support::{Exit, ExitClass};
    let unmade = LibError::ProjectNotMade {
        root: "/work/app".to_string(),
    };
    assert_eq!(unmade.exit(), Exit::REFUSED);
    assert!(text(unmade.args()).contains("/work/app"));
}

/// An ambiguous devcontainer is a decline (48) since a retry changes nothing; an unreadable one is a failure (32).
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

/// Giving up on the daemon is a failure (32), not a decline, since a retry may find it; it names the phase last seen and the time given.
#[test]
fn giving_up_on_the_daemon_is_a_failure_that_names_the_phase_and_the_time_given() {
    use cli_support::{Exit, ExitClass};
    for phase in ["not-started", "warming", "stalled"] {
        let expired = LibError::DaemonWaitExpired {
            phase: phase.to_string(),
            seconds: 300,
        };
        assert_eq!(expired.exit(), Exit::FAILED);
        let args = text(expired.args());
        assert!(args.contains(phase) && args.contains("300"), "{args}");
    }
}

/// A home config the daemon cannot read is a failure (32), never the exit a spawner reads as "wait for the lock holder", so the client stops waiting and the log names the config.
#[test]
fn an_unreadable_home_config_is_a_failure_no_spawner_waits_on() {
    use cli_support::{Exit, ExitClass};
    let unreadable = LibError::DaemonConfigUnreadable {
        path: "/home/u/.ctxloom/config.yaml".to_string(),
        cause: coded_diagnostic::Report::new("library-application-config-unparsable"),
    };
    assert_eq!(unreadable.exit(), Exit::FAILED);
    assert!(!crate::daemon::spawn_waits_on(Some(i32::from(
        unreadable.exit().code(false)
    ))));
    let args = text(unreadable.args());
    assert!(
        args.contains("/home/u/.ctxloom/config.yaml") && args.contains("cause"),
        "{args}"
    );
}
