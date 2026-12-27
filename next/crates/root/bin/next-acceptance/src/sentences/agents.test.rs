use super::*;

#[test]
fn what_an_agent_is_told_is_read_in_the_order_it_is_said() {
    assert_eq!(
        parse(r#"is let go, writes "the tests pass", ends its turn and exits"#).expect("parses"),
        [
            Action::Nothing,
            Action::Write("the tests pass".into()),
            Action::End,
            Action::Exit(0)
        ]
    );
    assert_eq!(
        parse(r#"is let go, answers "check the tests" with "the tests pass", and then "now the docs" with "the docs are done""#).expect("parses"),
        [
            Action::Nothing,
            Action::Answer { to: "check the tests".into(), with: "the tests pass".into() },
            Action::Answer { to: "now the docs".into(), with: "the docs are done".into() },
        ]
    );
    assert_eq!(
        parse("exits with code 3").expect("parses"),
        [Action::Exit(3)]
    );
    assert_eq!(
        parse("is killed by the signal SIGKILL").expect("parses"),
        [Action::Signal("KILL".into())]
    );
}

#[test]
fn what_it_does_not_know_is_named() {
    let failure = parse("sings loudly").expect_err("not known");
    assert_eq!(failure.why, Why::NoStep);
}
