//! Every error and notice names itself, shows its args, and reads in English.

use coded_diagnostic::{Arg, Diagnostic};

use super::{diagnostic_samples, version_args, AppError, Notice, EN_US};

presentation::english_for!(&[EN_US.1]);

fn english(d: &dyn Diagnostic) -> String {
    d.english()
}

/// plan §2 (14.37): a diagnostic's code is crate-prefixed, its message is in
/// the catalog (not the bare key), and every sample is a distinct variant.
#[test]
fn test_every_sample_has_a_prefixed_code_and_an_english_message() {
    let samples = diagnostic_samples();
    assert!(samples.len() >= 40, "{} samples", samples.len());
    let mut codes = Vec::new();
    for sample in &samples {
        let code = sample.code().to_string();
        let own = code.starts_with("library-application-");
        let nested = code.starts_with("library-") || code.starts_with("ctxloom-");
        assert!(own || nested, "{code}");
        let said = english(sample.as_ref());
        assert!(!said.is_empty() && said != code, "{code}: {said}");
        codes.push(code);
    }
    let mut own: Vec<&String> = codes
        .iter()
        .filter(|c| c.starts_with("library-application-"))
        .collect();
    let total = own.len();
    own.sort();
    own.dedup();
    assert_eq!(own.len(), total, "a code is used twice");
}

/// config_version_refusal_test.go (owner override, D15): the three refusals
/// carry the path and the numbers, in their display and their English.
#[test]
fn test_the_generation_refusals_show_their_path_and_numbers() {
    let newer = AppError::ConfigNewer {
        path: "/p/c.yaml".to_string(),
        found: 9,
        current: 8,
    };
    assert_eq!(newer.code(), "library-application-config-newer");
    assert_eq!(
        newer.to_string(),
        "library-application-config-newer path=/p/c.yaml found=9 current=8"
    );
    assert!(english(&newer).contains("schema_version 9"));
    let older = AppError::ConfigOlder {
        path: "/p/c.yaml".to_string(),
        found: 6,
        oldest: 7,
    };
    assert_eq!(older.code(), "library-application-config-older");
    assert_eq!(
        older.to_string(),
        "library-application-config-older path=/p/c.yaml found=6 oldest=7"
    );
    let unreadable = AppError::ConfigVersionUnreadable {
        path: "/p/c.yaml".to_string(),
    };
    assert_eq!(
        unreadable.code(),
        "library-application-config-version-unreadable"
    );
    assert_eq!(
        unreadable.to_string(),
        "library-application-config-version-unreadable path=/p/c.yaml"
    );
    for error in [&newer, &older, &unreadable] {
        let names: Vec<&str> = version_args(error).iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            error.args().iter().map(|(n, _)| *n).collect::<Vec<_>>()
        );
        assert!(!names.is_empty());
    }
    assert!(version_args(&AppError::NoBundlesDir).is_empty());
    assert_eq!(
        version_args(&older)
            .into_iter()
            .map(|(_, a)| matches!(a, Arg::Uint(_) | Arg::Int(_)))
            .collect::<Vec<_>>(),
        [false, true, true]
    );
}

/// An error carries its args into its display and its English.
#[test]
fn test_an_app_error_shows_its_args() {
    let error = AppError::UnknownSection {
        section: "nonsense".to_string(),
        available: "a, b".to_string(),
    };
    assert_eq!(error.code(), "library-application-unknown-section");
    assert!(error
        .to_string()
        .starts_with("library-application-unknown-section "));
    assert!(error.to_string().contains("nonsense"));
    assert!(error.args().iter().any(|(n, _)| *n == "section"));
    assert!(english(&error).contains("nonsense"));
}

