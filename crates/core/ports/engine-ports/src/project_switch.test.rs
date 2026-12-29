use super::*;

/// The switch goes before every argument of the command, the prompt that ends it included.
#[test]
fn test_the_switch_goes_before_every_other_argument() {
    let switch = ProjectSwitch {
        args: vec!["--only".into(), "user".into()],
        leaves_out: vec![".mcp.json".into()],
    };
    let mut command = TurnCommand::new("claude");
    command.args = vec!["--settings".into(), "s.json".into(), "the prompt".into()];
    switch.apply(&mut command);
    assert_eq!(
        command.args,
        ["--only", "user", "--settings", "s.json", "the prompt"]
    );
}
