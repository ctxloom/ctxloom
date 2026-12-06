//! Ported from Go's `internal/adapters/configload` tests (`findappdir_test.go`,
//! `layering_test.go`) at 860336c4e.

use file_system::{Perms, Rooted};
use os::Mode;

use coded_diagnostic::Diagnostic;
use ctxloom_ports::Failure;

use super::*;

/// `path`, absolute and spelled the unix way (`/work/proj`), as this host
/// spells it (`C:\work\proj` on Windows): what the adapter is handed and
/// shows back. The fixtures' own writes may stay unix-spelled, since the
/// rooted filesystem re-roots both spellings at one place.
fn at(path: &str) -> String {
    os::host().flavor().from_top(path)
}

/// The mode a file or directory made with `bits` reads back with: those
/// bits where the host keeps modes; none on Windows, which keeps none.
fn kept(bits: u32) -> Option<Mode> {
    (os::host().flavor() == os::Flavor::Unix).then(|| Mode::from_bits(bits))
}

fn rooted() -> Arc<Rooted> {
    Arc::new(Rooted::temp().expect("a temporary root"))
}

fn dir(fs: &Rooted, path: &str) {
    fs.create_dir_all(Path::new(path), Mode::from_bits(0o755))
        .unwrap();
}

fn file(fs: &Rooted, path: &str, text: &str) {
    dir(fs, Path::new(path).parent().unwrap().to_str().unwrap());
    fs.write_atomic(
        Path::new(path),
        text.as_bytes(),
        Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
}

fn around(root_env: Option<&str>, cwd: &str) -> Surroundings {
    Surroundings {
        root_env: root_env.map(ToString::to_string),
        cwd: PathBuf::from(cwd),
        home: PathBuf::from(at("/home/u/.ctxloom")),
        user_home: None,
        root_pinned: false,
        temp_root: PathBuf::from("/tmp"),
    }
}

// findappdir_test.go: TestFindAppDirCtxloomRoot / resolves_under_valid_root_without_creating_it
#[test]
fn test_a_valid_ctxloom_root_names_the_project_and_nothing_is_created() {
    let fs = rooted();
    dir(&fs, "/work/proj");
    let found = find_app_dir(&*fs, &around(Some("/work/proj"), "/elsewhere"));
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    assert_eq!(
        found.source,
        Source::Project,
        "a named root resolves as a project, not the home fallback"
    );
    assert!(
        !fs.exists(Path::new("/work/proj/.ctxloom")).unwrap(),
        "resolving config is a read: whatever first writes there makes it"
    );
}

// j002200: an engine placed in a checkout of its own works outside the
// project, in a tree holding the project's TRACKED `.ctxloom` (its config,
// never its id, sessions or cache). The launch names the live project as
// CTXLOOM_ROOT, and that, not the checkout's `.ctxloom` the walk would find
// first, is the project its hooks and the agent's `ctxloom` calls resolve.
#[test]
fn test_ctxloom_root_names_the_project_over_the_checkout_the_engine_works_in() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    let checkout = "/home/u/.ctxloom/worktrees/calm-otter/amber-swift-owl/reviewer";
    file(
        &fs,
        &format!("{checkout}/.ctxloom/config.yaml"),
        "schema_version: 1\n",
    );
    let found = find_app_dir(&*fs, &around(Some("/work/proj"), checkout));
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    assert_eq!(found.source, Source::Project);
    let walked = find_app_dir(&*fs, &around(None, checkout));
    assert_eq!(
        walked.path,
        Path::new(checkout).join(".ctxloom"),
        "without it, the checkout"
    );
}

// findappdir_test.go: invalid_root_falls_through_and_creates_nothing
#[test]
fn test_an_invalid_ctxloom_root_is_ignored_and_said() {
    let fs = rooted();
    let found = find_app_dir(&*fs, &around(Some("/work/missing"), "/elsewhere"));
    assert_ne!(found.path, Path::new("/work/missing/.ctxloom"));
    assert_eq!(found.ignored_root.as_deref(), Some("/work/missing"));
    assert!(!fs.exists(Path::new("/work/missing")).unwrap());
    // An empty CTXLOOM_ROOT is unset: nothing to say.
    let empty = find_app_dir(&*fs, &around(Some(""), "/elsewhere"));
    assert_eq!(empty.ignored_root, None);
}

// appdir.go walkUpForAppDir: the nearest .ctxloom up from the working directory
#[test]
fn test_the_project_is_the_nearest_ctxloom_up_from_the_working_directory() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    dir(&fs, "/work/proj/sub/deeper");
    let found = find_app_dir(&*fs, &around(None, "/work/proj/sub/deeper"));
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    assert_eq!(found.source, Source::Project);
    // A .ctxloom that is a file is no app dir.
    let fs = rooted();
    file(&fs, "/work/proj/.ctxloom", "a file");
    dir(&fs, "/work/proj/sub");
    let found = find_app_dir(&*fs, &around(None, "/work/proj/sub"));
    assert_eq!(found.source, Source::Home);
}

