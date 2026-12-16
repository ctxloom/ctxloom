//! Go's acceptance scenarios for the item nouns' write side (S2):
//! `tests/acceptance/features/cli/fragment.feature`, `command.feature` and
//! `editing.feature` at release/0.7 ca14d6046, ported: each test names its
//! scenario. The bytes and answers are Go's own (captured from a Go ctxloom
//! run in a scratch project).
//!
//! Not here, each by what it needs: the `ctxloom://` resource assertions (the
//! MCP cut list is open, D8), `materialize` (S9), `distill` (plan step 5,
//! content_distill.feature). An edit writes the `.md` alone (owner T29,
//! T30): it distills nothing, and a distilled form beside it reads stale by
//! its digest.

use super::library::{reports_as, Editor, Project};
use crate::tests::files;

const FORMATS: [&[&str]; 3] = [&[], &["--format", "json"], &["--format", "text"]];

fn with_flags(project: &Project, base: &[&str], flags: &[&str]) -> super::Ran {
    let mut args = base.to_vec();
    args.extend_from_slice(flags);
    project.run(&args)
}

fn is_text(flags: &[&str]) -> bool {
    flags.contains(&"text")
}

const DEMO: &str = ".ctxloom/content/bundles/v2/demo";

fn demo(project: &Project) {
    project.bundle("demo");
}

// ---------------------------------------------------------------- fragment.feature

/// fragment.feature: Scenario: Alice creates a fragment and it lands in the
/// manifest, the listing, and the agent's resource (the manifest and the
/// listing; the resource is MCP's)
#[test]
fn test_alice_creates_a_fragment_and_it_lands_in_the_manifest_and_the_listing() {
    let project = Project::initialized().on_gos_catalog();
    project
        .run(&[
            "bundle",
            "create",
            "demo",
            "-d",
            "acceptance fixture bundle",
        ])
        .succeeds();
    project
        .run(&["bundle", "fragment", "create", "demo", "testing"])
        .succeeds();
    // Go's placeholder bytes.
    assert_eq!(
        project
            .read(&format!("{DEMO}/fragments/testing.md"))
            .as_deref(),
        Some("# testing\n\nAdd content here.")
    );
    project
        .run(&["bundle", "fragment", "list"])
        .succeeds()
        .contains("testing");
}

/// operations.AddItem (documented condition): the answer in each format; a
/// name already there is refused and its content survives; a name that is no
/// single path segment, and a bundle nobody has, are refused and write nothing.
#[test]
fn test_creating_an_item_answers_and_refuses_what_it_must() {
    for flags in FORMATS {
        let project = Project::initialized().on_gos_catalog();
        demo(&project);
        let manifest = project.shown(&format!("{DEMO}/bundle.yaml"));
        let ran = with_flags(
            &project,
            &["bundle", "fragment", "create", "demo", "testing"],
            flags,
        );
        ran.succeeds();
        if is_text(flags) {
            assert_eq!(
                ran.stdout,
                "Created fragment \"testing\" in bundle \"demo\"\nEdit with: ctxloom bundle fragment edit demo#fragments/testing\n"
            );
        } else {
            // OD-40: `CreateFragmentResponse`.
            let doc = ran.json();
            assert_eq!(reports_as(&doc, "applied"), "true");
            assert!(
                reports_as(&doc, "fragment.name").ends_with("/bundles/demo/fragments/testing"),
                "{doc}"
            );
            assert_eq!(reports_as(&doc, "path"), manifest);
        }
    }
    let project = Project::initialized().on_gos_catalog();
    demo(&project);
    project.fragment("demo", "kept");
    project
        .run(&["bundle", "fragment", "create", "demo", "kept"])
        .fails()
        .contains("fragment already exists: kept");
    project.file_contains(&format!("{DEMO}/fragments/kept.md"), "FRAGMENT-BODY-kept");
    let before = project.tree(DEMO);
    project
        .run(&["bundle", "fragment", "create", "demo", "a/b"])
        .fails();
    project
        .run(&["bundle", "fragment", "create", "nobundle", "x"])
        .fails()
        .contains("bundle not found: nobundle");
    assert_eq!(project.tree(DEMO), before);
}

