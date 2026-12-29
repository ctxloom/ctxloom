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

/// The guidance that a conversation began with is read from its file, which is the agent's: a link is not followed.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test makes the file and the link that an agent could make, with the standard library"
)]
fn test_the_guidance_of_a_conversation_is_read_from_a_plain_file_and_not_through_a_link() {
    let dir = test_dir::TestDir::new("program-guidance-link");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap());
    let (home, folder, session) = (dir.path().join("home"), "/work/tree", "abc-123");
    let file = engine_claude::transcript_file(&home, folder, session).unwrap();
    let snapshot = r#"{"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["guidance"]}}"#;
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, snapshot).unwrap();
    assert_eq!(
        chosen().system_prompt_of(&*fs, &home, folder, session),
        Some("guidance".to_owned())
    );

    let other = dir.path().join("other");
    std::fs::write(&other, snapshot).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&other, &file).unwrap();
    assert_eq!(
        chosen().system_prompt_of(&*fs, &home, folder, session),
        None
    );
}