// findappdir_test.go: TestFindAppDirBareTempDirDoesNotEscapeToSharedTempRoot:
// the walk stops at the temporary directory, whose own .ctxloom (shared
// scratch space) is never a project's
#[test]
fn test_the_walk_up_stops_at_the_temporary_directory() {
    let fs = rooted();
    dir(&fs, "/tmp/.ctxloom");
    dir(&fs, "/tmp/work/bare");
    let found = find_app_dir(&*fs, &around(None, "/tmp/work/bare"));
    assert_ne!(
        found.path,
        Path::new("/tmp/.ctxloom"),
        "the shared temp root's .ctxloom is no project's"
    );
    assert_eq!(found.source, Source::Home);
    assert_eq!(found.path, Path::new(&at("/home/u/.ctxloom")));
}

/// The daemon root elsewhere (`CTXLOOM_DATA_DIR`), the user's own home `/home/u`.
fn around_user_home(root_env: Option<&str>, cwd: &str) -> Surroundings {
    Surroundings {
        home: PathBuf::from(at("/home/u/.ctxloom-rs/.ctxloom")),
        user_home: Some(PathBuf::from(at("/home/u"))),
        ..around(root_env, cwd)
    }
}

// The walk outside git climbs to the user's home, whose `.ctxloom` is the
// user's own (config, store of other projects) and never a project's.
#[test]
fn test_the_walk_never_adopts_the_users_home_ctxloom_as_a_project() {
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom");
    dir(&fs, "/home/u/newproj");
    let found = find_app_dir(&*fs, &around_user_home(None, &at("/home/u/newproj")));
    assert_eq!(found.source, Source::Home, "no project is found");
}

// `--root` bare is `CTXLOOM_ROOT` naming the user's home: the explicit ask.
#[test]
fn test_ctxloom_root_naming_the_users_home_makes_it_the_project() {
    let fs = rooted();
    dir(&fs, "/home/u/newproj");
    let found = find_app_dir(
        &*fs,
        &around_user_home(Some(&at("/home/u")), &at("/home/u/newproj")),
    );
    assert_eq!(found.source, Source::Project);
    assert_eq!(found.path, Path::new(&at("/home/u")).join(".ctxloom"));
}

// Nor the daemon root's: `CTXLOOM_DATA_DIR` names a directory whose `.ctxloom`
// holds the store, never a project's.
#[test]
fn test_the_walk_never_adopts_the_daemon_roots_ctxloom_as_a_project() {
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom-rs/.ctxloom");
    dir(&fs, "/home/u/.ctxloom-rs/sub");
    let found = find_app_dir(
        &*fs,
        &around_user_home(None, &at("/home/u/.ctxloom-rs/sub")),
    );
    assert_eq!(found.source, Source::Home);
}

// A `.ctxloom` of a directory below the user's home is a project as ever.
#[test]
fn test_a_ctxloom_below_the_users_home_is_still_found() {
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom");
    dir(&fs, "/home/u/work/.ctxloom");
    dir(&fs, "/home/u/work/sub");
    let found = find_app_dir(&*fs, &around_user_home(None, &at("/home/u/work/sub")));
    assert_eq!(found.source, Source::Project);
    assert_eq!(found.path, Path::new(&at("/home/u/work")).join(".ctxloom"));
}

// findappdir_test.go: TestLoad_EmptyHomeNonRepoCwd_CreatesNothing: the home
// fallback is the app dir, and finding it leaves no trace
#[test]
fn test_with_no_project_the_home_is_the_app_dir_and_nothing_is_created() {
    let fs = rooted();
    dir(&fs, "/work/bare");
    let found = find_app_dir(&*fs, &around(None, "/work/bare"));
    assert_eq!(
        found,
        AppDir {
            path: PathBuf::from(at("/home/u/.ctxloom")),
            source: Source::Home,
            ignored_root: None
        }
    );
    assert!(!fs.exists(Path::new("/home/u")).unwrap());
}

fn files_of(fs: Arc<Rooted>, app: AppDir) -> ConfigFilesFs {
    ConfigFilesFs::new(fs, app, Path::new(&at("/home/u/.ctxloom")))
}

fn project_app() -> AppDir {
    AppDir {
        path: PathBuf::from(at("/work/proj/.ctxloom")),
        source: Source::Project,
        ignored_root: None,
    }
}

// layering_test.go: TestLoad_ProjectInheritsHomeKeys: the layers are the
// home's, then the project's
#[test]
fn test_the_layers_are_the_homes_then_the_projects() {
    let fs = rooted();
    file(
        &fs,
        "/home/u/.ctxloom/config.yaml",
        "schema_version: 8\neditor:\n  command: home\n",
    );
    file(
        &fs,
        "/work/proj/.ctxloom/config.yaml",
        "schema_version: 8\nworkspace: worktree\n",
    );
    let layers = files_of(fs, project_app()).layers().unwrap();
    let paths: Vec<&str> = layers.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            at("/home/u/.ctxloom/config.yaml"),
            at("/work/proj/.ctxloom/config.yaml")
        ]
    );
    assert!(layers[0].text.contains("command: home"));
    assert!(layers[1].text.contains("workspace: worktree"));
}

// loadConfigLayer: a layer that is not there contributes nothing
#[test]
fn test_a_layer_that_is_not_there_is_left_out() {
    let fs = rooted();
    file(
        &fs,
        "/work/proj/.ctxloom/config.yaml",
        "schema_version: 8\n",
    );
    let layers = files_of(fs.clone(), project_app()).layers().unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].path, at("/work/proj/.ctxloom/config.yaml"));
    let none = files_of(rooted(), project_app()).layers().unwrap();
    assert!(none.is_empty());
}