/// Each notice has its own code and shows its args in its display and English text.
#[test]
fn test_notices_name_themselves_and_show_their_args() {
    let finding = Notice::Finding {
        text: "a thing".to_string(),
        remedy: "do a thing".to_string(),
    };
    assert_eq!(finding.code(), "library-application-notice-finding");
    assert_eq!(
        finding.to_string(),
        "library-application-notice-finding text=\"a thing\" remedy=\"do a thing\""
    );
    let keyless = Notice::ConfigKeyless {
        path: "/p/c.yaml".to_string(),
    };
    assert_eq!(keyless.code(), "library-application-notice-config-keyless");
    assert_eq!(
        keyless.to_string(),
        "library-application-notice-config-keyless path=/p/c.yaml"
    );
    let root = Notice::RootIgnored {
        root: "/nowhere".to_string(),
    };
    assert_eq!(root.code(), "library-application-notice-root-ignored");
    assert_eq!(
        root.to_string(),
        "library-application-notice-root-ignored root=/nowhere"
    );
    assert!(english(&root).contains("/nowhere"));
    assert!(english(&finding).contains("a thing"));
}

/// virtuous-word: the notices and refusals of the companion slice are in the
/// samples the catalog test walks.
#[test]
fn the_companion_diagnostics_have_samples() {
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    for want in [
        "companion-not-on-path",
        "loadout-probe-failed",
        "loadout-unparseable",
        "write-companion-program-missing",
    ] {
        assert!(
            codes.iter().any(|c| c.ends_with(want)),
            "no sample for {want}: {codes:?}"
        );
    }
}

/// The refusals of the application itself are among the samples (not only the
/// write side's, the versions' and the notices').
#[test]
fn the_applications_own_refusals_have_samples() {
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert!(
        codes
            .iter()
            .any(|c| c == "library-application-config-unparsable"),
        "{codes:?}"
    );
}

/// Ruling 152: an adapter's error broke (32); a refusal of the read model or a
/// write, and every other error but the plan's fatal findings, declines (48);
/// the plan's fatal findings are 21. A write whose ports were not wired broke.
#[test]
fn test_an_error_is_failed_declined_or_fatal_by_its_kind() {
    use exit_code::{Exit, ExitClass};
    let broke = AppError::Cause(Box::new(AppError::NoBundlesDir));
    assert_eq!(broke.exit(), Exit::FAILED);
    assert_eq!(
        AppError::cause(AppError::NoBundlesDir).exit(),
        Exit::REFUSED
    );
    assert_eq!(AppError::NoBundlesDir.exit(), Exit::REFUSED);
    assert_eq!(AppError::LaunchNoAgents.exit(), Exit::REFUSED);
    assert_eq!(AppError::aborted(&[]).exit(), Exit::FATAL_FINDINGS);
    let unwired: AppError = crate::write::WriteError::NotWired {}.into();
    assert_eq!(unwired.exit(), Exit::FAILED);
    let taken: AppError = crate::write::WriteError::AgentExists {
        name: "a".to_string(),
    }
    .into();
    assert_eq!(taken.exit(), Exit::REFUSED);
    assert_eq!(taken.code(), "library-application-write-agent-exists");
}

/// The notice names the key that said `host`: the engine block's words are
/// the owner's approved sentence exactly; an agent's name its own key.
#[test]
fn test_the_host_notice_names_the_key_that_said_it() {
    let engine = Notice::SessionHomeHost {
        engine: "claude-code".to_string(),
        place: "engines.claude-code".to_string(),
    };
    assert_eq!(
        english(&engine),
        "claude-code runs in your own home (engines.claude-code.session_home: host): it reads and changes your own memory, MCP servers and history, and a session home is a relocation, not confinement"
    );
    let agent = Notice::SessionHomeHost {
        engine: "claude-code".to_string(),
        place: "agents.dev".to_string(),
    };
    assert_eq!(
        english(&agent),
        "claude-code runs in your own home (agents.dev.session_home: host): it reads and changes your own memory, MCP servers and history, and a session home is a relocation, not confinement"
    );
    assert_eq!(agent.code(), "library-application-notice-session-home-host");
    // its fix names the same place
    assert!(EN_US.1.contains(
        "library-application-notice-session-home-host-fix = to give each run a session home of its own, remove session_home: host from { $place } in your home config"
    ));
}

