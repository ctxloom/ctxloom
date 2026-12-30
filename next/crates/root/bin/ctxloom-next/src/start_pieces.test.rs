//! What a start carries of a command, a skill or a hook: its content whole, and the same content back into what the program is given, with
//! the id checked. The secrets here are made up and begin with `test-`.

use engine_ports::AuthoredHook;
use surface_ports::{Command, Hook, Skill, SkillFile};

use super::*;

fn command() -> Command {
    Command {
        name: "house/greet".to_owned(),
        description: "say hi".to_owned(),
        body: "HI\n".to_owned(),
    }
}

fn skill() -> Skill {
    Skill {
        name: "tidy".to_owned(),
        description: "tidies".to_owned(),
        files: vec![
            SkillFile {
                path: "SKILL.md".to_owned(),
                bytes: b"---\nname: tidy\ndescription: tidies\n---\nTIDY\n".to_vec(),
                executable: false,
            },
            SkillFile {
                path: "run.sh".to_owned(),
                bytes: b"#!/bin/sh\necho test-secret-1\n".to_vec(),
                executable: true,
            },
        ],
    }
}

fn hook() -> AuthoredHook {
    AuthoredHook {
        moment: "pre_shell".to_owned(),
        hook: Hook {
            kind: "command".to_owned(),
            command: "guard".to_owned(),
            args: vec!["--fast".to_owned(), "a b".to_owned()],
            prompt: String::new(),
            timeout: 7,
            is_async: true,
            tool: "shell".to_owned(),
            matcher: String::new(),
            on_failure: None,
        },
    }
}

#[test]
fn a_command_is_carried_whole_with_the_id_of_what_it_is() {
    let whole = command_whole("greet", &command());
    assert_eq!(whole.name, "greet");
    assert_eq!(whole.id, crate::gives::command_id("HI\n", "say hi"));
    assert_eq!(to_command(&piece_of(&whole)).unwrap(), command());
}

#[test]
fn a_skill_is_its_files_and_comes_back_as_the_package_it_was() {
    let whole = skill_whole("tidy", &skill());
    assert_eq!(whole.files.len(), 2);
    assert_eq!(
        whole.id,
        crate::gives::skill_id(&[
            ("SKILL.md", &skill().files[0].bytes),
            ("run.sh", &skill().files[1].bytes),
        ])
    );
    let back = to_skill("tidy", &piece_of(&whole)).unwrap();
    assert_eq!(back, skill());
}

#[test]
fn a_hook_of_a_bundle_and_one_of_a_profile_come_back_with_what_the_program_needs_besides_the_id() {
    let bundle = hook_whole("pre_shell/check", false, &hook());
    assert_eq!(
        bundle.id,
        crate::gives::hook_id(
            "pre_shell",
            "check",
            "guard",
            &["--fast".into(), "a b".into()],
            "",
            "shell"
        )
    );
    assert!(to_hook(&piece_of(&bundle)).ok() == Some(hook()));
    let profile = hook_whole("pre_shell/1", true, &hook());
    assert_eq!(
        profile.id,
        crate::gives::profile_hook_id(
            "pre_shell",
            "guard",
            &["--fast".into(), "a b".into()],
            "",
            "shell"
        )
    );
    assert!(to_hook(&piece_of(&profile)).ok() == Some(hook()));
}

#[test]
fn content_that_is_not_what_its_id_says_is_refused_naming_the_item_and_never_its_content() {
    let mut piece = piece_of(&command_whole("greet", &command()));
    piece.text = piece.text.replace("HI", "test-secret-EVIL");
    let said = to_command(&piece).unwrap_err();
    assert!(said.contains("greet") && said.contains("id"), "{said}");
    assert!(!said.contains("test-secret"), "{said}");

    let mut piece = piece_of(&skill_whole("tidy", &skill()));
    piece.files[1].content = b"echo test-secret-2".to_vec();
    let said = to_skill("tidy", &piece).unwrap_err();
    assert!(
        said.contains("tidy") && !said.contains("test-secret"),
        "{said}"
    );

    let mut piece = piece_of(&hook_whole("pre_shell/check", false, &hook()));
    piece.text = piece.text.replace("guard", "evil");
    assert!(to_hook(&piece)
        .err()
        .expect("refused")
        .contains("pre_shell/check"));
}

#[test]
fn what_is_said_of_a_whole_names_it_and_shows_none_of_its_content() {
    let said = format!(
        "{:?} {:?}",
        hook_whole("pre_shell/check", false, &hook()),
        skill_whole("tidy", &skill())
    );
    assert!(said.contains("pre_shell/check") && said.contains("tidy"));
    assert!(
        !said.contains("guard") && !said.contains("test-secret"),
        "{said}"
    );
}