// layering_test.go: TestLoad_NoProjectFound_HomeIsSingleSource and
// TestResolveConfigLayerPaths_DedupsWhenHomeEqualsProject
#[test]
fn test_with_no_project_the_home_is_the_only_layer_and_never_twice() {
    let fs = rooted();
    file(&fs, "/home/u/.ctxloom/config.yaml", "schema_version: 8\n");
    let home_app = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom")),
        source: Source::Home,
        ignored_root: None,
    };
    let layers = files_of(fs.clone(), home_app).layers().unwrap();
    assert_eq!(layers.len(), 1);
    // A project whose app dir IS the home's: one file, one layer.
    let same = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom")),
        source: Source::Project,
        ignored_root: None,
    };
    assert_eq!(files_of(fs, same).layers().unwrap().len(), 1);
}

// layers.go: the app dir shown
#[test]
fn test_the_app_dir_is_shown_as_found() {
    assert_eq!(
        files_of(rooted(), project_app()).app_dir(),
        at("/work/proj/.ctxloom")
    );
}

// a config that is not text is refused naming it
#[test]
fn test_a_config_that_is_not_text_is_refused_naming_it() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    fs.write_atomic(
        Path::new("/work/proj/.ctxloom/config.yaml"),
        &[0xff, 0xfe, 0x00],
        Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    let err = files_of(fs, project_app()).layers().expect_err("not UTF-8");
    assert_eq!(err.code(), "config-files-not-text");
}

// layering_test.go: a CTXLOOM_ROOT that named nothing is said, by what it
// said; with none to say there is nothing to say.
#[test]
fn test_the_ignored_root_is_reported_as_found() {
    let ignored = AppDir {
        ignored_root: Some("/nowhere".to_string()),
        ..project_app()
    };
    assert_eq!(
        files_of(rooted(), ignored).ignored_root().as_deref(),
        Some("/nowhere")
    );
    assert_eq!(files_of(rooted(), project_app()).ignored_root(), None);
}

// loadConfigLayer: a file that is there and cannot be read is an error naming
// it and the OS's words, not a layer left out.
#[test]
fn test_a_config_that_cannot_be_read_is_refused_with_the_systems_words() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom/config.yaml");
    let err = files_of(fs, project_app())
        .layers()
        .expect_err("a directory is no file");
    assert_eq!(err.code(), "config-files-read");
    let args = err.args();
    assert_eq!(args[0].0, "path");
    assert_eq!(args[1].0, "ext_err_txt");
    assert!(err.to_string().contains("config-files-read"));
}

// The errors say their code and their args.
#[test]
fn test_the_errors_carry_their_args_and_their_samples_are_all_of_them() {
    let read = ConfigFileError::Read {
        path: "/p".to_string(),
        detail: "denied".to_string(),
    };
    assert_eq!(read.args().len(), 2);
    assert!(read.to_string().contains("config-files-read"));
    let not_text = ConfigFileError::NotText {
        path: "/p".to_string(),
    };
    assert_eq!(not_text.args().len(), 1);
    assert!(not_text.to_string().contains("config-files-not-text"));
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "config-files-read",
            "config-files-not-text",
            "config-files-write",
            "config-files-secret-file-read",
            "config-files-secret-file-not-text",
            "config-files-secret-file-too-large",
            "config-files-secret-file-not-absolute",
            "config-files-secret-file-no-home"
        ]
    );
}

// ---------------------------------------------------------------- the write side (S2)

#[test]
fn test_each_layers_file_is_where_it_is_shown() {
    let files = files_of(rooted(), project_app());
    assert_eq!(
        files.layer_path(Scope::Project),
        at("/work/proj/.ctxloom/config.yaml")
    );
    assert_eq!(
        files.layer_path(Scope::Home),
        at("/home/u/.ctxloom/config.yaml")
    );
    // With no project there is one file for both.
    let home_only = files_of(
        rooted(),
        AppDir {
            path: PathBuf::from(at("/home/u/.ctxloom")),
            source: Source::Home,
            ignored_root: None,
        },
    );
    assert_eq!(
        home_only.layer_path(Scope::Project),
        at("/home/u/.ctxloom/config.yaml")
    );
    assert_eq!(
        home_only.layer_path(Scope::Home),
        at("/home/u/.ctxloom/config.yaml")
    );
}

#[test]
fn test_a_layer_is_read_by_scope_and_none_where_it_is_not_there() {
    let fs = rooted();
    file(&fs, "/home/u/.ctxloom/config.yaml", "home: 1\n");
    let files = files_of(fs, project_app());
    assert_eq!(
        files.layer(Scope::Home).unwrap(),
        Some(LayerText {
            path: at("/home/u/.ctxloom/config.yaml"),
            text: "home: 1\n".to_string()
        })
    );
    assert_eq!(files.layer(Scope::Project).unwrap(), None);
}

#[test]
fn test_a_layer_that_is_not_text_or_cannot_be_read_is_refused() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    fs.write_atomic(
        Path::new("/work/proj/.ctxloom/config.yaml"),
        &[0xff, 0xfe, 0x00],
        Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    dir(&fs, "/home/u/.ctxloom/config.yaml");
    let files = files_of(fs, project_app());
    assert_eq!(
        files.layer(Scope::Project).unwrap_err().code(),
        "config-files-not-text"
    );
    assert_eq!(
        files.layer(Scope::Home).unwrap_err().code(),
        "config-files-read"
    );
}