/// fragment.feature: Scenario Outline: Bare fragment remove reports and
/// destroys nothing
#[test]
fn test_bare_fragment_remove_reports_and_destroys_nothing() {
    for flags in FORMATS {
        let project = Project::initialized().on_gos_catalog();
        demo(&project);
        project.fragment("demo", "testing");
        // A json answer names the project (OD-40, OQ-2): its id is written once.
        project.run(&["test", "project-name"]).succeeds();
        let mut before = project.tree(".ctxloom");
        before.remove("state/checkout");
        let ran = with_flags(
            &project,
            &["bundle", "fragment", "remove", "demo#fragments/testing"],
            flags,
        );
        ran.succeeds();
        if is_text(flags) {
            assert_eq!(
                ran.stdout,
                "Would remove fragment \"testing\" from bundle \"demo\".\n\nNothing was removed. Re-run with --yes to apply:\n  ctxloom bundle fragment remove demo#fragments/testing --yes\n"
            );
        } else {
            // OD-40: `DeleteFragmentResponse`, the preview's.
            let doc = ran.json();
            assert_eq!(reports_as(&doc, "applied"), "false");
            assert!(
                reports_as(&doc, "fragment.name").ends_with("/bundles/demo/fragments/testing"),
                "{doc}"
            );
            assert_eq!(
                reports_as(&doc, "apply_command"),
                "ctxloom bundle fragment remove demo#fragments/testing --yes"
            );
        }
        project.file_contains(
            &format!("{DEMO}/fragments/testing.md"),
            "FRAGMENT-BODY-testing",
        );
        // The daemon observes the checkout before it previews (step 10b
        // U3, as a read does): its own state, never the library's.
        let mut after = project.tree(".ctxloom");
        after.remove("state/checkout");
        assert_eq!(after, before);
    }
}

/// fragment.feature: Scenario: Removing a fragment removes it from the
/// manifest, the listing, and the agent's resource (the file and the listing)
#[test]
fn test_removing_a_fragment_removes_exactly_it() {
    for flags in FORMATS {
        let project = Project::initialized().on_gos_catalog();
        demo(&project);
        project.fragment("demo", "testing");
        project.fragment("demo", "other");
        // Its distilled form goes with it; its neighbour's does not.
        project.write(
            &format!("{DEMO}/fragments/testing.distilled.md"),
            "DISTILLED",
        );
        project.write(
            &format!("{DEMO}/fragments/other.distilled.md"),
            "OTHER DISTILLED",
        );
        let others: Vec<_> = project
            .tree(DEMO)
            .into_iter()
            .filter(|(path, _)| !path.starts_with("fragments/testing"))
            .collect();
        let ran = with_flags(
            &project,
            &[
                "bundle",
                "fragment",
                "remove",
                "demo#fragments/testing",
                "--yes",
            ],
            flags,
        );
        ran.succeeds();
        if is_text(flags) {
            assert_eq!(
                ran.stdout,
                "Removed fragment \"testing\" from bundle \"demo\"\n"
            );
        } else {
            let doc = ran.json();
            assert_eq!(reports_as(&doc, "applied"), "true");
            assert!(
                reports_as(&doc, "fragment.name").ends_with("/bundles/demo/fragments/testing"),
                "{doc}"
            );
        }
        project.file_is_absent(&format!("{DEMO}/fragments/testing.md"));
        project.file_is_absent(&format!("{DEMO}/fragments/testing.distilled.md"));
        let after: Vec<_> = project.tree(DEMO).into_iter().collect();
        assert_eq!(after, others, "more than the target went");
        project
            .run(&["bundle", "fragment", "list"])
            .succeeds()
            .lacks("testing");
    }
    let project = Project::initialized().on_gos_catalog();
    demo(&project);
    for yes in [vec![], vec!["--yes"]] {
        let mut args = vec!["bundle", "fragment", "remove", "demo#fragments/nope"];
        args.extend(yes);
        project
            .run(&args)
            .fails()
            .contains("fragment not found: nope");
    }
}

// ---------------------------------------------------------------- command.feature

