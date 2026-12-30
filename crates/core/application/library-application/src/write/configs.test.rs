//! `init`'s scaffold and `config.feature`'s edit scenarios at the application port.

use crate::fakes::{Mem, Setup};
use crate::Library;
use library::write::scaffold::Answered;
use std::sync::Arc;

fn world() -> (Library, Arc<Mem>) {
    Setup::default().fixture()
}

fn err<T>(out: crate::Outcome<T>) -> String {
    format!("{:?}", out.result.err().expect("an error"))
}

// init scaffolds the config, the remotes registry and the seeded profile
#[test]
fn test_init_writes_the_files_a_project_starts_with() {
    let (library, mem) = world();
    mem.set_fresh_for_test();
    let done = library
        .project_init("", &Answered::default())
        .result
        .unwrap();
    assert!(!done.existed);
    assert_eq!(done.app_dir, "/work/.ctxloom");
    assert_eq!(
        mem.scaffold_paths(),
        [
            ".gitignore",
            "config.yaml",
            "content/bundles/v2/project/bundle.yaml",
            "content/bundles/v2/project/profiles/default.yaml",
            "remotes.yaml"
        ]
    );
    // Hand-test 2026-11-10: the private state is out of git from the start.
    // The project marker is committed (ruling K4), so it is not among them.
    let ignored = mem.scaffold_text(".gitignore").unwrap();
    assert!(!ignored.lines().any(|line| line == "/project"), "{ignored}");
    for pattern in ["/cache", "/state", "*.lock"] {
        assert!(
            ignored.lines().any(|line| line == pattern),
            "{pattern}: {ignored}"
        );
    }
    assert_eq!(
        mem.scaffold_text("config.yaml").unwrap(),
        library::write::scaffold::initial_config("claude-code")
    );
    assert_eq!(
        mem.scaffold_text("remotes.yaml").unwrap(),
        library::write::scaffold::DEFAULT_REMOTES
    );
    assert_eq!(
        mem.scaffold_text("content/bundles/v2/project/bundle.yaml")
            .unwrap(),
        "schema_version: 4\nversion: 1.0.0\n"
    );
    assert_eq!(
        mem.scaffold_text("content/bundles/v2/project/profiles/default.yaml")
            .unwrap(),
        library::write::scaffold::SEED_PROFILE
    );
    assert_eq!(mem.log(), ["scaffold"], "one write");
}

// A re-run of init (the directory is there) writes nothing and leaves the
// config byte-for-byte alone.
#[test]
fn test_a_re_run_of_init_leaves_the_project_alone() {
    let (library, mem) = world();
    mem.set_fresh_for_test();
    library
        .project_init("", &Answered::default())
        .result
        .unwrap();
    let before = mem.scaffold_paths();
    let text = mem.scaffold_text("config.yaml");
    let again = library
        .project_init("mock", &Answered::default())
        .result
        .unwrap();
    assert!(again.existed);
    assert_eq!(mem.scaffold_paths(), before);
    assert_eq!(mem.scaffold_text("config.yaml"), text);
    assert_eq!(mem.log(), ["scaffold"]);
}

// operations.scaffoldSeedProfile: the project bundle and its seed profile are kept if there
#[test]
fn test_init_does_not_replace_a_project_bundle_or_seed_profile_that_is_there() {
    let (library, mem) = world();
    mem.set_fresh_for_test();
    mem.set_scaffold_for_test("content/bundles/v2/project/bundle.yaml", "MINE");
    mem.set_scaffold_for_test(
        "content/bundles/v2/project/profiles/default.yaml",
        "MY SEED",
    );
    library
        .project_init("", &Answered::default())
        .result
        .unwrap();
    assert_eq!(
        mem.scaffold_text("content/bundles/v2/project/bundle.yaml")
            .unwrap(),
        "MINE"
    );
    assert_eq!(
        mem.scaffold_text("content/bundles/v2/project/profiles/default.yaml")
            .unwrap(),
        "MY SEED"
    );
    assert!(mem.scaffold_text("config.yaml").is_some());
}

