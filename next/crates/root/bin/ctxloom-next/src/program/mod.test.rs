use super::*;

#[test]
fn test_the_program_that_a_role_names_is_the_one_that_is_chosen() {
    assert_eq!(named("claude-code").unwrap().name(), chosen().name());
}

#[test]
fn test_a_program_this_one_has_no_adapter_for_is_not_chosen() {
    assert!(named("opencode").is_none());
}

#[test]
fn test_a_hook_that_says_nothing_of_the_agent_is_heard_as_nothing() {
    let heard = chosen().hear("Stop", "not json", &|_| Vec::new());
    assert!(heard.seen.is_none());
    assert!(!heard.context_lost);
}