/// command.feature: Scenario: Alice creates a command and it is listed and
/// exposed to the agent (the file and the listing)
#[test]
fn test_alice_creates_a_command_and_it_is_listed() {
    let project = Project::initialized().on_gos_catalog();
    demo(&project);
    project
        .run(&["bundle", "command", "create", "demo", "review"])
        .succeeds();
    assert_eq!(
        project
            .read(&format!("{DEMO}/prompts/review.md"))
            .as_deref(),
        Some("---\ndescription: review\n---\nAdd prompt content here.")
    );
    project
        .run(&["bundle", "command", "list"])
        .succeeds()
        .contains("review");
    let json = project.run(&[
        "bundle", "command", "create", "demo", "second", "--format", "text",
    ]);
    assert_eq!(
        json.stdout,
        "Created command \"second\" in bundle \"demo\"\nEdit with: ctxloom bundle command edit demo#commands/second\n"
    );
}

/// command.feature: Scenario Outline: Bare command remove reports and
/// destroys nothing
#[test]
fn test_bare_command_remove_reports_and_destroys_nothing() {
    for flags in FORMATS {
        let project = Project::initialized().on_gos_catalog();
        demo(&project);
        project.command("demo", "review");
        // A json answer names the project (OD-40, OQ-2): its id is written once.
        project.run(&["test", "project-name"]).succeeds();
        let mut before = project.tree(".ctxloom");
        before.remove("state/checkout");
        let ran = with_flags(
            &project,
            &["bundle", "command", "remove", "demo#commands/review"],
            flags,
        );
        ran.succeeds();
        if is_text(flags) {
            ran.contains("Nothing was removed");
        } else {
            assert_eq!(reports_as(&ran.json(), "applied"), "false");
        }
        ran.contains("ctxloom bundle command remove demo#commands/review --yes");
        project.file_contains(&format!("{DEMO}/prompts/review.md"), "COMMAND-BODY-review");
        // The daemon observes the checkout before it previews (step 10b
        // U3, as a read does): its own state, never the library's.
        let mut after = project.tree(".ctxloom");
        after.remove("state/checkout");
        assert_eq!(after, before);
    }
}

/// command.feature: Scenario: Removing a command removes it from the manifest,
/// the listing, and the agent's resource (the file and the listing)
#[test]
fn test_removing_a_command_removes_exactly_it() {
    let project = Project::initialized().on_gos_catalog();
    demo(&project);
    project.command("demo", "review");
    let others = project.tree(".ctxloom/content/bundles/v2/demo/fragments");
    // Its reference, exactly: a project's random name may hold `review`.
    let listed = "demo#commands/review";
    project
        .run(&["bundle", "command", "list"])
        .succeeds()
        .contains(listed);
    project
        .run(&[
            "bundle",
            "command",
            "remove",
            "demo#commands/review",
            "--yes",
        ])
        .succeeds();
    project.file_is_absent(&format!("{DEMO}/prompts/review.md"));
    project
        .run(&["bundle", "command", "list"])
        .succeeds()
        .lacks(listed);
    assert_eq!(project.tree(&format!("{DEMO}/fragments")), others);
    let doc = {
        project.command("demo", "again");
        project
            .run(&[
                "bundle",
                "command",
                "remove",
                "demo#commands/again",
                "--yes",
                "--format",
                "json",
            ])
            .json()
    };
    assert_eq!(reports_as(&doc, "applied"), "true");
}

/// command.feature: Scenario Outline: Editing with --no-distill warns instead
/// of leaving a stale distillation unmentioned
#[test]
fn test_editing_with_no_distill_warns_instead_of_leaving_a_stale_distillation_unmentioned() {
    for flags in FORMATS {
        let project = Project::with_editor(Editor::Marker).on_gos_catalog();
        demo(&project);
        project.command("demo", "review");
        project.write(
            &format!("{DEMO}/prompts/review.distilled.md"),
            "STALE DISTILLED",
        );
        let ran = with_flags(
            &project,
            &[
                "bundle",
                "command",
                "edit",
                "demo#commands/review",
                "--no-distill",
            ],
            flags,
        );
        ran.succeeds();
        if is_text(flags) {
            ran.contains("distilled form not refreshed (--no-distill)")
                .contains("Updated command \"review\" in bundle \"demo\"")
                .contains("ctxloom bundle push demo [remote]");
        } else {
            // OD-40: `UpdateCommandResponse` claims no distilled form it did
            // not refresh.
            let doc = ran.json();
            assert!(
                super::library::at(&doc, "command.distilled").is_none(),
                "{doc}"
            );
            assert_eq!(reports_as(&doc, "applied"), "true");
        }
        project.file_contains(&format!("{DEMO}/prompts/review.md"), "EDITED-BY-TEST");
        // The edit writes the `.md` alone (T29, T30): the old distillation is
        // left, and reads stale by its digest.
        project.file_contains(
            &format!("{DEMO}/prompts/review.distilled.md"),
            "STALE DISTILLED",
        );
    }
}

