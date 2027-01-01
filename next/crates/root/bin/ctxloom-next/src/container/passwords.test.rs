//! The warning of a password in the project's version control settings, over real git in a temporary project.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests write the project's own settings files, as a person would"
)]

use std::path::Path;

use crate::container::test_world::world;

use super::warnings;

fn set(w: &crate::container::test_world::World, project: &Path, args: &[&str]) {
    w.run(project, args);
}

fn warn(w: &crate::container::test_world::World, project: &Path) -> Vec<String> {
    let common = w.fs.canonicalize(&project.join(".git")).unwrap();
    warnings(&w.git, project, &common)
}

/// A password in the address of a remote is warned of, by the remote's name; an address without one is not; the value is nowhere.
#[test]
fn a_password_in_the_address_of_a_remote_is_warned_of_by_the_remotes_name_and_never_the_value() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "mirror",
            "https://alice:made-up@git.example/beta.git",
        ],
    );
    set(
        &w,
        &project,
        &["remote", "add", "plain", "https://git.example/beta.git"],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("a password") && said[0].contains("\"mirror\""),
        "{said:?}"
    );
    assert!(!said.join("\n").contains("made-up"), "{said:?}");
    assert!(!said.join("\n").contains("alice"), "{said:?}");
}

/// A name alone in an address may be a token: said as that; an address for ssh has no login that a program can use.
#[test]
fn a_name_alone_in_an_address_may_be_a_token_and_an_address_for_ssh_is_none() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "t",
            "https://a-made-up-name@git.example/beta.git",
        ],
    );
    set(
        &w,
        &project,
        &["remote", "add", "s", "git@git.example:beta.git"],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("may be a token") && said[0].contains("\"t\""),
        "{said:?}"
    );
    assert!(!said[0].contains("made-up-name"), "{said:?}");
}

/// A header that logs in is warned of; another header is not; the value is nowhere.
#[test]
fn a_header_that_logs_in_is_warned_of_and_its_value_is_not_said() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "config",
            "http.extraHeader",
            "Authorization: Basic bWFkZS11cA==",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "http.https://other.example/.extraHeader",
            "X-Trace: 1",
        ],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("header that logs in"), "{said:?}");
    assert!(!said[0].contains("bWFkZS11cA"), "{said:?}");
}

/// What the agent can read counts: a file that the project's settings include from inside the project. One outside it, and the person's
/// own home, are not the box's.
#[test]
fn a_file_included_from_inside_the_project_counts_and_one_outside_it_does_not() {
    let w = world();
    let project = w.project(&[]);
    w.put(
        &project.join("secret.inc"),
        "[remote \"inside\"]\n\turl = https://alice:made-up@git.example/a.git\n",
    );
    let outside = w.root.path().join("outside.inc");
    w.put(
        &outside,
        "[remote \"outside\"]\n\turl = https://alice:made-up@git.example/b.git\n",
    );
    set(
        &w,
        &project,
        &[
            "config",
            "--add",
            "include.path",
            project.join("secret.inc").to_str().unwrap(),
        ],
    );
    set(
        &w,
        &project,
        &["config", "--add", "include.path", outside.to_str().unwrap()],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("\"inside\""), "{said:?}");
}

/// What the box names reaches the person with nothing that turns the text.
#[test]
fn a_remote_named_with_a_character_that_turns_text_is_shown_as_its_code() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "evil\u{202e}name",
            "https://a:b@git.example/x.git",
        ],
    );
    let said = warn(&w, &project);
    assert!(
        said[0].contains("\\u{202e}") && !said[0].contains('\u{202e}'),
        "{said:?}"
    );
}