/// The config version refusals are among the samples.
#[test]
fn the_config_version_refusals_have_samples() {
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    for want in [
        "library-application-config-newer",
        "library-application-config-older",
        "library-application-config-version-unreadable",
    ] {
        assert!(
            codes.iter().any(|c| c == want),
            "no sample for {want}: {codes:?}"
        );
    }
}

fn stale(reference: &str) -> Notice {
    Notice::StaleDistilled {
        kind: "fragment".to_string(),
        reference: reference.to_string(),
    }
}

fn codes(notices: &[Notice]) -> Vec<String> {
    notices.iter().map(|n| n.code().to_string()).collect()
}

/// Ruling 5 (2026-12-03): a command other than `doctor` says its library's
/// stale distilled forms in one line, a count, never a line each. The other
/// notices are said as they were, in order, ahead of the count.
#[test]
fn test_collapse_stale_turns_every_stale_distilled_notice_into_one_count() {
    let said = Notice::collapse_stale(vec![
        stale("demo#fragments/a"),
        Notice::AgentNotDefinedYet {
            agent: "something else".to_string(),
        },
        stale("demo#fragments/b"),
        stale("demo#fragments/c"),
    ]);
    assert_eq!(
        codes(&said),
        [
            Notice::AgentNotDefinedYet {
                agent: "".to_string(),
            }
            .code(),
            "library-application-stale-distilled-count"
        ]
    );
    let count = format!("{:?}", said[1].args());
    assert!(count.contains('3'), "the count says how many: {count}");
}

/// Notices holding no stale-distilled notice pass through collapsing unchanged and in order.
#[test]
fn test_collapse_stale_leaves_notices_with_none_stale_as_they_were() {
    let said = Notice::collapse_stale(vec![
        Notice::AgentNotDefinedYet {
            agent: "one".to_string(),
        },
        Notice::AgentNotDefinedYet {
            agent: "two".to_string(),
        },
    ]);
    assert_eq!(
        codes(&said),
        [
            Notice::AgentNotDefinedYet {
                agent: "".to_string(),
            }
            .code(),
            Notice::AgentNotDefinedYet {
                agent: "".to_string(),
            }
            .code()
        ]
    );
    assert!(Notice::collapse_stale(Vec::new()).is_empty());
}

/// A hint says the companion's name and its install command, and what the
/// companion is: a line of its own for each companion init knows of, not the
/// line a companion init has never heard of gets.
#[test]
fn test_a_missing_companion_hint_names_it_says_what_it_is_and_how_to_install_it() {
    let said_of = |name: &str, install: &str| {
        let said = english(&Notice::CompanionNotInstalled {
            name: name.to_string(),
            install: install.to_string(),
        });
        assert!(said.contains(name) && said.contains(install), "{said}");
        assert!(!said.contains('\n'), "one line: {said}");
        said.replace(name, "").replace(install, "")
    };
    let stranger = said_of("zzz-unknown", "unknown install");
    let mut whats = vec![stranger];
    for known in library::companion::known(true) {
        let what = said_of(known.name, known.install);
        assert!(!whats.contains(&what), "{}: {what}", known.name);
        whats.push(what);
    }
}

/// The lead-in line of the companion hints is its own one-line notice, worded as optional and coded apart from a hint.
#[test]
fn test_the_lead_in_to_the_hints_is_a_notice_of_its_own() {
    let lead = english(&Notice::CompanionHintsIntro);
    assert!(lead.to_lowercase().contains("optional"), "{lead}");
    assert!(!lead.contains('\n'), "{lead}");
    assert_ne!(
        Notice::CompanionHintsIntro.code(),
        Notice::CompanionNotInstalled {
            name: String::new(),
            install: String::new()
        }
        .code()
    );
}