/// command.feature: Scenario: An editor that returns nothing is refused rather
/// than emptying the command
#[test]
fn test_an_editor_that_returns_nothing_is_refused_rather_than_emptying_the_command() {
    let project = Project::with_editor(Editor::Empties).on_gos_catalog();
    demo(&project);
    project.command("demo", "review");
    project
        .run(&["bundle", "command", "edit", "demo#commands/review"])
        .fails()
        .contains("refusing to overwrite");
    project.file_contains(&format!("{DEMO}/prompts/review.md"), "COMMAND-BODY-review");
}

// ---------------------------------------------------------------- editing.feature

/// editing.feature: Scenario: Editing a fragment lands the change across axes
/// (the file: the edit writes the `.md` alone and succeeds, owner T29, T30)
#[test]
fn test_editing_a_fragment_lands_the_change_across_axes() {
    let project = Project::with_editor(Editor::Marker).on_gos_catalog();
    demo(&project);
    project.fragment("demo", "testing");
    project
        .run(&["bundle", "fragment", "edit", "demo#fragments/testing"])
        .succeeds();
    project.file_contains(&format!("{DEMO}/fragments/testing.md"), "EDITED-BY-TEST");
    project.file_is_absent(&format!("{DEMO}/fragments/testing.distilled.md"));
}