#[test]
fn test_a_layer_is_written_whole_and_its_directory_made() {
    let fs = rooted();
    let files = files_of(fs.clone(), project_app());
    files
        .write_layer(Scope::Project, "schema_version: 8\n")
        .unwrap();
    assert_eq!(
        fs.read(Path::new("/work/proj/.ctxloom/config.yaml"))
            .unwrap(),
        b"schema_version: 8\n"
    );
    assert_eq!(
        fs.metadata(Path::new("/work/proj/.ctxloom/config.yaml"))
            .unwrap()
            .mode,
        kept(0o644)
    );
    files.write_layer(Scope::Project, "x: 1\n").unwrap();
    assert_eq!(
        fs.read(Path::new("/work/proj/.ctxloom/config.yaml"))
            .unwrap(),
        b"x: 1\n"
    );
    let names: Vec<String> = fs
        .read_dir(Path::new("/work/proj/.ctxloom"))
        .unwrap()
        .into_iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["config.yaml"], "no temporary file is left");
}

#[test]
fn test_the_home_layer_is_written_in_the_home_and_the_projects_is_left_alone() {
    let fs = rooted();
    file(&fs, "/work/proj/.ctxloom/config.yaml", "project: 1\n");
    let files = files_of(fs.clone(), project_app());
    files
        .write_layer(Scope::Home, "companions:\n  - acme\n")
        .unwrap();
    assert_eq!(
        fs.read(Path::new("/home/u/.ctxloom/config.yaml")).unwrap(),
        b"companions:\n  - acme\n"
    );
    assert_eq!(
        fs.read(Path::new("/work/proj/.ctxloom/config.yaml"))
            .unwrap(),
        b"project: 1\n"
    );
}

#[test]
fn test_a_rewrite_keeps_the_mode_the_file_had() {
    let fs = rooted();
    file(&fs, "/work/proj/.ctxloom/config.yaml", "a: 1\n");
    fs.set_permissions(
        Path::new("/work/proj/.ctxloom/config.yaml"),
        Mode::from_bits(0o600),
    )
    .unwrap();
    files_of(fs.clone(), project_app())
        .write_layer(Scope::Project, "a: 2\n")
        .unwrap();
    assert_eq!(
        fs.metadata(Path::new("/work/proj/.ctxloom/config.yaml"))
            .unwrap()
            .mode,
        kept(0o600)
    );
}

#[test]
fn test_a_layer_that_cannot_be_written_is_refused_with_the_systems_words() {
    let fs = rooted();
    // A directory where the file would go.
    dir(&fs, "/work/proj/.ctxloom/config.yaml");
    let err = files_of(fs, project_app())
        .write_layer(Scope::Project, "a: 1\n")
        .unwrap_err();
    assert_eq!(err.code(), "config-files-write");
    assert_eq!(err.args()[0].0, "path");
    assert_eq!(err.args()[1].0, "ext_err_txt");
}

// ---------------------------------------------------------------- the scaffold (S2)

fn scaffold() -> (Arc<Rooted>, ScaffoldFs) {
    let fs = rooted();
    dir(&fs, "/work/proj");
    let scaffold = ScaffoldFs::new(fs.clone(), Path::new(&at("/work/proj")));
    (fs, scaffold)
}

// Step 10c U5: a scaffold file is read back as it is, and one not there is
// none, never an error.
#[test]
fn test_a_scaffold_file_reads_back_and_one_not_there_is_none() {
    let (_fs, scaffold) = scaffold();
    assert_eq!(scaffold.read(".gitignore").unwrap(), None);
    scaffold
        .write(&[Put::file(".gitignore", "/cache\n")])
        .unwrap();
    assert_eq!(
        scaffold.read(".gitignore").unwrap().as_deref(),
        Some(&b"/cache\n"[..])
    );
    assert!(scaffold.read("../escape").is_err());
}

// cli/init.go resolveAppDir(false): under the working directory
#[test]
fn test_a_new_project_is_made_under_the_working_directory() {
    let (_fs, scaffold) = scaffold();
    assert_eq!(scaffold.app_dir(), at("/work/proj/.ctxloom"));
}

#[test]
fn test_the_scaffold_writes_its_files_and_their_directories() {
    let (fs, scaffold) = scaffold();
    assert!(!scaffold.exists("config.yaml").unwrap());
    scaffold
        .write(&[
            Put::file("config.yaml", "schema_version: 8\n"),
            Put::file("content/bundles/v2/project/bundle.yaml", "b"),
        ])
        .unwrap();
    assert!(scaffold.exists("config.yaml").unwrap());
    assert!(scaffold.exists("content/bundles/v2/project").unwrap());
    assert!(!scaffold.exists("remotes.yaml").unwrap());
    assert_eq!(
        fs.read(Path::new(
            "/work/proj/.ctxloom/content/bundles/v2/project/bundle.yaml"
        ))
        .unwrap(),
        b"b"
    );
    let meta = fs
        .metadata(Path::new("/work/proj/.ctxloom/config.yaml"))
        .unwrap();
    assert_eq!(meta.mode, kept(0o644));
    assert_eq!(
        fs.metadata(Path::new("/work/proj/.ctxloom")).unwrap().mode,
        kept(0o755)
    );
}

