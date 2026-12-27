use serde_json::json;

use super::*;

#[test]
fn a_command_line_is_split_as_a_shell_splits_it() {
    assert_eq!(
        split_words(r#"ctxloom seat send brisk-copper-moth wake "check the tests" --id m1"#)
            .expect("words"),
        [
            "ctxloom",
            "seat",
            "send",
            "brisk-copper-moth",
            "wake",
            "check the tests",
            "--id",
            "m1"
        ]
    );
    assert_eq!(
        split_words("a 'b c' \"\"").expect("words"),
        ["a", "b c", ""]
    );
    assert!(split_words("a 'b").is_none());
}

fn event(pid: u64, ev: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut e = json!({"pid": pid, "ev": ev});
    for (k, v) in extra.as_object().expect("object") {
        e[k] = v.clone();
    }
    e
}

#[test]
fn the_lives_of_an_agent_are_told_apart_by_its_starts_and_each_has_what_it_was_given() {
    let events = vec![
        event(10, "start", json!({"args": ["-p"]})),
        event(10, "guidance", json!({"text": "be kind"})),
        event(10, "received", json!({"text": "check the tests"})),
        event(10, "turn-begun", json!({"texts": ["check the tests"]})),
        event(10, "exiting", json!({})),
        event(20, "start", json!({"args": ["--resume", "S1"]})),
        event(20, "received", json!({"text": "now the docs"})),
    ];
    let runs = runs_from(&events);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].received, ["check the tests"]);
    assert_eq!(runs[0].guidance, ["be kind"]);
    assert!(runs[0].exited && !runs[1].exited);
    assert_eq!(runs[1].received, ["now the docs"]);
    assert_eq!(runs[1].args, ["--resume", "S1"]);
}

#[test]
fn a_scenario_whose_program_does_not_exist_ends_at_its_first_seat_for_want_of_a_daemon() {
    let mut world = World::new();
    // The program is put out of reach: since `ctxloom-next` has its commands, `run` meets a daemon where it is found.
    world
        .d
        .set_program(std::path::PathBuf::from("/nonexistent/ctxloom-next"));
    let failure = world.start_own("amber-quiet-heron", "developer");
    // Whether the program is built decides the first word; either way nothing runs, and that is said, quickly.
    let failure = failure.expect_err("no program, no seat");
    assert_eq!(failure.why, Why::NoDaemon, "{failure}");
}
