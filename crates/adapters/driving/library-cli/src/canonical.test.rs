//! A name `list` prints is a name a verb takes back (AIP-122): the full
//! name and the short text give the same answer and the same exit, and a
//! full name that is another kind, of no shape, or of another project is
//! refused with its code before anything is read or written.

use crate::tests::write_verbs::{json, run_on, world};
use crate::tests::*;

const P: &str = "projects/calm-otter";
const OTHER: &str = "projects/able-baker";

/// `short` and `full` as the command line, answered alike.
fn alike(short: &[&str], full: &[&str]) {
    let (a, b) = (go(short, JSON, BARE), go(full, JSON, BARE));
    assert_eq!(a.exit, b.exit, "{short:?} against {full:?}");
    assert_eq!(a.out, b.out, "{short:?} against {full:?}");
    assert!(a.code() < 32, "{short:?}: a success");
    let (a, b) = (go(short, TEXT, BARE), go(full, TEXT, BARE));
    assert_eq!(a.exit, b.exit);
    assert_eq!(a.out, b.out);
}

fn refused(line: &[&str]) -> String {
    go(line, JSON, BARE).refused().to_string()
}

/// `profile show` takes the full name `profile list` prints and answers the same as the short name.
#[test]
fn test_profile_show_takes_the_name_profile_list_prints() {
    let listed = json_of(&["profile", "list"]);
    let name = listed["profiles"][1]["name"].as_str().unwrap();
    assert_eq!(name, format!("{P}/bundles/project/profiles/dev"));
    alike(&["profile", "show", "dev"], &["profile", "show", name]);
}

/// `agent show` takes the full name `agent list` prints and answers the same as the short name.
#[test]
fn test_agent_show_takes_the_name_agent_list_prints() {
    let listed = json_of(&["agent", "list"]);
    let name = listed["agents"][0]["name"].as_str().unwrap();
    alike(&["agent", "show", "dev"], &["agent", "show", name]);
}

/// `engine show` takes the full engine name and answers the same as the short name.
#[test]
fn test_engine_show_takes_the_name_engine_list_prints() {
    let name = format!("{P}/engines/claude-code");
    let short = go_named(&["engine", "show", "claude-code"], JSON, &Project);
    let full = go_named(&["engine", "show", &name], JSON, &Project);
    assert_eq!((short.exit, short.out), (full.exit, full.out));
}

/// `bundle fragment show` and `bundle show` take the full names their lists print and answer as the short references do.
#[test]
fn test_fragment_and_bundle_show_take_the_names_their_lists_print() {
    alike(
        &["bundle", "fragment", "show", "demo#fragments/golang"],
        &[
            "bundle",
            "fragment",
            "show",
            &format!("{P}/bundles/demo/fragments/golang"),
        ],
    );
    alike(
        &["bundle", "show", "demo"],
        &["bundle", "show", &format!("{P}/bundles/demo")],
    );
}

/// A dry run takes full names for its agent and profile and answers as the short forms do.
#[test]
fn test_a_dry_run_takes_the_names_of_its_agent_and_profile() {
    alike(
        &["run", "--dry-run", "--agent", "dev"],
        &["run", "--dry-run", "--agent", &format!("{P}/agents/dev")],
    );
    alike(
        &["run", "--dry-run", "-p", "project#profiles/dev"],
        &[
            "run",
            "--dry-run",
            "-p",
            &format!("{P}/bundles/project/profiles/dev"),
        ],
    );
}

/// A full name of another project is refused with the foreign-project code and not read there, for every verb that takes one.
#[test]
fn test_a_name_in_another_project_is_refused_not_read_there() {
    for line in [
        vec![
            "profile",
            "show",
            &format!("{OTHER}/bundles/project/profiles/dev"),
        ],
        vec!["agent", "show", &format!("{OTHER}/agents/dev")],
        vec!["engine", "show", &format!("{OTHER}/engines/claude-code")],
        vec![
            "bundle",
            "fragment",
            "show",
            &format!("{OTHER}/bundles/demo/fragments/golang"),
        ],
        vec!["bundle", "show", &format!("{OTHER}/bundles/demo")],
        vec![
            "run",
            "--dry-run",
            "--agent",
            &format!("{OTHER}/agents/dev"),
        ],
        vec![
            "run",
            "--dry-run",
            "-p",
            &format!("{OTHER}/bundles/project/profiles/dev"),
        ],
    ] {
        assert_eq!(
            refused(&line),
            "library-api-name-foreign-project:48",
            "{line:?}"
        );
    }
}

/// A full name of another kind is refused as wrong-kind, and one of no known shape as malformed.
#[test]
fn test_a_name_of_another_kind_or_no_shape_is_refused_with_its_code() {
    assert_eq!(
        refused(&["profile", "show", &format!("{P}/agents/dev")]),
        "library-api-name-wrong-kind:48"
    );
    assert_eq!(
        refused(&[
            "agent",
            "show",
            &format!("{P}/bundles/project/profiles/dev")
        ]),
        "library-api-name-wrong-kind:48"
    );
    assert_eq!(
        refused(&["agent", "show", &format!("{P}/widgets/dev")]),
        "library-api-name-malformed:48"
    );
    assert_eq!(
        refused(&[
            "run",
            "--dry-run",
            "--agent",
            &format!("{P}/engines/claude-code")
        ]),
        "library-api-name-wrong-kind:48"
    );
}

/// `profile edit` and `profile remove` take the full name and act as with the short name, and a foreign project's name is refused.
#[test]
fn test_profile_modify_and_remove_take_the_name_profile_list_prints() {
    let name = format!("{P}/bundles/project/profiles/dev");
    let (short_lib, _) = world();
    let (full_lib, _) = world();
    let short = json(&short_lib, &["profile", "edit", "dev", "-d", "changed"]);
    let full = json(&full_lib, &["profile", "edit", &name, "-d", "changed"]);
    assert_eq!(short["profile"], full["profile"]);
    let (a, b) = (
        run_on(&short_lib, &["profile", "show", "dev"], JSON),
        run_on(&full_lib, &["profile", "show", &name], JSON),
    );
    assert_eq!(a.out, b.out);
    assert!(a.out.contains("changed"), "{}", a.out);
    let removed = json(&full_lib, &["profile", "remove", &name, "-y"]);
    assert_eq!(removed["applied"], true);
    assert_eq!(
        run_on(
            &full_lib,
            &[
                "profile",
                "remove",
                &format!("{OTHER}/bundles/project/profiles/dev"),
                "-y"
            ],
            JSON
        )
        .refused(),
        "library-api-name-foreign-project:48"
    );
}

/// `agent edit` and `agent remove` take the full agent name, and a foreign project's name is refused.
#[test]
fn test_agent_edit_and_remove_take_the_name_agent_list_prints() {
    let name = format!("{P}/agents/dev");
    let (library, _) = world();
    let _ = json(
        &library,
        &["agent", "create", "dev", "--engine", "claude-code"],
    );
    let edited = json(&library, &["agent", "edit", &name, "--model", "haiku"]);
    assert_eq!(edited["agent"]["name"], name);
    let removed = json(&library, &["agent", "remove", &name, "-y"]);
    assert_eq!(removed["applied"], true);
    assert_eq!(
        run_on(
            &library,
            &["agent", "remove", &format!("{OTHER}/agents/dev"), "-y"],
            JSON
        )
        .refused(),
        "library-api-name-foreign-project:48"
    );
}
