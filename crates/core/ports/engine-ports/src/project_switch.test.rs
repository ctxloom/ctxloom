use super::*;

/// The switch goes before every argument of the command, the prompt that ends it included.
#[test]
fn test_the_switch_goes_before_every_other_argument() {
    let switch = ProjectSwitch {
        args: vec!["--only".into(), "user".into()],
        leaves_out: vec![".mcp.json".into()],
        holds_checkouts: Vec::new(),
    };
    let mut command = TurnCommand::new("claude");
    command.args = vec!["--settings".into(), "s.json".into(), "the prompt".into()];
    switch.apply(&mut command);
    assert_eq!(
        command.args,
        ["--only", "user", "--settings", "s.json", "the prompt"]
    );
}

/// A program with a switch.
struct Switched(Option<ProjectSwitch>);

impl crate::Engine for Switched {
    fn name(&self) -> &str {
        "switched"
    }
    fn prepare(&self, _: &crate::PrepareRequest) -> Result<crate::Prepared, crate::EngineError> {
        unreachable!()
    }
    fn drive_turn(&self, _: &crate::TurnRequest) -> Result<TurnCommand, crate::EngineError> {
        unreachable!()
    }
    fn finish_turn(&self, _: &crate::TurnOutput) -> crate::TurnOutcome {
        unreachable!()
    }
    fn drive_interactive(&self, _: &crate::TurnRequest) -> Result<TurnCommand, crate::EngineError> {
        unreachable!()
    }
    fn without_project_settings(&self) -> Option<ProjectSwitch> {
        self.0.clone()
    }
}

fn switch() -> ProjectSwitch {
    ProjectSwitch {
        args: vec!["--only".into(), "user".into()],
        leaves_out: vec![".mcp.json".into()],
        holds_checkouts: Vec::new(),
    }
}

/// AGENT-TRUST-001: a trusted project's files are read as the program always reads them; one that is not trusted is started with the
/// program's own switch, and a program that has none is refused naming it, never started with the project's files in force.
#[test]
fn test_a_project_that_is_not_trusted_is_started_with_the_switch_or_refused_where_there_is_none() {
    let with = Switched(Some(switch()));
    let without = Switched(None);
    assert_eq!(ProjectSwitch::needed(&with, true), Ok(None));
    assert_eq!(ProjectSwitch::needed(&without, true), Ok(None));
    assert_eq!(ProjectSwitch::needed(&with, false), Ok(Some(switch())));
    let refused = ProjectSwitch::needed(&without, false).unwrap_err();
    assert_eq!(refused.engine, "switched");
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&refused),
        "run-ports-no-project-switch"
    );
}