#[test]
fn test_the_scaffold_refuses_a_path_that_leaves_the_project() {
    let (fs, scaffold) = scaffold();
    for bad in [
        "../x",
        "/abs",
        "a/../../b",
        "",
        ".",
        "a//b",
        "./a",
        "a/./b",
        "a\0b",
        "..",
    ] {
        let err = scaffold
            .write(&[Put::file("ok", "1"), Put::file(bad, "evil")])
            .unwrap_err();
        assert_eq!(err.code(), "config-files-write", "{bad:?}");
    }
    assert!(!fs.exists(Path::new("/work/proj/.ctxloom/ok")).unwrap());
    assert!(scaffold.exists("../x").is_err());
    for bad in ["", "/abs", "a\0b", "a//b", "a/./b", "a/../b"] {
        assert!(scaffold.exists(bad).is_err(), "{bad:?}");
    }
    assert!(scaffold.exists("fine/path").is_ok());
}

#[test]
fn test_the_scaffold_names_the_systems_words_when_it_cannot_write() {
    let (fs, scaffold) = scaffold();
    dir(&fs, "/work/proj/.ctxloom/config.yaml");
    let err = scaffold
        .write(&[Put::file("config.yaml", "a")])
        .unwrap_err();
    assert_eq!(err.code(), "config-files-write");
    assert_eq!(err.args()[1].0, "ext_err_txt");
}

// ---------------------------------------------------------------- characterization
//
// Pinned before the root rule may move (A0): every branch of finding the app
// dir, and what it carries along.

#[test]
fn test_a_valid_root_beats_a_nearer_app_dir() {
    let fs = rooted();
    dir(&fs, "/named");
    dir(&fs, "/work/proj/.ctxloom");
    let found = find_app_dir(&*fs, &around(Some("/named"), "/work/proj"));
    assert_eq!(found.path, Path::new("/named/.ctxloom"));
    assert_eq!(found.source, Source::Project);
    assert_eq!(found.ignored_root, None);
}

#[test]
fn test_a_root_that_is_a_file_is_ignored_as_one_that_is_missing() {
    let fs = rooted();
    file(&fs, "/a-file", "x");
    let found = find_app_dir(&*fs, &around(Some("/a-file"), "/elsewhere"));
    assert_eq!(found.ignored_root.as_deref(), Some("/a-file"));
    assert_eq!(found.source, Source::Home);
    // a relative name that is no directory is ignored the same way
    let found = find_app_dir(&*fs, &around(Some("rel/none"), "/elsewhere"));
    assert_eq!(found.ignored_root.as_deref(), Some("rel/none"));
}

#[test]
fn test_an_ignored_root_is_carried_to_a_project_found_by_walking_and_to_the_home() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    let walked = find_app_dir(&*fs, &around(Some("/missing"), "/work/proj/sub"));
    assert_eq!(
        walked,
        AppDir {
            path: PathBuf::from("/work/proj/.ctxloom"),
            source: Source::Project,
            ignored_root: Some("/missing".to_string()),
        }
    );
    let home = find_app_dir(&*fs, &around(Some("/missing"), "/bare"));
    assert_eq!(
        home,
        AppDir {
            path: PathBuf::from(at("/home/u/.ctxloom")),
            source: Source::Home,
            ignored_root: Some("/missing".to_string()),
        }
    );
}

#[test]
fn test_the_nearest_app_dir_wins_and_the_working_directory_counts() {
    let fs = rooted();
    dir(&fs, "/work/.ctxloom");
    dir(&fs, "/work/proj/.ctxloom");
    dir(&fs, "/work/proj/sub/.ctxloom");
    let found = find_app_dir(&*fs, &around(None, "/work/proj/sub"));
    assert_eq!(found.path, Path::new("/work/proj/sub/.ctxloom"));
    let found = find_app_dir(&*fs, &around(None, "/work/proj/sub/deeper"));
    assert_eq!(found.path, Path::new("/work/proj/sub/.ctxloom"));
}

#[test]
fn test_the_walk_stops_at_the_temporary_directory_itself_and_below_it_only() {
    let fs = rooted();
    dir(&fs, "/tmp/.ctxloom");
    // standing in the temp dir: its own app dir is not a project's
    let found = find_app_dir(&*fs, &around(None, "/tmp"));
    assert_eq!(found.source, Source::Home);
    // a project below it is found, though the temp dir has one too
    dir(&fs, "/tmp/p/.ctxloom");
    let found = find_app_dir(&*fs, &around(None, "/tmp/p/deep"));
    assert_eq!(found.path, Path::new("/tmp/p/.ctxloom"));
    // the temp dir's spelling does not matter
    let mut spelled = around(None, "/tmp/work");
    spelled.temp_root = PathBuf::from("/tmp/");
    assert_eq!(find_app_dir(&*fs, &spelled).source, Source::Home);
    // nor does a spelling that names it only once resolved (Windows' short
    // and long names of one directory; here a `..`, and a link to it)
    dir(&fs, "/tmp/sub");
    let mut spelled = around(None, "/tmp/work");
    spelled.temp_root = PathBuf::from("/tmp/sub/..");
    assert_eq!(find_app_dir(&*fs, &spelled).source, Source::Home);
    fs.symlink_dir(Path::new("/tmp"), Path::new("/temp-link"))
        .unwrap();
    let mut linked = around(None, "/tmp/work");
    linked.temp_root = PathBuf::from("/temp-link");
    assert_eq!(find_app_dir(&*fs, &linked).source, Source::Home);
}