/// The Caller ruling (kept 2026-11-19): off a terminal the CLI does not say
/// `can_launch`, so the preview's Edit need carries no launch and the editor
/// is not run; the apply goes unanswered and answers the preview again
/// (needs.proto: a CLI off a terminal shows the preview and applies nothing,
/// exit 0), the Edit need carrying the text and no launch, and the file stays
/// as it was.
#[test]
fn test_an_edit_off_a_terminal_launches_no_editor_and_applies_nothing() {
    let project = Project::with_editor(Editor::Marker).on_gos_catalog();
    project.off_a_terminal();
    demo(&project);
    project.fragment("demo", "testing");
    let before = project.read(&format!("{DEMO}/fragments/testing.md"));
    let ran = project.run(&["bundle", "fragment", "edit", "demo#fragments/testing"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    let said = ran.json();
    assert_eq!(said["applied"], false, "{said}");
    assert_eq!(said["needs"][0]["edit"]["text"], "FRAGMENT-BODY-testing");
    assert!(said["needs"][0]["edit"].get("launch").is_none(), "{said}");
    assert_eq!(
        project.read(&format!("{DEMO}/fragments/testing.md")),
        before
    );
    project.file_lacks(&format!("{DEMO}/fragments/testing.md"), "EDITED-BY-TEST");
}

/// The same at a real pseudo-terminal (`script` runs the binary on a pty, so
/// its standard input and output are a terminal and no stand-in is set): the
/// editor launches. Unix with `script` only; skipped, said, elsewhere.
#[test]
fn test_an_edit_on_a_real_pty_launches_the_editor() {
    if !files::runs_scripts() || !on_a_pty_available() {
        eprintln!("SKIP test_an_edit_on_a_real_pty_launches_the_editor: no `script` (util-linux) to stand a pty in");
        return;
    }
    let project = Project::with_editor(Editor::Marker).on_gos_catalog();
    project.off_a_terminal();
    demo(&project);
    project.fragment("demo", "testing");
    let ran = project.run_on_a_pty(&["bundle", "fragment", "edit", "demo#fragments/testing"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    project.file_contains(&format!("{DEMO}/fragments/testing.md"), "EDITED-BY-TEST");
}

/// Whether util-linux's `script` is here to stand a pty in.
fn on_a_pty_available() -> bool {
    std::process::Command::new("script")
        .arg("--version")
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("util-linux"))
}

/// editing.feature: Scenario: Editing a prompt lands the change in the bundle
#[test]
fn test_editing_a_prompt_lands_the_change_in_the_bundle() {
    let project = Project::with_editor(Editor::Marker).on_gos_catalog();
    demo(&project);
    project.command("demo", "review");
    project
        .run(&["bundle", "command", "edit", "demo#commands/review"])
        .succeeds();
    project.file_contains(&format!("{DEMO}/prompts/review.md"), "EDITED-BY-TEST");
}

/// cli/item_crud.go editItem (documented condition): what the editor round
/// trip keeps and drops. The front matter stays, minus the hash of the content
/// it described; the body is what the editor returned, byte for byte; an item
/// marked no_distill needs no flag; nothing to change says so and writes
/// nothing; an item nobody has is refused.
#[test]
fn test_an_edit_keeps_the_front_matter_and_says_when_nothing_changed() {
    let project = Project::with_editor(Editor::Marker).on_gos_catalog();
    demo(&project);
    project.write(
        &format!("{DEMO}/fragments/withmeta.md"),
        "---\ntags:\n  - t\ncontent_hash: sha256:abc\nno_distill: true\n---\nBODY",
    );
    let ran = project.run(&[
        "bundle",
        "fragment",
        "edit",
        "demo#fragments/withmeta",
        "--format",
        "text",
    ]);
    ran.succeeds();
    assert_eq!(
        ran.stdout,
        "Updated fragment \"withmeta\" in bundle \"demo\"\n\nBundle modified. To publish changes:\n  ctxloom bundle push demo [remote]\n"
    );
    assert_eq!(
        project
            .read(&format!("{DEMO}/fragments/withmeta.md"))
            .as_deref(),
        Some("---\ntags:\n  - t\nno_distill: true\n---\nBODY\nEDITED-BY-TEST\n")
    );
    project.fragment("demo", "plain");
    let json = project.run(&[
        "bundle",
        "fragment",
        "edit",
        "demo#fragments/plain",
        "--no-distill",
        "--format",
        "json",
    ]);
    let doc = json.json();
    assert_eq!(reports_as(&doc, "applied"), "true");
    assert!(
        reports_as(&doc, "fragment.name").ends_with("/bundles/demo/fragments/plain"),
        "{doc}"
    );
    assert_eq!(
        project
            .read(&format!("{DEMO}/fragments/plain.md"))
            .as_deref(),
        Some("FRAGMENT-BODY-plain\nEDITED-BY-TEST\n")
    );
    project
        .run(&[
            "bundle",
            "fragment",
            "edit",
            "demo#fragments/nope",
            "--no-distill",
        ])
        .fails()
        .contains("fragment \"nope\": item not found");
    project
        .run(&[
            "bundle",
            "fragment",
            "edit",
            "demo#commands/x",
            "--no-distill",
        ])
        .fails()
        .contains("selects a commands/, not a fragments/");
    project
        .run(&[
            "bundle",
            "fragment",
            "edit",
            "nobundle#fragments/x",
            "--no-distill",
        ])
        .fails()
        .contains("bundle not found: nobundle");
}

/// cli/item_crud.go editItem (documented condition): an editor that changes
/// nothing says so, in each format, and the item is not rewritten.
#[test]
fn test_an_editor_that_changes_nothing_says_so() {
    for flags in FORMATS {
        // The home's editor is `true`, which leaves the file as it found it.
        let project = Project::initialized().on_gos_catalog();
        demo(&project);
        project.fragment("demo", "testing");
        let before = project.tree(DEMO);
        let ran = with_flags(
            &project,
            &[
                "bundle",
                "fragment",
                "edit",
                "demo#fragments/testing",
                "--no-distill",
            ],
            flags,
        );
        ran.succeeds();
        if is_text(flags) {
            assert_eq!(ran.stdout, "No changes made.\n");
        } else {
            // OD-40: `UpdateFragmentResponse`, nothing applied.
            let doc = ran.json();
            assert_eq!(reports_as(&doc, "applied"), "false");
            assert!(
                super::library::at(&doc, "fragment.distilled").is_none(),
                "{doc}"
            );
        }
        assert_eq!(project.tree(DEMO), before);
    }
}
