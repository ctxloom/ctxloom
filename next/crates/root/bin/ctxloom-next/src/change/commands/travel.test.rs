//! A bundle from outside is taken in only through [`vet`], which refuses by name before anything is written.

use super::*;

fn entry(path: &str, text: &str) -> Entry {
    Entry {
        path: path.to_string(),
        bytes: text.as_bytes().to_vec(),
        executable: false,
    }
}

fn house() -> Vec<Entry> {
    vec![
        entry("bundle.yaml", "schema_version: 4\nversion: 1.0.0\n"),
        entry("fragments/rules.md", "RULES\n"),
    ]
}

fn packed(name: &str, entries: &[Entry]) -> Vec<u8> {
    archive::pack(name, entries).expect("packs")
}

fn refused_with(entries: &[Entry], name: &str) -> String {
    match vet(&packed(name, entries)) {
        Ok(_) => panic!("the archive was taken in"),
        Err(e) => crate::messages::say(&e),
    }
}

#[test]
fn test_a_bundle_that_was_exported_is_taken_in_whole() {
    let mut entries = house();
    entries.push(entry(
        "skills/tidy/SKILL.md",
        "---\nname: tidy\ndescription: tidies\n---\nBODY\n",
    ));
    entries.push(Entry {
        executable: true,
        ..entry("skills/tidy/run.sh", "#!/bin/sh\necho tidy\n")
    });
    entries.push(entry("skills/tidy/.meta.yaml", "executable:\n  - run.sh\n"));

    let got = vet(&packed("house", &entries)).expect("taken in");

    assert_eq!(got.name, "house");
    assert_eq!(got.files.len(), entries.len());
    let script = got
        .files
        .iter()
        .find(|f| f.path == "skills/tidy/run.sh")
        .unwrap();
    assert!(script.executable, "the script can be run");
}

#[test]
fn test_a_path_that_leads_out_is_refused_by_name() {
    let mut entries = house();
    entries.push(entry("../outside.md", "x"));

    let said = refused_with(&entries, "house");

    assert!(said.contains("outside.md"), "{said}");
}

#[test]
fn test_an_absolute_path_and_a_backslash_are_refused() {
    for path in ["/etc/passwd", "fragments\\evil.md"] {
        let mut entries = house();
        entries.push(entry(path, "x"));

        let said = refused_with(&entries, "house");

        assert!(said.contains("nothing was written"), "{path}: {said}");
    }
}

#[test]
fn test_two_names_that_differ_only_by_case_are_refused_naming_both() {
    let mut entries = house();
    entries.push(entry("fragments/Rules.md", "OTHER\n"));

    let said = refused_with(&entries, "house");

    assert!(
        said.contains("fragments/Rules.md") && said.contains("fragments/rules.md"),
        "{said}"
    );
}

#[test]
fn test_a_folder_and_a_file_that_differ_only_by_case_are_refused() {
    let mut entries = house();
    entries.push(entry("Fragments/x.md", "x"));

    let said = refused_with(&entries, "house");

    assert!(said.contains("differ only by case"), "{said}");
}

#[test]
fn test_a_name_that_is_kept_for_companions_is_refused() {
    let said = refused_with(&house(), "bin-companion-acme");

    assert!(said.contains("kept for companions"), "{said}");
}

#[test]
fn test_a_file_that_claims_to_run_without_the_metadata_saying_so_is_refused_by_name() {
    let mut entries = house();
    entries.push(Entry {
        executable: true,
        ..entry("skills/tidy/run.sh", "#!/bin/sh\n")
    });

    let said = refused_with(&entries, "house");

    assert!(said.contains("skills/tidy/run.sh"), "{said}");
}

#[test]
fn test_more_files_than_the_bound_are_refused() {
    let mut entries = house();
    for n in 0..MAX_ENTRIES {
        entries.push(entry(&format!("fragments/f{n}.md"), "x"));
    }

    let said = refused_with(&entries, "house");

    assert!(said.contains(&MAX_ENTRIES.to_string()), "{said}");
}

#[test]
fn test_a_file_that_unpacks_to_more_than_the_bound_is_refused_though_it_is_small_packed() {
    let mut entries = house();
    entries.push(Entry {
        bytes: vec![0; (MAX_BYTES + 1) as usize],
        ..entry("fragments/big.md", "")
    });
    let bytes = packed("house", &entries);
    assert!(
        (bytes.len() as u64) < MAX_BYTES,
        "the archive is small, which is the attack"
    );

    let said = match vet(&bytes) {
        Ok(_) => panic!("taken in"),
        Err(e) => crate::messages::say(&e),
    };

    assert!(said.contains(&MAX_BYTES.to_string()), "{said}");
}

#[test]
fn test_a_path_that_is_too_long_is_refused() {
    let mut entries = house();
    entries.push(entry(
        &format!("fragments/{}.md", "a".repeat(MAX_PATH)),
        "x",
    ));

    let said = refused_with(&entries, "house");

    assert!(said.contains("longer than"), "{said}");
}

#[test]
fn test_what_is_not_a_bundle_and_what_is_not_a_zip_are_refused() {
    let said = refused_with(&[entry("fragments/rules.md", "x")], "house");
    assert!(said.contains("bundle.yaml"), "{said}");

    let junk = match vet(b"not a zip at all") {
        Ok(_) => panic!("taken in"),
        Err(e) => crate::messages::say(&e),
    };
    assert!(junk.contains("nothing was written"), "{junk}");
}

#[test]
fn test_what_a_server_asks_of_its_secrets_is_named_and_no_value_is_in_the_archive() {
    let mut entries = house();
    entries.push(entry(
        "mcp/search.yaml",
        &format!(
            "command: search\nenv:\n  TOKEN: \"{}env.TOKEN}}\"\n",
            library::mcp_secrets::REFERENCE
        ),
    ));

    let got = vet(&packed("house", &entries)).expect("taken in");
    let needed = secrets_needed(&got.bundle);

    assert_eq!(needed["search"], ["env.TOKEN"]);
}

#[test]
fn test_what_an_import_would_run_is_shown_by_the_lines_of_project_trust() {
    let mut entries = house();
    entries.push(entry(
        "mcp/search.yaml",
        "command: search-tool\nargs: [--serve]\n",
    ));
    entries.push(entry("hooks/pre_shell/check.yaml", "command: check-it\n"));
    let got = vet(&packed("house", &entries)).expect("taken in");
    let program = engine_claude::Claude::calling("ctxloom-next");

    let lines = runs_of(&got.bundle, "house", &program);

    let shown = lines.join("\n");
    assert!(
        shown.contains("search-tool") && shown.contains("check-it"),
        "{shown}"
    );
}