#[test]
fn test_the_walk_never_adopts_the_daemon_roots_ctxloom_when_it_is_the_users_home() {
    // Owner ruling 2026-11-22 (reversing Go's walk, which stopped only at the
    // temp directory): the home's `.ctxloom` is the daemon root's here (no
    // `CTXLOOM_DATA_DIR`), the store's and the home config layer's, never a
    // project's. Only `CTXLOOM_ROOT` / `--root` makes it one.
    // (The tests use an in-memory fs, and the wiring's real-fs tests give
    // themselves a HOME and walk no further than the temp directory.)
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom");
    dir(&fs, "/home/u/code/x");
    let found = find_app_dir(&*fs, &around(None, "/home/u/code/x"));
    assert_eq!(found.path, Path::new(&at("/home/u/.ctxloom")));
    assert_eq!(found.source, Source::Home);
}

#[test]
fn test_an_empty_root_is_unset_and_a_root_only_counts_as_a_directory() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    let found = find_app_dir(&*fs, &around(Some(""), "/work/proj"));
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    assert_eq!(found.ignored_root, None);
}

#[test]
fn test_the_names_of_the_app_dir_and_its_config_file() {
    assert_eq!(APP_DIR_NAME, ".ctxloom");
    assert_eq!(CONFIG_FILE_NAME, "config.yaml");
}

// ruling 46: the loader must tell the project's layer from the home's. It is
// the project's file only when there is a project and it is not the home's.
#[test]
fn test_the_project_layer_is_named_only_when_it_is_a_file_apart_from_the_homes() {
    let fs = rooted();
    assert_eq!(
        files_of(fs.clone(), project_app()).project_layer_path(),
        Some(at("/work/proj/.ctxloom/config.yaml"))
    );
    let home_app = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom")),
        source: Source::Home,
        ignored_root: None,
    };
    assert_eq!(files_of(fs.clone(), home_app).project_layer_path(), None);
    let same = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom")),
        source: Source::Project,
        ignored_root: None,
    };
    assert_eq!(files_of(fs, same).project_layer_path(), None);
}

// Step 10c U6: the scaffold is new while its `.ctxloom` is not there; once
// anything is written there it is not.
#[test]
fn test_a_scaffold_is_new_until_its_directory_is_there() {
    let (_fs, scaffold) = scaffold();
    assert!(scaffold.is_new().unwrap());
    scaffold
        .write(&[Put::file("config.yaml", "schema_version: 9\n")])
        .unwrap();
    assert!(!scaffold.is_new().unwrap());
}

// Owner ruling 2026-11-20: the walk up stops at the first git root. A
// directory in a nested repository never adopts an enclosing `.ctxloom`.
#[test]
fn test_a_nested_repository_never_adopts_an_enclosing_project() {
    let fs = rooted();
    dir(&fs, "/work/outer/.ctxloom");
    dir(&fs, "/work/outer/.git");
    dir(&fs, "/work/outer/inner/.git");
    dir(&fs, "/work/outer/inner/src");
    let found = find_app_dir(&*fs, &around(None, "/work/outer/inner/src"));
    assert_eq!(found.source, Source::Home);
    assert_eq!(found.path, Path::new(&at("/home/u/.ctxloom")));
    // The inner repository's own project is its.
    dir(&fs, "/work/outer/inner/.ctxloom");
    let found = find_app_dir(&*fs, &around(None, "/work/outer/inner/src"));
    assert_eq!(found.path, Path::new("/work/outer/inner/.ctxloom"));
    assert_eq!(found.source, Source::Project);
}

#[test]
fn test_a_git_file_marks_a_root_as_a_worktrees_does() {
    let fs = rooted();
    dir(&fs, "/work/outer/.ctxloom");
    file(&fs, "/work/outer/wt/.git", "gitdir: /elsewhere");
    dir(&fs, "/work/outer/wt/sub");
    let found = find_app_dir(&*fs, &around(None, "/work/outer/wt/sub"));
    assert_eq!(found.source, Source::Home);
    // A scratch checkout holding the tracked `.ctxloom` resolves to its own.
    dir(&fs, "/work/outer/wt/.ctxloom");
    let found = find_app_dir(&*fs, &around(None, "/work/outer/wt/sub"));
    assert_eq!(found.path, Path::new("/work/outer/wt/.ctxloom"));
    assert_eq!(found.source, Source::Project);
}

#[test]
fn test_a_repository_root_holding_the_project_is_the_project() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    dir(&fs, "/work/proj/.git");
    dir(&fs, "/work/proj/sub");
    let found = find_app_dir(&*fs, &around(None, "/work/proj/sub"));
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    // Outside any repository the walk is as before.
    let fs = rooted();
    dir(&fs, "/work/plain/.ctxloom");
    dir(&fs, "/work/plain/a/b");
    let found = find_app_dir(&*fs, &around(None, "/work/plain/a/b"));
    assert_eq!(found.path, Path::new("/work/plain/.ctxloom"));
}

// Owner ruling 2026-11-29, "cwd wins across git roots": CTXLOOM_ROOT applies
// only where the working directory is inside it or in a worktree of its
// repository; a directory in another repository resolves from itself.
#[test]
fn test_a_working_directory_inside_ctxloom_root_resolves_it() {
    let fs = rooted();
    dir(&fs, "/work/proj/.git");
    dir(&fs, "/work/proj/.ctxloom");
    dir(&fs, "/work/proj/a/b");
    let found = find_app_dir(&*fs, &around(Some("/work/proj"), "/work/proj/a/b"));
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    assert_eq!(
        root_overridden(&*fs, &around(Some("/work/proj"), "/work/proj/a/b")),
        None
    );
}

