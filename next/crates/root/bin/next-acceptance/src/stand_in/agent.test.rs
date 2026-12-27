use super::written_env;

/// The record of a scenario names a login that was in the environment and never holds it; every other value is there.
#[test]
fn a_login_in_the_environment_is_named_and_not_written_down() {
    let vars = [
        ("CLAUDE_CODE_OAUTH_TOKEN", "a-real-login"),
        ("ANTHROPIC_API_KEY", "a-real-login"),
        ("my_password", "a-real-login"),
        ("OTHER_TOKEN", "test-made-up"),
        ("STAND_IN_PROGRAM", "developer"),
    ];
    let written = written_env(
        vars.map(|(name, value)| (name.into(), value.into()))
            .into_iter(),
    );
    assert_eq!(written["STAND_IN_PROGRAM"], "developer");
    assert_eq!(written["OTHER_TOKEN"], "test-made-up");
    assert!(written.contains_key("CLAUDE_CODE_OAUTH_TOKEN"));
    let text = serde_json::to_string(&written).unwrap();
    assert!(!text.contains("a-real-login"), "{text}");
}
