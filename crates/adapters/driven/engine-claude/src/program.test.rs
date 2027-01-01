use super::*;

/// The program is named as a role names it.
#[test]
fn test_the_program_is_named_as_a_role_names_it() {
    assert_eq!(ClaudeCode.name(), "claude-code");
    assert_eq!(ClaudeCode.command(), "claude");
}

/// A hook that says nothing of the agent is heard as nothing.
#[test]
fn test_a_hook_that_says_nothing_of_the_agent_is_heard_as_nothing() {
    let heard = ClaudeCode.hear("Stop", "not json", &|_| Vec::new());
    assert!(heard.seen.is_none());
    assert!(!heard.context_lost);
}

/// The image is the layer of the shared engine and the command that tries the version.
#[test]
fn test_the_image_is_the_layer_of_the_shared_engine_and_the_command_that_tries_the_version() {
    let image = ClaudeCode.image();
    assert_eq!(image.name, "claude-code");
    assert_eq!(image.layer, crate::CONTAINERFILE);
    assert_eq!(image.version_command, ["claude", "--version"]);
}

/// A compaction is told when it is done, and not when it is about to begin (that one can still be stopped); the hooks that take a
/// guidance text are claudes own, and a hook in the middle of a turn takes only what a compaction took.
#[test]
fn test_the_events_that_mark_a_compaction_and_those_that_take_guidance_are_claudes_own() {
    use engine_ports::GuidanceHook;
    let at = |mid_turn| {
        Some(GuidanceHook {
            mid_turn,
            room: 10_000,
        })
    };
    for (event, compacted, guidance) in [
        ("PreCompact", false, None),
        ("PostCompact", true, None),
        ("UserPromptSubmit", false, at(false)),
        ("PostToolUse", false, at(true)),
        ("SessionStart", false, None),
        ("Stop", false, None),
    ] {
        let heard = ClaudeCode.hear(event, "{}", &|_| Vec::new());
        assert_eq!(
            (heard.compacted, heard.guidance),
            (compacted, guidance),
            "{event}"
        );
    }
}

/// The variable that holds the person's plan login is the one that `claude setup-token` makes, and it is among the credentials that a
/// child is handed.
#[test]
fn the_plan_token_is_the_variable_that_claude_setup_token_is_set_in() {
    assert_eq!(ClaudeCode.plan_token(), "CLAUDE_CODE_OAUTH_TOKEN");
    assert!(ClaudeCode
        .credential_names()
        .contains(&ClaudeCode.plan_token()));
}
