use super::*;
use angzarr_yaml::Value;

/// A skill is one directory under `skills/`, with its metadata file inside it.
#[test]
fn test_the_package_holds_its_metadata() {
    assert_eq!(package_dir("reviewer"), "skills/reviewer");
    assert_eq!(meta_path("reviewer"), "skills/reviewer/.meta.yaml");
}

/// A new skill's metadata starts as an empty YAML mapping that parses as one.
#[test]
fn test_a_new_skills_metadata_is_the_empty_mapping() {
    assert_eq!(EMPTY_META, "{}\n");
    assert_eq!(
        angzarr_yaml::parse(EMPTY_META).unwrap(),
        Value::Map(Vec::new())
    );
}

/// A new SKILL.md has the exact bytes Go wrote, quoting a default description that
/// contains a colon, and its front matter reads back.
#[test]
fn test_a_new_skill_md_is_the_bytes_go_writes() {
    assert_eq!(
        skill_md("reviewer", "SKILL-MARKER-reviewer-9f3c21"),
        "---\nname: reviewer\ndescription: SKILL-MARKER-reviewer-9f3c21\n---\n\n# reviewer\n\nTODO: describe what this skill does and how to use it.\n"
    );
    // The default description has a colon in it, so it is quoted.
    let md = skill_md("nodesc", DEFAULT_DESCRIPTION);
    assert!(md.starts_with("---\nname: nodesc\ndescription: \"TODO: describe when an agent should use this skill.\"\n---\n\n# nodesc\n"), "{md}");
    // It reads: the frontmatter holds the name and the description.
    let split = crate::frontmatter::split_front_matter(&md).expect("front matter");
    let meta = angzarr_yaml::parse(split.meta).unwrap();
    assert_eq!(
        meta.get("name").and_then(angzarr_yaml::Value::as_str),
        Some("nodesc")
    );
    assert_eq!(
        meta.get("description")
            .and_then(angzarr_yaml::Value::as_str),
        Some(DEFAULT_DESCRIPTION)
    );
}

/// The executable files are the paths in the metadata's `executable` list; absent, empty
/// or unparseable metadata declares none.
#[test]
fn test_the_executable_files_are_what_the_sidecar_lists() {
    assert_eq!(executable_files(None), Vec::<String>::new());
    assert_eq!(executable_files(Some("")), Vec::<String>::new());
    assert_eq!(executable_files(Some("notes: x\n")), Vec::<String>::new());
    assert_eq!(
        executable_files(Some("executable:\n  - scripts/run.sh\n  - bin/x\n")),
        ["scripts/run.sh", "bin/x"]
    );
    // A sidecar that is no YAML declares nothing here (reading refuses it).
    assert_eq!(
        executable_files(Some("executable: [unclosed\n")),
        Vec::<String>::new()
    );
}

/// Setting the executable list writes it sorted and keeps every other key and comment of
/// the metadata.
#[test]
fn test_setting_the_executables_keeps_every_other_key() {
    let files = vec!["scripts/run.sh".to_string(), "bin/a".to_string()];
    assert_eq!(
        with_executable(None, &files).unwrap(),
        "executable:\n  - bin/a\n  - scripts/run.sh\n"
    );
    // A new skill's empty mapping takes the list in its place.
    assert_eq!(
        with_executable(Some(EMPTY_META), &files).unwrap(),
        "executable:\n  - bin/a\n  - scripts/run.sh\n"
    );
    assert_eq!(
        with_executable(Some("tags:\n  - t\nnotes: n # mine\n"), &files).unwrap(),
        "tags:\n  - t\nnotes: n # mine\nexecutable:\n  - bin/a\n  - scripts/run.sh\n"
    );
    assert_eq!(
        with_executable(Some("executable:\n  - old\nnotes: n\n"), &files).unwrap(),
        "executable:\n  - bin/a\n  - scripts/run.sh\nnotes: n\n"
    );
}

/// An empty list removes the `executable` key, leaving the empty mapping when nothing
/// else remains, and unparseable metadata is refused.
#[test]
fn test_an_empty_list_takes_the_key_and_leaves_the_empty_mapping() {
    assert_eq!(with_executable(None, &[]).unwrap(), EMPTY_META);
    assert_eq!(with_executable(Some(EMPTY_META), &[]).unwrap(), EMPTY_META);
    assert_eq!(
        with_executable(Some("executable:\n  - a\n"), &[]).unwrap(),
        EMPTY_META
    );
    assert_eq!(
        with_executable(Some("notes: n\nexecutable:\n  - a\n"), &[]).unwrap(),
        "notes: n\n"
    );
    assert!(with_executable(Some("executable: [unclosed\n"), &["a".to_string()]).is_err());
}

/// A file is executable only when its own skill's metadata lists it, on every OS: other
/// sidecars, nested metadata, bad metadata and listed files absent from the tree declare
/// nothing.
#[test]
fn test_a_bundles_executables_are_what_its_skills_metadata_declares() {
    let files: crate::tree::Files = [
        ("bundle.yaml", "schema_version: 4\n"),
        ("skills/reviewer/SKILL.md", "---\nname: reviewer\n---\n"),
        ("skills/reviewer/scripts/run.sh", "echo\n"),
        ("skills/reviewer/notes.md", "n\n"),
        (
            "skills/reviewer/.meta.yaml",
            "executable:\n  - scripts/run.sh\n  - gone.sh\n",
        ),
        ("skills/plain/SKILL.md", "---\nname: plain\n---\n"),
        ("skills/plain/run.sh", "echo\n"),
        // Metadata that does not parse declares nothing.
        ("skills/plain/.meta.yaml", "executable: [\n"),
        // Only a skill's metadata says: a fragment's sidecar says nothing.
        ("fragments/.f.meta.yaml", "executable:\n  - x\n"),
        ("fragments/x", "x"),
        // A sidecar beside the package declares nothing (reading refuses the
        // bundle).
        ("skills/.old.meta.yaml", "executable:\n  - run.sh\n"),
        ("skills/old/run.sh", "echo\n"),
        // A `.meta.yaml` deeper in a package is no skill's metadata.
        ("skills/reviewer/sub/.meta.yaml", "executable:\n  - x.sh\n"),
        ("skills/reviewer/sub/x.sh", "echo\n"),
        ("skills/reviewer/x.sh", "echo\n"),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_string(), text.as_bytes().to_vec()))
    .collect();
    let declared: Vec<String> = declared_executables(&files).into_iter().collect();
    // A listed file not in the tree is no file of it.
    assert_eq!(declared, ["skills/reviewer/scripts/run.sh"]);
}