// A directory that is there without its config (ctxloom's own state is all it
// holds) is no project: init names what it lacks, the config last, and writes
// nothing in the plan; what is there is not named.
#[test]
fn test_init_of_a_directory_without_its_config_names_the_files_it_lacks() {
    let (library, mem) = world();
    mem.set_scaffold_for_test("state/checkout", "quiet-brisk-harbor\n");
    mem.set_scaffold_for_test("remotes.yaml", "MINE");
    let done = library
        .project_init("", &Answered::default())
        .result
        .unwrap();
    assert!(!done.existed);
    assert_eq!(
        done.missing,
        [
            "content/bundles/v2/project/bundle.yaml",
            ".gitignore",
            "content/bundles/v2/project/profiles/default.yaml",
            "config.yaml",
        ]
    );
    assert!(mem.log().is_empty(), "the plan wrote: {:?}", mem.log());
}

// Each missing file is written alone, and one that is there is left as it is.
#[test]
fn test_a_missing_scaffold_file_is_written_alone_and_one_that_is_there_is_kept() {
    let (library, mem) = world();
    mem.set_scaffold_for_test("state/checkout", "quiet-brisk-harbor\n");
    mem.set_scaffold_for_test("remotes.yaml", "MINE");
    let answered = Answered::default();
    assert!(library
        .scaffold_file("", &answered, "config.yaml")
        .result
        .unwrap());
    assert_eq!(
        mem.scaffold_text("config.yaml").unwrap(),
        library::write::scaffold::initial_config("claude-code")
    );
    assert!(mem.scaffold_text(".gitignore").is_none(), "only the one");
    assert!(!library
        .scaffold_file("", &answered, "remotes.yaml")
        .result
        .unwrap());
    assert_eq!(mem.scaffold_text("remotes.yaml").unwrap(), "MINE");
    assert_eq!(
        mem.scaffold_text("state/checkout").unwrap(),
        "quiet-brisk-harbor\n"
    );
}

// A directory with its config is a project, however little else it holds.
#[test]
fn test_init_of_a_directory_with_its_config_is_a_re_run_that_names_nothing_missing() {
    let (library, mem) = world();
    mem.set_scaffold_for_test("config.yaml", "schema_version: 9\n");
    let done = library
        .project_init("", &Answered::default())
        .result
        .unwrap();
    assert!(done.existed);
    assert!(done.missing.is_empty());
}

// Step 10b U3: `config edit` served is an editor round trip: the layer's
// text handed to the editor as `config.yaml`, what it leaves written back
// whole (unparsed: a config that does not load is the very thing it is
// for); an editor that leaves it as it was writes nothing; none to edit is
// refused before any editor is asked.
#[test]
fn test_an_edit_round_trips_the_config_and_writes_what_the_editor_left() {
    let broken = "schema_version: 9\nagents: [unclosed\n";
    let (library, mem) = Setup {
        layers: &[broken],
        ..Setup::default()
    }
    .fixture();
    mem.set_editor(|_, text| Ok(format!("{text}# mended\n")));
    let done = library.config_edited().result.unwrap();
    assert!(done.changed);
    assert_eq!(done.path, "/p/.ctxloom/config.yaml");
    assert_eq!(
        mem.edits(),
        [("config.yaml".to_string(), broken.to_string())]
    );
    assert_eq!(
        mem.config(crate::fakes::ConfigScope::Project).unwrap(),
        format!("{broken}# mended\n")
    );
    assert!(mem.opened().is_empty(), "no editor opened in place");
}

#[test]
fn test_an_edit_the_editor_left_as_it_was_writes_nothing() {
    let (library, mem) = Setup {
        layers: &["schema_version: 9\n"],
        ..Setup::default()
    }
    .fixture();
    let done = library.config_edited().result.unwrap();
    assert!(!done.changed);
    assert!(
        !mem.log().iter().any(|l| l.starts_with("write_layer")),
        "{:?}",
        mem.log()
    );
}

#[test]
fn test_an_edit_with_no_config_is_refused_before_any_editor() {
    let (library, mem) = world();
    assert!(err(library.config_edited()).contains("ConfigMissing"));
    assert!(mem.edits().is_empty());
}

// the fake records each path the editor was opened on, in order
#[test]
fn test_the_fake_editor_records_the_paths_it_was_opened_on() {
    use ctxloom_ports::{Editor, EditorCommand};
    let (_library, mem) = Setup::default().fixture();
    let command = EditorCommand {
        program: "ed".to_string(),
        args: vec![],
    };
    mem.open(&command, "/a").unwrap();
    mem.open(&command, "/b").unwrap();
    assert_eq!(mem.opened(), ["/a".to_string(), "/b".to_string()]);
}