#[test]
fn test_a_working_directory_in_a_worktree_of_ctxloom_roots_repository_resolves_it() {
    let fs = rooted();
    dir(&fs, "/work/proj/.git/worktrees/scratch");
    dir(&fs, "/work/proj/.ctxloom");
    file(
        &fs,
        "/work/proj/.git/worktrees/scratch/commondir",
        "../..\n",
    );
    file(
        &fs,
        "/scratch/wt/.git",
        "gitdir: /work/proj/.git/worktrees/scratch\n",
    );
    dir(&fs, "/scratch/wt/sub");
    // The checkout holds the tracked `.ctxloom`; CTXLOOM_ROOT still names the live one.
    dir(&fs, "/scratch/wt/.ctxloom");
    let surroundings = around(Some("/work/proj"), "/scratch/wt/sub");
    let found = find_app_dir(&*fs, &surroundings);
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    assert_eq!(root_overridden(&*fs, &surroundings), None);
}

#[test]
fn test_a_working_directory_in_another_repository_resolves_that_repository() {
    let fs = rooted();
    dir(&fs, "/work/proj/.git");
    dir(&fs, "/work/proj/.ctxloom");
    dir(&fs, "/work/other/.git");
    dir(&fs, "/work/other/.ctxloom");
    dir(&fs, "/work/other/sub");
    let surroundings = around(Some("/work/proj"), "/work/other/sub");
    let found = find_app_dir(&*fs, &surroundings);
    assert_eq!(found.path, Path::new("/work/other/.ctxloom"));
    assert_eq!(
        root_overridden(&*fs, &surroundings),
        Some(RootOverride {
            ctxloom_root: PathBuf::from("/work/proj"),
            cwd_repository: PathBuf::from("/work/other"),
        })
    );
    // A root named on purpose (`--root`) is not given way.
    let pinned = Surroundings {
        root_pinned: true,
        ..surroundings
    };
    assert_eq!(root_overridden(&*fs, &pinned), None);
    assert_eq!(
        find_app_dir(&*fs, &pinned).path,
        Path::new("/work/proj/.ctxloom")
    );
}

#[test]
fn test_a_working_directory_outside_any_repository_resolves_ctxloom_root() {
    let fs = rooted();
    dir(&fs, "/named");
    dir(&fs, "/work/plain");
    let surroundings = around(Some("/named"), "/work/plain");
    assert_eq!(
        find_app_dir(&*fs, &surroundings).path,
        Path::new("/named/.ctxloom")
    );
    assert_eq!(root_overridden(&*fs, &surroundings), None);
}

// ---- the project's `.env`: read only, from the live project's root ----

fn dotenv_files(fs: &Arc<Rooted>, root: &str) -> ConfigFilesFs {
    files_of(
        fs.clone(),
        AppDir {
            path: PathBuf::from(at(root)).join(".ctxloom"),
            source: Source::Project,
            ignored_root: None,
        },
    )
}

#[test]
fn test_the_projects_dotenv_is_its_roots_file_read_whole() {
    let fs = rooted();
    file(&fs, "/work/proj/.env", "A=1\nB=two\n");
    let got = dotenv_files(&fs, "/work/proj").project_dotenv(true);
    assert_eq!(got, ProjectDotenvText::Text("A=1\nB=two\n".to_string()));
    // read only: nothing written, nothing else made
    assert_eq!(
        fs.read(Path::new("/work/proj/.env")).unwrap(),
        b"A=1\nB=two\n"
    );
}

#[test]
fn test_no_file_a_directory_a_big_file_or_no_project_is_no_dotenv() {
    let fs = rooted();
    dir(&fs, "/work/proj");
    assert_eq!(
        dotenv_files(&fs, "/work/proj").project_dotenv(true),
        ProjectDotenvText::Absent
    );
    dir(&fs, "/work/proj/.env");
    assert_eq!(
        dotenv_files(&fs, "/work/proj").project_dotenv(true),
        ProjectDotenvText::Absent,
        "not a regular file"
    );
    fs.remove_dir_all(Path::new("/work/proj/.env")).unwrap();
    file(&fs, "/work/proj/.env", &"A=1\n".repeat(20_000));
    assert_eq!(
        dotenv_files(&fs, "/work/proj").project_dotenv(true),
        ProjectDotenvText::Absent,
        "over 64 KiB"
    );
    // no project: the home is the app dir
    let home = ConfigFilesFs::new(
        fs.clone(),
        AppDir {
            path: PathBuf::from(at("/home/u/.ctxloom")),
            source: Source::Home,
            ignored_root: None,
        },
        Path::new(&at("/home/u/.ctxloom")),
    );
    file(&fs, "/home/u/.env", "HOME_ONLY=1\n");
    assert_eq!(
        home.project_dotenv(true),
        ProjectDotenvText::Absent,
        "never ~/.env"
    );
}

