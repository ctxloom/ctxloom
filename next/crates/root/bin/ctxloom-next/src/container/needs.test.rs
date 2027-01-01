//! What the start says of the programs of hooks and servers that are not in the box.

use std::path::PathBuf;

use super::{judge, Needed};

fn need(by: &str, program: &str, guard: bool) -> Needed {
    Needed {
        by: by.to_owned(),
        program: program.to_owned(),
        guard,
    }
}

#[test]
fn a_program_the_box_does_not_have_is_said_and_a_mounted_companion_or_a_present_one_is_not() {
    let companions = vec![("ltk".to_owned(), PathBuf::from("/opt/bin/ltk"))];
    let needs = [
        need("hook a/pre_tool", "ltk", false),
        need("hook b/pre_tool", "jq", false),
        need("server s", "absent-server", false),
    ];
    let (said, refusal) = judge(&needs, &companions, &["absent-server".to_owned()]);
    assert_eq!(
        said,
        ["not there: server s calls absent-server, which the box does not have"]
    );
    assert_eq!(refusal, None);
}

#[test]
fn the_program_of_a_hook_is_the_first_word_of_its_command() {
    for (command, program) in [
        ("ltk evaluate", "ltk"),
        ("  taskloom  tasks list ", "taskloom"),
        ("/usr/local/bin/ltk evaluate --x", "/usr/local/bin/ltk"),
        ("jq", "jq"),
        ("", ""),
    ] {
        assert_eq!(super::program_of(command), program, "{command:?}");
    }
    // Said for what it is: a companion that is mounted is not said to be missing because its command has arguments.
    let companions = vec![("ltk".to_owned(), PathBuf::from("/opt/bin/ltk"))];
    let (said, refusal) = judge(
        &[need(
            "hook a/pre_tool",
            &super::program_of("ltk evaluate"),
            true,
        )],
        &companions,
        &["ltk".to_owned()],
    );
    assert!(said.is_empty() && refusal.is_none());
}

#[test]
fn a_guard_whose_program_is_not_there_refuses_the_start() {
    let needs = [
        need("hook g/pre_tool", "no-such-guard", true),
        need("hook h/pre_tool", "no-such-other", false),
    ];
    let missing = ["no-such-guard".to_owned(), "no-such-other".to_owned()];
    let (said, refusal) = judge(&needs, &[], &missing);
    assert_eq!(said.len(), 2);
    let refusal = refusal.expect("a refusal");
    assert!(
        refusal.contains("no-such-guard") && refusal.contains("guard"),
        "{refusal}"
    );
    assert!(!refusal.contains("no-such-other"), "{refusal}");
}

#[test]
fn an_image_that_could_not_be_asked_is_an_error_with_its_cause_and_not_nothing_missing() {
    use container_ports::fakes::FakeRuntimes;
    use container_ports::{Runtime, RuntimeError};
    let runtimes = FakeRuntimes::podman();
    let fake = runtimes.fake(Runtime::Podman);
    fake.state().on_box = Some(Box::new(|_| {
        Err(RuntimeError::NotStarted {
            runtime: "podman".to_owned(),
            ext_err_txt: "no such image".to_owned(),
        })
    }));
    let asked = super::missing_in(&*fake, "sha256:x", "o1", &[need("hook h", "jq", true)], &[]);
    let why = asked.expect_err("an image that cannot be asked is not an image that lacks nothing");
    assert!(why.contains("no such image"), "{why}");
}
