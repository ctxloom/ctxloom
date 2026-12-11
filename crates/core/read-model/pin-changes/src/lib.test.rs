use deps::version::Compat;

use super::*;

const A_SHA: &str = "1111111aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B_SHA: &str = "2222222bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn file(data: &str, executable: bool) -> TreeFile {
    TreeFile {
        data: data.as_bytes().to_vec(),
        executable,
    }
}

fn tree(files: &[(&str, &str, bool)]) -> Tree {
    files
        .iter()
        .map(|(path, data, exec)| (path.to_string(), file(data, *exec)))
        .collect()
}

const ENVELOPE: &str = "schema_version: 4\nversion: 1.0.0\n";

/// A first pin has no earlier side, so everything the bundle carries is listed as added, items and files alike.
#[test]
fn test_a_first_pin_lists_every_item_and_file() {
    let to = tree(&[
        ("bundle.yaml", ENVELOPE, false),
        ("fragments/a.md", "a\n", false),
    ]);
    let (change, warnings) = diff_pin(
        "ctxloom+git://h/r//bundles/demo",
        "https://h/r",
        None,
        Side {
            sha: A_SHA,
            version: "",
            tree: &to,
        },
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(change.from_sha, "");
    assert_eq!(change.to_sha, A_SHA);
    assert_eq!(change.items.len(), 1);
    assert_eq!(
        (change.items[0].kind, change.items[0].change),
        ("fragment", Change::Added)
    );
    let paths: Vec<_> = change
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.change))
        .collect();
    assert_eq!(
        paths,
        vec![
            ("bundle.yaml", Change::Added),
            ("fragments/a.md", Change::Added)
        ]
    );
}

/// A move between two pins lists only what differs, carrying both sides' shas and versions: modified and removed items and files, with unchanged ones left out.
#[test]
fn test_a_move_lists_what_differs_between_the_two_trees() {
    let from = tree(&[
        ("bundle.yaml", ENVELOPE, false),
        ("fragments/a.md", "a\n", false),
        ("fragments/gone.md", "g\n", false),
    ]);
    let to = tree(&[
        ("bundle.yaml", ENVELOPE, false),
        ("fragments/a.md", "A\n", false),
    ]);
    let (change, _) = diff_pin(
        "ctxloom+git://h/r//bundles/demo",
        "https://h/r",
        Some(Side {
            sha: A_SHA,
            version: "v1",
            tree: &from,
        }),
        Side {
            sha: B_SHA,
            version: "v2",
            tree: &to,
        },
    );
    assert_eq!(
        (change.from_sha.as_str(), change.from_version.as_str()),
        (A_SHA, "v1")
    );
    assert_eq!(
        (change.to_sha.as_str(), change.to_version.as_str()),
        (B_SHA, "v2")
    );
    let items: Vec<_> = change
        .items
        .iter()
        .map(|i| (i.name.as_str(), i.change))
        .collect();
    assert_eq!(
        items,
        vec![("a", Change::Modified), ("gone", Change::Removed)]
    );
    let files: Vec<_> = change
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.change))
        .collect();
    assert_eq!(
        files,
        vec![
            ("fragments/a.md", Change::Modified),
            ("fragments/gone.md", Change::Removed)
        ]
    );
}

/// Only a script (an executable file or one under `scripts/`) gets a text diff; other changed files are listed without one.
#[test]
fn test_only_a_script_is_shown_as_a_diff() {
    let from = tree(&[
        ("bundle.yaml", ENVELOPE, false),
        (
            "skills/runner/SKILL.md",
            "---\nname: runner\ndescription: d\n---\nbefore\n",
            false,
        ),
        (
            "skills/runner/scripts/run.sh",
            "#!/bin/sh\necho ONE\n",
            false,
        ),
        ("tools/x", "one\n", true),
        ("docs/plain.txt", "one\n", false),
    ]);
    let to = tree(&[
        ("bundle.yaml", ENVELOPE, false),
        (
            "skills/runner/SKILL.md",
            "---\nname: runner\ndescription: d\n---\nafter\n",
            false,
        ),
        (
            "skills/runner/scripts/run.sh",
            "#!/bin/sh\necho TWO\n",
            false,
        ),
        ("tools/x", "two\n", true),
        ("docs/plain.txt", "two\n", false),
    ]);
    let (change, _) = diff_pin(
        "i",
        "u",
        Some(Side {
            sha: A_SHA,
            version: "",
            tree: &from,
        }),
        Side {
            sha: B_SHA,
            version: "",
            tree: &to,
        },
    );
    let diffed: Vec<_> = change
        .files
        .iter()
        .filter(|f| !f.diff.is_empty())
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(diffed, vec!["skills/runner/scripts/run.sh", "tools/x"]);
    let script = change
        .files
        .iter()
        .find(|f| f.path.ends_with("run.sh"))
        .expect("the script");
    assert!(
        script.diff.contains("-echo ONE\n+echo TWO\n"),
        "{}",
        script.diff
    );
}

/// A file whose only change is its exec bit counts as modified.
#[test]
fn test_a_file_that_became_executable_is_modified() {
    let from = tree(&[("bundle.yaml", ENVELOPE, false), ("t", "x\n", false)]);
    let to = tree(&[("bundle.yaml", ENVELOPE, false), ("t", "x\n", true)]);
    let (change, _) = diff_pin(
        "i",
        "u",
        Some(Side {
            sha: A_SHA,
            version: "",
            tree: &from,
        }),
        Side {
            sha: B_SHA,
            version: "",
            tree: &to,
        },
    );
    assert_eq!(change.files.len(), 1);
    assert_eq!(change.files[0].change, Change::Modified);
}

