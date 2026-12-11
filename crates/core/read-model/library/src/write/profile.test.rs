use super::*;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

/// A profile is one YAML file in the `profiles` directory of its bundle, and the
/// project's own profiles live in the bundle named `project`.
#[test]
fn test_a_profile_lives_in_its_bundles_profiles_directory() {
    assert_eq!(profile_path("dev"), "profiles/dev.yaml");
    assert_eq!(PROJECT_BUNDLE, "project");
}

/// A new profile has the exact bytes Go wrote, omitting empty sections, and reads back as
/// the profile it describes.
#[test]
fn test_a_new_profile_is_the_bytes_go_writes() {
    let new = NewProfile {
        description: "day-to-day-work".to_string(),
        bundles: strings(&["demo"]),
        ..NewProfile::default()
    };
    assert_eq!(
        new_profile(&new),
        "description: day-to-day-work\nbundles:\n  - demo\n"
    );
    let full = NewProfile {
        description: "d".to_string(),
        parents: strings(&["base", "other"]),
        bundles: strings(&["demo", "x"]),
        ..NewProfile::default()
    };
    assert_eq!(
        new_profile(&full),
        "description: d\nparents:\n  - base\n  - other\nbundles:\n  - demo\n  - x\n"
    );
    let parent_only = NewProfile {
        parents: strings(&["base"]),
        ..NewProfile::default()
    };
    assert_eq!(new_profile(&parent_only), "parents:\n  - base\n");
    // The document reads back as the profile.
    let read = crate::profile::Profile::decode(&new_profile(&full)).unwrap();
    assert_eq!(read.description, "d");
    assert_eq!(read.parents, ["base", "other"]);
    assert_eq!(read.bundles, ["demo", "x"]);
}

/// A profile created with skills lists them after its bundles and reads them back.
#[test]
fn test_a_new_profile_curates_the_skills_it_is_given() {
    let new = NewProfile {
        bundles: strings(&["ops"]),
        skills: strings(&["ops#skills/deploy-doctor"]),
        ..NewProfile::default()
    };
    let text = new_profile(&new);
    assert_eq!(
        text,
        "bundles:\n  - ops\nskills:\n  - ops#skills/deploy-doctor\n"
    );
    let read = crate::profile::Profile::decode(&text).unwrap();
    assert_eq!(read.skills, ["ops#skills/deploy-doctor"]);
}

const BASE: &str = "description: acceptance fixture profile\nbundles:\n  - demo\n";

fn edit() -> ProfileEdit {
    ProfileEdit::default()
}

/// An empty edit, a restated value, or a removal of something absent leaves the text
/// untouched and reports no change.
#[test]
fn test_an_edit_that_names_nothing_changes_nothing() {
    let (text, changes) = edit_profile(BASE, &edit()).unwrap();
    assert_eq!(text, BASE);
    assert!(changes.is_empty());
    // Restatements and removals of what is not there are no change either.
    let restate = ProfileEdit {
        description: Some("acceptance fixture profile".to_string()),
        add_bundles: strings(&["demo"]),
        remove_bundles: strings(&["nope"]),
        remove_parents: strings(&["nope"]),
        include_fragments: strings(&["nope"]),
        include_mcp: strings(&["nope"]),
        ..edit()
    };
    let (text, changes) = edit_profile(BASE, &restate).unwrap();
    assert_eq!((text.as_str(), changes.len()), (BASE, 0));
}

/// Each kind of edit is named in the order Go reported them, round-trips through the
/// decoder, and removing the last entry of a list drops its key.
#[test]
fn test_every_change_is_named_in_go_s_order() {
    let all = ProfileEdit {
        description: Some("new d".to_string()),
        add_parents: strings(&["dev3"]),
        add_bundles: strings(&["demo2", "demo3"]),
        exclude_fragments: strings(&["f1", "f2"]),
        exclude_mcp: strings(&["m1"]),
        ..edit()
    };
    let (text, changes) = edit_profile(BASE, &all).unwrap();
    assert_eq!(
        changes,
        [
            "updated description",
            "added parent: dev3",
            "added bundle: demo2",
            "added bundle: demo3",
            "added exclude fragment: f1",
            "added exclude fragment: f2",
            "added exclude mcp: m1",
        ]
    );
    let read = crate::profile::Profile::decode(&text).unwrap();
    assert_eq!(read.description, "new d");
    assert_eq!(read.parents, ["dev3"]);
    assert_eq!(read.bundles, ["demo", "demo2", "demo3"]);
    assert_eq!(read.exclude_fragments, ["f1", "f2"]);
    assert_eq!(read.exclude_mcp, ["m1"]);
    let undo = ProfileEdit {
        remove_parents: strings(&["dev3"]),
        remove_bundles: strings(&["demo2"]),
        include_fragments: strings(&["f1"]),
        include_mcp: strings(&["m1"]),
        ..edit()
    };
    let (text, changes) = edit_profile(&text, &undo).unwrap();
    assert_eq!(
        changes,
        [
            "removed parent: dev3",
            "removed bundle: demo2",
            "removed exclude fragment: f1",
            "removed exclude mcp: m1",
        ]
    );
    let read = crate::profile::Profile::decode(&text).unwrap();
    assert!(read.parents.is_empty() && read.exclude_mcp.is_empty());
    assert_eq!(read.bundles, ["demo", "demo3"]);
    assert_eq!(read.exclude_fragments, ["f2"]);
    assert!(
        !text.contains("parents") && !text.contains("exclude_mcp"),
        "{text}"
    );
}

/// Adds apply before removes, and an item named twice is added once.
#[test]
fn test_adds_come_before_removes_and_an_item_is_not_added_twice() {
    let e = ProfileEdit {
        add_bundles: strings(&["x", "x", "demo"]),
        remove_bundles: strings(&["demo"]),
        ..edit()
    };
    let (text, changes) = edit_profile(BASE, &e).unwrap();
    assert_eq!(changes, ["added bundle: x", "removed bundle: demo"]);
    assert_eq!(
        crate::profile::Profile::decode(&text).unwrap().bundles,
        ["x"]
    );
}

/// Clearing the description to empty is a real change and reads back as empty.
#[test]
fn test_the_description_is_cleared_to_empty_and_is_then_a_change() {
    let (text, changes) = edit_profile(
        BASE,
        &ProfileEdit {
            description: Some(String::new()),
            ..edit()
        },
    )
    .unwrap();
    assert_eq!(changes, ["updated description"]);
    assert_eq!(
        crate::profile::Profile::decode(&text).unwrap().description,
        ""
    );
}

/// An edit keeps the author's comments and order, appending new bundles after the
/// existing ones.
#[test]
fn test_the_authors_comments_and_order_survive() {
    let text = "# my profile\ndescription: mine # why\nbundles:\n  - demo # the base\n";
    let (out, _) = edit_profile(
        text,
        &ProfileEdit {
            add_bundles: strings(&["b2"]),
            description: Some("new".to_string()),
            ..edit()
        },
    )
    .unwrap();
    assert!(out.starts_with("# my profile\ndescription: new"), "{out}");
    assert!(out.contains("  - demo # the base\n  - b2\n"), "{out}");
}

/// A profile that is not valid YAML is refused rather than edited.
#[test]
fn test_a_profile_that_does_not_parse_is_refused() {
    assert!(edit_profile(
        "bundles: [unclosed\n",
        &ProfileEdit {
            add_bundles: strings(&["x"]),
            ..edit()
        }
    )
    .is_err());
}
