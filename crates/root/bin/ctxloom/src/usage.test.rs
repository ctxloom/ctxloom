//! Usage: an unknown verb is an error that suggests and lists; `-h` works at
//! every depth; there is no `help` command (`config.feature`,
//! `group_node.go`).

use super::run;

/// The subcommands of `ctxloom test`, which the unknown-verb error lists.
const TEST_VERBS: [&str; 7] = [
    "refuse",
    "findings",
    "sample",
    "diagnostics",
    "session-id",
    "run-id",
    "open-store",
];

/// An unknown verb fails with the usage exit code on stdout, suggesting a near verb and listing the subcommands.
#[test]
fn test_an_unknown_verb_fails_with_did_you_mean_and_lists_the_subcommands() {
    let ran = run(&["frobnicate"]);
    assert_eq!(ran.code, 48, "{}", ran.said());
    assert_eq!(ran.stderr, "");
    assert!(ran.said_words().contains("Did you mean"), "{}", ran.said());
    assert!(ran.said_words().contains("version"), "{}", ran.said());
}

/// An unknown verb is still a usage error when `--help` or `-h` follows it.
#[test]
fn test_an_unknown_verb_is_an_error_even_with_help() {
    for args in [&["frobnicate", "--help"][..], &["frobnicate", "-h"]] {
        let ran = run(args);
        assert_eq!(ran.code, 48, "{args:?}: {}", ran.said());
        assert_eq!(ran.stderr, "", "{args:?}");
        assert!(
            ran.said_words().contains("Did you mean"),
            "{args:?}: {}",
            ran.said()
        );
    }
}

/// An unknown verb under a namespace suggests a near verb and lists that namespace's verbs.
#[test]
fn test_an_unknown_verb_below_a_namespace_lists_that_namespace_s_verbs() {
    let ran = run(&["test", "sampel"]);
    assert_eq!(ran.code, 48, "{}", ran.said());
    assert!(ran.said_words().contains("Did you mean"), "{}", ran.said());
    for verb in TEST_VERBS {
        assert!(ran.said_words().contains(verb), "{verb}: {}", ran.said());
    }
}

/// `-h` prints usage for the command it follows, at the top and at every depth, exiting 0.
#[test]
fn test_h_works_at_depth() {
    for (args, usage) in [
        (&["-h"][..], "ctxloom"),
        (&["version", "-h"], "ctxloom version"),
        (&["test", "-h"], "ctxloom test"),
        (&["test", "sample", "-h"], "ctxloom test sample"),
    ] {
        let ran = run(args);
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.said());
        assert!(ran.stdout.contains("Usage:"), "{args:?}: {}", ran.said());
        assert!(ran.stdout.contains(usage), "{args:?}: {}", ran.said());
        assert_eq!(ran.stderr, "", "{args:?}");
    }
}

/// There is no `help` command at any depth, and the top-level listing names none.
#[test]
fn test_there_is_no_help_command() {
    for args in [&["help"][..], &["test", "help"], &["help", "version"]] {
        let ran = run(args);
        assert_eq!(ran.code, 48, "{args:?}: {}", ran.said());
        assert_eq!(ran.stderr, "", "{args:?}");
    }
    // Nor is one listed: no line of the commands starts with the word.
    let listing = run(&["-h"]);
    assert_eq!(listing.code, 0, "{}", listing.said());
    let listed = listing
        .stdout
        .lines()
        .any(|line| line.split_whitespace().next() == Some("help"));
    assert!(!listed, "{}", listing.stdout);
}

/// `--help` prints usage at noun, verb and nested depth, hidden verbs such as `daemon resolve` included.
#[test]
fn test_help_long_form_works_at_noun_verb_and_nested_depth_hidden_verbs_included() {
    for (args, usage) in [
        (&["--help"][..], "ctxloom"),
        (&["session", "--help"], "ctxloom session"),
        (&["session", "send", "--help"], "ctxloom session send"),
        (&["daemon", "--help"], "ctxloom daemon"),
        // `daemon resolve` is hidden.
        (&["daemon", "resolve", "--help"], "ctxloom daemon resolve"),
        (&["session", "answer", "--help"], "ctxloom session answer"),
        (&["test", "sample", "--help"], "ctxloom test sample"),
    ] {
        let ran = run(args);
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.said());
        assert!(ran.stdout.contains("Usage:"), "{args:?}: {}", ran.said());
        assert!(ran.stdout.contains(usage), "{args:?}: {}", ran.said());
        assert_eq!(ran.stderr, "", "{args:?}");
    }
}

/// UX ruling 6: `ctxloom daemon status|stop [DURATION]` replaces `shutdown`.
/// There is no `shutdown` command; the top-level help lists `daemon`, whose
/// own help lists `status` and `stop` and none of the plumbing (`serve`,
/// `ensure`, `resolve`), which stays callable.
#[test]
fn test_shutdown_is_not_a_command_and_daemon_shows_only_status_and_stop() {
    let gone = run(&["shutdown"]);
    assert_eq!(gone.code, 48, "{}", gone.said());
    assert!(
        gone.said_words().contains("unrecognized") || gone.said_words().contains("Did you mean")
    );
    let top = run(&["--help"]);
    assert_eq!(top.code, 0, "{}", top.said());
    let verbs = |text: &str| -> Vec<String> {
        text.lines()
            .filter_map(|line| line.split_whitespace().next().map(str::to_string))
            .collect()
    };
    let listed = verbs(&top.stdout);
    assert!(
        !listed.iter().any(|word| word == "shutdown"),
        "{}",
        top.said()
    );
    assert!(listed.iter().any(|word| word == "daemon"), "{}", top.said());
    let daemon = run(&["daemon", "--help"]);
    assert_eq!(daemon.code, 0, "{}", daemon.said());
    let listed = verbs(&daemon.stdout);
    for shown in ["status", "stop"] {
        assert!(
            listed.iter().any(|word| word == shown),
            "{shown}: {}",
            daemon.said()
        );
    }
    for hidden in ["serve", "ensure", "resolve"] {
        assert!(
            !listed.iter().any(|word| word == hidden),
            "{hidden}: {}",
            daemon.said()
        );
    }
    assert_eq!(run(&["daemon", "resolve", "--help"]).code, 0);
}

/// The watching verb is `deck`; its old name `top` was removed with no alias.
#[test]
fn test_deck_is_a_command_and_top_is_an_unknown_verb() {
    let deck = run(&["deck", "--help"]);
    assert_eq!(deck.code, 0, "{}", deck.said());
    assert!(deck.stdout.contains("ctxloom deck"), "{}", deck.said());
    let gone = run(&["top"]);
    assert_eq!(gone.code, 48, "{}", gone.said());
    assert!(
        gone.said_words().contains("unrecognized") || gone.said_words().contains("Did you mean"),
        "{}",
        gone.said()
    );
    let help = run(&["--help"]);
    let verbs: Vec<String> = help
        .stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .collect();
    assert!(verbs.contains(&"deck".to_string()), "{}", help.said());
    assert!(!verbs.contains(&"top".to_string()), "{}", help.said());
}