#[test]
fn test_a_text_that_is_not_utf8_is_no_dotenv() {
    let fs = rooted();
    dir(&fs, "/work/proj");
    fs.write_atomic(
        Path::new("/work/proj/.env"),
        &[0xff, 0xfe, b'A', b'='],
        Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    assert_eq!(
        dotenv_files(&fs, "/work/proj").project_dotenv(true),
        ProjectDotenvText::Absent
    );
}

#[test]
fn test_a_linked_worktree_reads_its_primary_checkouts_file() {
    let fs = rooted();
    file(&fs, "/work/main/.env", "LIVE=primary\n");
    file(&fs, "/work/main/.git/HEAD", "ref: refs/heads/main\n");
    file(&fs, "/work/main/.git/worktrees/wt/commondir", "../..\n");
    file(
        &fs,
        "/work/wt/.git",
        &format!("gitdir: {}\n", at("/work/main/.git/worktrees/wt")),
    );
    dir(&fs, "/work/wt/.ctxloom");
    assert_eq!(
        dotenv_files(&fs, "/work/wt").project_dotenv(true),
        ProjectDotenvText::Text("LIVE=primary\n".to_string())
    );
    // a worktree whose primary has none keeps its own
    fs.remove_file(Path::new("/work/main/.env")).unwrap();
    file(&fs, "/work/wt/.env", "OWN=1\n");
    assert_eq!(
        dotenv_files(&fs, "/work/wt").project_dotenv(true),
        ProjectDotenvText::Text("OWN=1\n".to_string())
    );
}

#[test]
fn test_an_untrusted_project_s_dotenv_is_said_to_be_there_and_never_opened() {
    let fs = rooted();
    file(&fs, "/work/proj/.env", "A=1\n");
    assert_eq!(
        dotenv_files(&fs, "/work/proj").project_dotenv(false),
        ProjectDotenvText::Withheld
    );
    let none = rooted();
    dir(&none, "/work/proj");
    assert_eq!(
        dotenv_files(&none, "/work/proj").project_dotenv(false),
        ProjectDotenvText::Absent
    );
}

// ---- the secret files `${file:PATH}` names: read whole, never shown ----

fn secrets_files(fs: &Arc<Rooted>, user_home: Option<&str>) -> ConfigFilesFs {
    let files = files_of(fs.clone(), project_app());
    match user_home {
        Some(home) => files.with_user_home(Path::new(&at(home))),
        None => files,
    }
}

fn code_of(failure: &Failure) -> String {
    failure.code().to_string()
}

#[test]
fn test_a_secret_file_is_read_whole_and_untrimmed_by_its_absolute_path() {
    let fs = rooted();
    file(&fs, "/run/secrets/tok", "sk-fake\n");
    let got = secrets_files(&fs, None).secret_file(&at("/run/secrets/tok"));
    assert_eq!(got.unwrap(), Some("sk-fake\n".to_string()));
}

#[test]
fn test_a_secret_file_under_the_users_home_reads_through_a_tilde() {
    let fs = rooted();
    file(&fs, "/home/u/.config/tok", "sk-fake");
    let got = secrets_files(&fs, Some("/home/u")).secret_file("~/.config/tok");
    assert_eq!(got.unwrap(), Some("sk-fake".to_string()));
}

#[test]
fn test_a_bare_tilde_slash_names_no_file_and_is_refused_even_with_a_home() {
    let fs = rooted();
    let files = secrets_files(&fs, Some("/home/u"));
    assert_eq!(
        code_of(&files.secret_file("~/").unwrap_err()),
        "config-files-secret-file-not-absolute"
    );
}

#[test]
fn test_a_tilde_with_no_user_home_is_refused_by_code_and_a_relative_path_always() {
    let fs = rooted();
    let files = secrets_files(&fs, None);
    assert_eq!(
        code_of(&files.secret_file("~/tok").unwrap_err()),
        "config-files-secret-file-no-home"
    );
    assert_eq!(
        code_of(&files.secret_file("tok").unwrap_err()),
        "config-files-secret-file-not-absolute"
    );
    assert_eq!(
        code_of(&files.secret_file("../tok").unwrap_err()),
        "config-files-secret-file-not-absolute"
    );
}

#[test]
fn test_a_secret_file_that_is_not_there_is_none() {
    let fs = rooted();
    dir(&fs, "/run/secrets");
    assert_eq!(
        secrets_files(&fs, None)
            .secret_file(&at("/run/secrets/gone"))
            .unwrap(),
        None
    );
}

#[test]
fn test_a_secret_file_that_cannot_be_read_names_its_path_and_never_its_bytes() {
    let fs = rooted();
    // a directory, a file that is not text, a file over the cap
    dir(&fs, "/run/secrets/adir");
    file(&fs, "/run/secrets/bin", "");
    fs.write_atomic(
        Path::new("/run/secrets/bin"),
        b"hunter2\xff\xfe",
        Perms::Exact(Mode::from_bits(0o600)),
    )
    .unwrap();
    file(&fs, "/run/secrets/big", &"x".repeat(70 * 1024));
    let files = secrets_files(&fs, None);
    for (name, code) in [
        ("adir", "config-files-secret-file-read"),
        ("bin", "config-files-secret-file-not-text"),
        ("big", "config-files-secret-file-too-large"),
    ] {
        let path = at(&format!("/run/secrets/{name}"));
        let failure = files.secret_file(&path).unwrap_err();
        assert_eq!(code_of(&failure), code, "{name}");
        let shown = failure.to_string();
        assert!(!shown.contains("hunter2"), "{name}: {shown}");
        assert!(
            failure.args().iter().any(|(k, _)| *k == "path"),
            "{name} names its path"
        );
    }
}