/// A tree that cannot be read as a bundle is still listed by its files, and the pin is reported as unreadable with its identity and sha.
#[test]
fn test_a_tree_that_is_not_a_bundle_is_listed_by_its_files_with_a_warning() {
    let to = tree(&[("README.md", "hi\n", false)]);
    let (change, unreadable) = diff_pin(
        "ctxloom+git://h/r//bundles/demo",
        "https://h/r",
        None,
        Side {
            sha: A_SHA,
            version: "",
            tree: &to,
        },
    );
    assert!(change.items.is_empty());
    assert_eq!(change.files.len(), 1);
    assert_eq!(unreadable.len(), 1);
    assert_eq!(unreadable[0].identity, "ctxloom+git://h/r//bundles/demo");
    assert_eq!(unreadable[0].sha, A_SHA);
}

/// A pin change carries the fields the earlier disclosure had: identity, shas, the item with what it runs (values fingerprinted, not shown) and the file list.
#[test]
fn test_the_change_carries_the_fields_gos_did() {
    let to = tree(&[
        ("bundle.yaml", ENVELOPE, false),
        ("mcp/srv.yaml", "command: srv\nenv:\n  K: v\n", false),
    ]);
    let (change, _) = diff_pin(
        "id",
        "u",
        None,
        Side {
            sha: A_SHA,
            version: "",
            tree: &to,
        },
    );
    assert_eq!(change.identity, "id");
    assert_eq!(change.from_sha, "");
    assert_eq!(change.to_sha, A_SHA);
    let item = &change.items[0];
    assert_eq!((item.kind, item.change), ("mcp", Change::Added));
    let exec = item.exec.as_ref().expect("what it runs");
    assert_eq!(exec.before, None);
    let after = exec.after.as_ref().expect("after");
    assert_eq!(after.command, "srv");
    assert_eq!(after.env["K"], fingerprint("v"));
    assert_eq!(change.files[0].path, "bundle.yaml");
    assert_eq!(change.files[0].diff, "");
}

fn moved(from: (&str, &str), to: (&str, &str)) -> Option<Compat> {
    let manifest = |version: &str| {
        let text = if version.is_empty() {
            "schema_version: 4\n".to_string()
        } else {
            format!("schema_version: 4\nversion: {version}\n")
        };
        tree(&[("bundle.yaml", &text, false)])
    };
    let (from_tree, to_tree) = (manifest(from.1), manifest(to.1));
    diff_pin(
        "i",
        "u",
        Some(Side {
            sha: A_SHA,
            version: from.0,
            tree: &from_tree,
        }),
        Side {
            sha: B_SHA,
            version: to.0,
            tree: &to_tree,
        },
    )
    .0
    .compat
}

/// A move between two semver tags is classified by semver: a major bump (or a minor bump below 1.0) is breaking, a minor bump above it compatible.
#[test]
fn test_a_move_between_two_tags_is_classified_by_semver() {
    assert_eq!(
        moved(("v1.0.0", ""), ("v2.0.0", "")),
        Some(Compat::Breaking)
    );
    assert_eq!(
        moved(("v1.0.0", ""), ("v1.1.0", "")),
        Some(Compat::Compatible)
    );
    assert_eq!(
        moved(("v0.3.0", ""), ("v0.4.0", "")),
        Some(Compat::Breaking)
    );
}

/// A tag that is not semver is evidence of a possible break, never a refusal, so the move is classified unknown.
#[test]
fn test_a_move_between_tags_that_are_not_semver_is_unknown() {
    assert_eq!(moved(("main", ""), ("dev", "")), Some(Compat::Unknown));
    assert_eq!(moved(("stable", ""), ("v2.0.0", "")), Some(Compat::Unknown));
}

/// Tracking a branch leaves no tag, so the bundles' own declared versions are read instead, and missing or unchanged versions classify as unknown.
#[test]
fn test_a_move_with_no_tags_is_read_from_the_manifest_versions() {
    assert_eq!(moved(("", "1.0.0"), ("", "2.0.0")), Some(Compat::Breaking));
    assert_eq!(
        moved(("", "1.0.0"), ("", "1.1.0")),
        Some(Compat::Compatible)
    );
    assert_eq!(moved(("", "1.0.0"), ("", "1.0.0")), Some(Compat::Unknown));
    assert_eq!(moved(("", ""), ("", "")), Some(Compat::Unknown));
    assert_eq!(moved(("", "1.0.0"), ("", "")), Some(Compat::Unknown));
}

/// When both tags are present they decide the classification before the manifests' versions are consulted.
#[test]
fn test_the_tags_are_read_before_the_manifests() {
    assert_eq!(
        moved(("v1.0.0", "9.0.0"), ("v1.1.0", "1.0.0")),
        Some(Compat::Compatible)
    );
}

/// A first pin has nothing to compare against, so it has no compatibility classification.
#[test]
fn test_a_first_pin_has_no_classification() {
    let to = tree(&[("bundle.yaml", ENVELOPE, false)]);
    let (change, _) = diff_pin(
        "i",
        "u",
        None,
        Side {
            sha: A_SHA,
            version: "v1.0.0",
            tree: &to,
        },
    );
    assert_eq!(change.compat, None);
}

/// A tag on only one side is not a pair of tags, so the manifests' versions are read instead.
#[test]
fn test_a_tag_on_one_side_only_leaves_the_manifests_to_speak() {
    assert_eq!(
        moved(("v1.0.0", "1.0.0"), ("", "2.0.0")),
        Some(Compat::Breaking)
    );
    assert_eq!(
        moved(("", "1.0.0"), ("v2.0.0", "2.0.0")),
        Some(Compat::Breaking)
    );
}
