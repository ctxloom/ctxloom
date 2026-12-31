use super::*;

#[test]
fn test_the_program_is_named_as_a_role_names_it() {
    assert_eq!(ClaudeCode.name(), "claude-code");
    assert_eq!(ClaudeCode.command(), "claude");
}

#[test]
fn test_a_hook_that_says_nothing_of_the_agent_is_heard_as_nothing() {
    let heard = ClaudeCode.hear("Stop", "not json", &|_| Vec::new());
    assert!(heard.seen.is_none());
    assert!(!heard.context_lost);
}

#[test]
fn test_the_image_is_the_layer_of_the_shared_engine_and_the_command_that_tries_the_version() {
    let image = ClaudeCode.image();
    assert_eq!(image.name, "claude-code");
    assert_eq!(image.layer, engine_claude::CONTAINERFILE);
    assert_eq!(image.version_command, ["claude", "--version"]);
}
