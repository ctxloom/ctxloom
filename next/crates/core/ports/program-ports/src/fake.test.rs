use super::*;

#[test]
fn test_a_fake_program_has_the_name_a_test_gives_it() {
    let program = FakeProgram::named("fake");
    assert_eq!(program.name(), "fake");
    assert_eq!(program.image().name, "fake");
    assert_eq!(program.engine_calling("x").name(), "fake");
}

#[test]
fn test_a_fake_program_hears_nothing_and_holds_no_conversation() {
    let program = FakeProgram::named("fake");
    let heard = program.hear("Stop", "{}", &|_| Vec::new());
    assert!(heard.seen.is_none() && !heard.context_lost);
    assert!(program
        .conversation_file(Path::new("/h"), "/w", "c")
        .is_none());
    assert_eq!(program.mode(Some("{}")), Mode::Unset);
    assert!(!program.prompts_off(None));
}
