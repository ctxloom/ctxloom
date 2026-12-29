//! The Library of today's program, linked into this workspace (step 0 of the Library plan): a folder with one role, one
//! profile and one bundle is opened through the linked crates, and the role's fragments are read. Nothing of ctxloom-next's
//! own stored data is touched: the folder is read only, and the test writes only its own fixture.

use std::path::Path;
use std::sync::Arc;

use client_args::RunRequest;
use config_files::{AppDir, ConfigFilesFs};
use content_fs::ContentFs;
use ctxloom_ports::Source;
use engine_ports::{Declared, Engine as _};
use file_system::{Fs, Perms};
use library_application::Library;
use test_dir::TestDir;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn put(fs: &dyn Fs, path: &Path, text: &str) {
    fs.create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs.write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

/// A project with the library of today's program: `.ctxloom/config.yaml` with one role, and one bundle `project` that holds
/// one profile and two fragments.
fn project(dir: &Path) -> std::path::PathBuf {
    let fs = fs();
    let app = dir.join(".ctxloom");
    put(
        fs.as_ref(),
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n",
    );
    let bundle = app.join("content/bundles/v2/project");
    put(
        fs.as_ref(),
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        fs.as_ref(),
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(
        fs.as_ref(),
        &bundle.join("fragments/tone.md"),
        "TONE-BODY: plain words.\n",
    );
    put(
        fs.as_ref(),
        &bundle.join("fragments/rules.md"),
        "RULES-BODY: one claim a sentence.\n",
    );
    app
}

/// The library as today's program builds it, over the linked file crates.
fn open(app: &Path, home: &Path) -> Library {
    let fs = fs();
    let place = AppDir {
        path: app.to_path_buf(),
        source: Source::Project,
        ignored_root: None,
    };
    let declared = Declared {
        engines: vec![engine_claude::Claude::calling("ctxloom-next").declared()],
    };
    Library::new(
        Arc::new(ContentFs::new(Arc::clone(&fs), app)),
        Arc::new(ConfigFilesFs::new(fs, place, home)),
        Vec::new(),
        declared,
    )
}

fn plan(library: &Library, role: &str) -> library_application::DryRun {
    let request = RunRequest {
        agent: role.to_string(),
        ..RunRequest::default()
    };
    library
        .dry_run(&client_args::Flags::default(), &request)
        .result
        .expect("the role is planned")
        .plan
}

#[test]
fn test_a_folder_with_one_role_one_profile_and_one_bundle_gives_the_roles_fragments() {
    let dir = TestDir::new("library-step-0");
    let app = project(dir.path());
    let library = open(&app, &dir.path().join("home"));

    let got = plan(&library, "scribe");

    assert_eq!(got.profiles, vec!["writing".to_string()]);
    assert_eq!(got.fragments.len(), 2, "{:?}", got.fragments);
    assert!(
        got.fragments.iter().any(|f| f.ends_with("tone")),
        "{:?}",
        got.fragments
    );
    assert!(
        got.fragments.iter().any(|f| f.ends_with("rules")),
        "{:?}",
        got.fragments
    );
    assert!(
        got.context.contains("TONE-BODY: plain words."),
        "{}",
        got.context
    );
    assert!(
        got.context.contains("RULES-BODY: one claim a sentence."),
        "{}",
        got.context
    );
}

#[test]
fn test_an_edited_fragment_counts_at_the_next_read() {
    let dir = TestDir::new("library-step-0-edit");
    let app = project(dir.path());
    let first = plan(&open(&app, &dir.path().join("home")), "scribe");
    assert!(first.context.contains("TONE-BODY"));

    put(
        fs().as_ref(),
        &app.join("content/bundles/v2/project/fragments/tone.md"),
        "TONE-BODY-EDITED\n",
    );
    let second = plan(&open(&app, &dir.path().join("home")), "scribe");

    assert!(
        second.context.contains("TONE-BODY-EDITED"),
        "{}",
        second.context
    );
    assert!(
        !second.context.contains("plain words"),
        "{}",
        second.context
    );
}
