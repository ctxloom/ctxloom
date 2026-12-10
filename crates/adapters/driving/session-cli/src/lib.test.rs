//! The `session` noun as mounted.

use super::*;
use clap::FromArgMatches;

/// The `session` noun is listed in help with its about text and examples, and a bare `session` parses with no verb so it can default to a listing.
#[test]
fn test_the_session_noun_is_listed_and_its_bare_form_takes_no_verb() {
    let noun = noun();
    assert_eq!(noun.get_name(), "session");
    assert!(!noun.is_hide_set());
    assert!(noun.get_subcommands().any(|v| v.get_name() == "list"));
    assert!(noun
        .get_about()
        .is_some_and(|about| about.to_string().contains("recorded sessions")));
    assert!(noun
        .get_after_help()
        .is_some_and(|text| text.to_string().contains("ctxloom session list")));
    let matches = noun.get_matches_from(["session"]);
    assert!(Session::from_arg_matches(&matches).is_ok_and(|s| s.verb.is_none()));
}

// The harp form (owner ruling, 2026-12-04): a positional harp only where it is the verb's sole
// required argument; a `--session <harp>` flag where it is optional or shares the command with
// another positional.
fn parses(args: &[&str]) -> bool {
    noun()
        .try_get_matches_from(["session"].into_iter().chain(args.iter().copied()))
        .is_ok()
}

/// A harp stays a positional where it is the verb's only required argument.
#[test]
fn test_a_harp_that_is_a_verbs_sole_required_argument_stays_positional() {
    for line in [
        &["show", "amber-swift-owl"][..],
        &["title", "amber-swift-owl", "a title"],
        &["title", "amber-swift-owl"],
        &["keep", "amber-swift-owl"],
        &["clear", "amber-swift-owl"],
        &["close", "amber-swift-owl"],
        &["stop", "amber-swift-owl"],
        &["restart", "amber-swift-owl"],
        &["transcript", "show", "amber-swift-owl"],
        &[
            "launch",
            "amber-swift-owl",
            "do it",
            "--runtime",
            "host",
            "--workspace",
            "none",
        ],
    ] {
        assert!(parses(line), "{line:?} must parse");
    }
}

/// `send` takes its session as `--session` because it already has two positionals, and refuses a positional harp.
#[test]
fn test_send_names_its_session_by_flag_beside_its_two_positionals() {
    assert!(
        parses(&["send", "--session", "amber-swift-owl", "wake", "hello"]),
        "the flag form must parse"
    );
    assert!(
        !parses(&["send", "amber-swift-owl", "wake", "hello"]),
        "a positional harp must be refused"
    );
}

/// Where the harp is optional, as in `transcript list` and `worktrees list`, it is a `--session` flag and a positional harp is refused.
#[test]
fn test_an_optional_harp_is_a_session_flag_in_transcript_list_and_worktrees_list() {
    assert!(parses(&[
        "transcript",
        "list",
        "--session",
        "amber-swift-owl"
    ]));
    assert!(!parses(&["transcript", "list", "amber-swift-owl"]));
    assert!(parses(&[
        "worktrees",
        "list",
        "--session",
        "amber-swift-owl"
    ]));
    assert!(!parses(&["worktrees", "list", "amber-swift-owl"]));
}
