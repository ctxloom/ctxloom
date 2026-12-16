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

/// A CTXLOOM_ROOT naming an existing directory resolves as the project at its .ctxloom, and
/// resolving is a pure read that creates nothing.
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

/// An engine working in a checkout that tracks its own .ctxloom still resolves the live
/// project named by CTXLOOM_ROOT; without it, the walk finds the checkout's.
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

/// A CTXLOOM_ROOT naming a missing directory is ignored but reported, so the user learns it
/// was dropped; an empty value is simply unset and reports nothing.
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

/// With no root given, the project is the nearest ancestor holding a .ctxloom directory; a
/// .ctxloom that is a plain file does not count.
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

/// The upward walk never adopts the shared temp directory's .ctxloom as a project, falling
/// back to the home.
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
    assert_eq!(found.path, Path::new(&at("/home/u/.ctxloom/library")));
}

/// The daemon root elsewhere (`CTXLOOM_DATA_DIR`), the user's own home `/home/u`.
fn around_user_home(root_env: Option<&str>, cwd: &str) -> Surroundings {
    Surroundings {
        home: PathBuf::from(at("/home/u/.ctxloom-rs/.ctxloom")),
        user_home: Some(PathBuf::from(at("/home/u"))),
        ..around(root_env, cwd)
    }
}

/// The user's home .ctxloom holds their own config and other projects' stores, so the walk
/// never treats it as a project.
#[test]
fn test_the_walk_never_adopts_the_users_home_ctxloom_as_a_project() {
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom");
    dir(&fs, "/home/u/newproj");
    let found = find_app_dir(&*fs, &around_user_home(None, &at("/home/u/newproj")));
    assert_eq!(found.source, Source::Home, "no project is found");
}

/// Explicitly naming the user's home as the root (`--root` bare) is honoured and makes it the
/// project.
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

/// The daemon root's .ctxloom holds the store, so the walk never treats it as a project.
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

/// Excluding the user's home does not hide projects in directories below it.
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

/// With no project anywhere, the home's app dir is used and finding it creates nothing on
/// disk.
#[test]
fn test_with_no_project_the_home_is_the_app_dir_and_nothing_is_created() {
    let fs = rooted();
    dir(&fs, "/work/bare");
    let found = find_app_dir(&*fs, &around(None, "/work/bare"));
    assert_eq!(
        found,
        AppDir {
            path: PathBuf::from(at("/home/u/.ctxloom/library")),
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

/// Config layers come back home first, then project, so the project's values can override the
/// home's.
#[test]
fn test_the_layers_are_the_homes_then_the_projects() {
    let fs = rooted();
    file(
        &fs,
        "/home/u/.ctxloom/library/config.yaml",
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
            at("/home/u/.ctxloom/library/config.yaml"),
            at("/work/proj/.ctxloom/config.yaml")
        ]
    );
    assert!(layers[0].text.contains("command: home"));
    assert!(layers[1].text.contains("workspace: worktree"));
}

/// A config layer whose file is missing contributes nothing instead of failing.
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

/// With no project, or a project whose app dir is the home's, the home's file is one layer,
/// never listed twice.
#[test]
fn test_with_no_project_the_home_is_the_only_layer_and_never_twice() {
    let fs = rooted();
    file(
        &fs,
        "/home/u/.ctxloom/library/config.yaml",
        "schema_version: 8\n",
    );
    let home_app = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom/library")),
        source: Source::Home,
        ignored_root: None,
    };
    let layers = files_of(fs.clone(), home_app).layers().unwrap();
    assert_eq!(layers.len(), 1);
    // A project whose app dir IS the home's: one file, one layer.
    let same = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom/library")),
        source: Source::Project,
        ignored_root: None,
    };
    assert_eq!(files_of(fs, same).layers().unwrap().len(), 1);
}

/// A config file that is not valid UTF-8 is refused with a not-text error naming it.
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

/// A config path that exists but cannot be read is an error carrying the path and the OS's
/// message, not a silently skipped layer.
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

/// Each config-files error carries its documented args and code, and the diagnostic sample
/// list names every code, so a new variant must be added to it.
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
            "config-files-secret-file-no-home",
            "config-files-home-not-migrated"
        ]
    );
}

// ---------------------------------------------------------------- the write side (S2)

/// Each scope maps to its config.yaml path, and with no project both scopes share the home's
/// single file.
#[test]
fn test_each_layers_file_is_where_it_is_shown() {
    let files = files_of(rooted(), project_app());
    assert_eq!(
        files.layer_path(Scope::Project),
        at("/work/proj/.ctxloom/config.yaml")
    );
    assert_eq!(
        files.layer_path(Scope::Home),
        at("/home/u/.ctxloom/library/config.yaml")
    );
    // With no project there is one file for both.
    let home_only = files_of(
        rooted(),
        AppDir {
            path: PathBuf::from(at("/home/u/.ctxloom/library")),
            source: Source::Home,
            ignored_root: None,
        },
    );
    assert_eq!(
        home_only.layer_path(Scope::Project),
        at("/home/u/.ctxloom/library/config.yaml")
    );
    assert_eq!(
        home_only.layer_path(Scope::Home),
        at("/home/u/.ctxloom/library/config.yaml")
    );
}

/// Reading one layer by scope returns its path and text, or None when that scope's file is
/// absent.
#[test]
fn test_a_layer_is_read_by_scope_and_none_where_it_is_not_there() {
    let fs = rooted();
    file(&fs, "/home/u/.ctxloom/library/config.yaml", "home: 1\n");
    let files = files_of(fs, project_app());
    assert_eq!(
        files.layer(Scope::Home).unwrap(),
        Some(LayerText {
            path: at("/home/u/.ctxloom/library/config.yaml"),
            text: "home: 1\n".to_string()
        })
    );
    assert_eq!(files.layer(Scope::Project).unwrap(), None);
}

/// Reading a single layer refuses non-UTF-8 content and unreadable paths with distinct error
/// codes.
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
    dir(&fs, "/home/u/.ctxloom/library/config.yaml");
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

/// Writing a layer replaces the whole file atomically, creates its directory, sets mode 0644
/// and leaves no temp file.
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

/// Writing the home scope touches only the home's file, never the project's.
#[test]
fn test_the_home_layer_is_written_in_the_home_and_the_projects_is_left_alone() {
    let fs = rooted();
    file(&fs, "/work/proj/.ctxloom/config.yaml", "project: 1\n");
    let files = files_of(fs.clone(), project_app());
    files
        .write_layer(Scope::Home, "companions:\n  - acme\n")
        .unwrap();
    assert_eq!(
        fs.read(Path::new("/home/u/.ctxloom/library/config.yaml"))
            .unwrap(),
        b"companions:\n  - acme\n"
    );
    assert_eq!(
        fs.read(Path::new("/work/proj/.ctxloom/config.yaml"))
            .unwrap(),
        b"project: 1\n"
    );
}

/// Rewriting an existing layer keeps its permissions, so a deliberately tightened config
/// stays tight.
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

/// A failed layer write is a write error carrying the path and the OS's message.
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

/// A scaffold file reads back as written, a missing one is None rather than an error, and a
/// path that escapes the project is refused.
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

/// A new project's app dir is .ctxloom directly under the directory it is scaffolded in.
#[test]
fn test_a_new_project_is_made_under_the_working_directory() {
    let (_fs, scaffold) = scaffold();
    assert_eq!(scaffold.app_dir(), at("/work/proj/.ctxloom"));
}

/// Scaffold writes create each file and its parent directories with standard modes, and
/// exists() reflects what was written.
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

/// Scaffold paths that are absolute, empty, dotted, doubled-slash or escaping are refused for
/// both write and exists, and a refused batch writes none of its files.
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

/// A scaffold write that fails reports the OS's message in the write error.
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

/// A valid CTXLOOM_ROOT wins over a .ctxloom found nearer the working directory.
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

/// A CTXLOOM_ROOT naming a file, or a relative name that is no directory, is ignored and
/// reported like a missing one.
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

/// The ignored-root report travels with the result whether the project is then found by
/// walking or the home is the fallback.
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
            path: PathBuf::from(at("/home/u/.ctxloom/library")),
            source: Source::Home,
            ignored_root: Some("/missing".to_string()),
        }
    );
}

/// The nearest .ctxloom wins over farther ones, and the working directory itself is the first
/// place looked.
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

/// The temp directory's own .ctxloom is never a project's, though projects below it are
/// found, and the temp root matches however it is spelled (trailing slash, `..`, symlink).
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

/// When the home's .ctxloom is the daemon root's, the walk from below it falls back to the
/// home rather than adopting it as a project.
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
    assert_eq!(found.path, Path::new(&at("/home/u/.ctxloom/library")));
    assert_eq!(found.source, Source::Home);
}

/// An empty CTXLOOM_ROOT is treated as unset, so the walk resolves the project and nothing is
/// reported ignored.
#[test]
fn test_an_empty_root_is_unset_and_a_root_only_counts_as_a_directory() {
    let fs = rooted();
    dir(&fs, "/work/proj/.ctxloom");
    let found = find_app_dir(&*fs, &around(Some(""), "/work/proj"));
    assert_eq!(found.path, Path::new("/work/proj/.ctxloom"));
    assert_eq!(found.ignored_root, None);
}

/// A project layer path exists only when there is a project whose file differs from the
/// home's, so the loader can tell the layers apart.
#[test]
fn test_the_project_layer_is_named_only_when_it_is_a_file_apart_from_the_homes() {
    let fs = rooted();
    assert_eq!(
        files_of(fs.clone(), project_app()).project_layer_path(),
        Some(at("/work/proj/.ctxloom/config.yaml"))
    );
    let home_app = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom/library")),
        source: Source::Home,
        ignored_root: None,
    };
    assert_eq!(files_of(fs.clone(), home_app).project_layer_path(), None);
    let same = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom/library")),
        source: Source::Project,
        ignored_root: None,
    };
    assert_eq!(files_of(fs, same).project_layer_path(), None);
}

/// A scaffold is new until its .ctxloom exists, and not new once anything has been written.
#[test]
fn test_a_scaffold_is_new_until_its_directory_is_there() {
    let (_fs, scaffold) = scaffold();
    assert!(scaffold.is_new().unwrap());
    scaffold
        .write(&[Put::file("config.yaml", "schema_version: 9\n")])
        .unwrap();
    assert!(!scaffold.is_new().unwrap());
}

/// The upward walk stops at the first git root, so a nested repository never adopts an
/// enclosing repository's .ctxloom, while its own is honoured.
#[test]
fn test_a_nested_repository_never_adopts_an_enclosing_project() {
    let fs = rooted();
    dir(&fs, "/work/outer/.ctxloom");
    dir(&fs, "/work/outer/.git");
    dir(&fs, "/work/outer/inner/.git");
    dir(&fs, "/work/outer/inner/src");
    let found = find_app_dir(&*fs, &around(None, "/work/outer/inner/src"));
    assert_eq!(found.source, Source::Home);
    assert_eq!(found.path, Path::new(&at("/home/u/.ctxloom/library")));
    // The inner repository's own project is its.
    dir(&fs, "/work/outer/inner/.ctxloom");
    let found = find_app_dir(&*fs, &around(None, "/work/outer/inner/src"));
    assert_eq!(found.path, Path::new("/work/outer/inner/.ctxloom"));
    assert_eq!(found.source, Source::Project);
}

/// A `.git` file (as in a linked worktree) marks a repository root like a `.git` directory,
/// stopping the walk.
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

/// A repository root that holds .ctxloom is the project, and outside any repository the walk
/// proceeds as usual.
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

/// A working directory inside the repository CTXLOOM_ROOT names resolves that root, with no
/// override reported.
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

/// A linked worktree of the root's repository still resolves to CTXLOOM_ROOT even if the
/// checkout tracks its own .ctxloom.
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

/// A working directory in a different repository resolves from itself and reports the
/// overridden root; an explicitly pinned root (`--root`) is never given way.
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

/// A working directory outside any repository takes CTXLOOM_ROOT, with no override reported.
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

/// The project's .env is its root's file read whole and read-only.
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

/// A missing, directory, over-64-KiB .env, or any .env when there is no project (never the
/// home's) reads as absent.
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
            path: PathBuf::from(at("/home/u/.ctxloom/library")),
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

/// A .env that is not valid UTF-8 reads as absent rather than failing.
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

/// A linked worktree reads the primary checkout's .env, falling back to its own when the
/// primary has none.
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

/// For an untrusted project, an existing .env is reported as withheld without being read, and
/// a missing one still reads as absent.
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

/// A `${file:PATH}` secret is read by absolute path exactly as stored, trailing newline
/// included.
#[test]
fn test_a_secret_file_is_read_whole_and_untrimmed_by_its_absolute_path() {
    let fs = rooted();
    file(&fs, "/run/secrets/tok", "sk-fake\n");
    let got = secrets_files(&fs, None).secret_file(&at("/run/secrets/tok"));
    assert_eq!(got.unwrap(), Some("sk-fake\n".to_string()));
}

/// A secret path starting with `~/` resolves under the user's home.
#[test]
fn test_a_secret_file_under_the_users_home_reads_through_a_tilde() {
    let fs = rooted();
    file(&fs, "/home/u/.config/tok", "sk-fake");
    let got = secrets_files(&fs, Some("/home/u")).secret_file("~/.config/tok");
    assert_eq!(got.unwrap(), Some("sk-fake".to_string()));
}

/// A bare `~/` names no file and is refused as not absolute even when a home is known.
#[test]
fn test_a_bare_tilde_slash_names_no_file_and_is_refused_even_with_a_home() {
    let fs = rooted();
    let files = secrets_files(&fs, Some("/home/u"));
    assert_eq!(
        code_of(&files.secret_file("~/").unwrap_err()),
        "config-files-secret-file-not-absolute"
    );
}

/// A tilde path with no known home gets a no-home error, and relative paths are always
/// refused as not absolute.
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

/// A secret file that does not exist reads as None, not an error.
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

/// Unreadable, non-text and oversize secret files each get their own error code naming the
/// path, and the error text never leaks the file's bytes.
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

// D-layout: the home library is `<home>/library`. A home that still holds its
// files where they were is refused, never read as empty: its config would
// otherwise vanish from every command until someone noticed.

/// A home whose config is still at its root (no library directory) is read as it is: the config
/// is lifted into the library's place on read, and nothing is moved or refused.
#[test]
fn test_a_home_config_at_the_old_root_is_read_where_it_is() {
    let fs = rooted();
    file(&fs, "/home/u/.ctxloom/config.yaml", "schema_version: 8\n");
    let files = files_of(fs.clone(), project_app());
    let layers = files.layers().unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].text, "schema_version: 8\n");
    assert!(layers[0].path.ends_with("/home/u/.ctxloom/config.yaml"));
    assert_eq!(
        files.layer(Scope::Home).unwrap().unwrap().text,
        "schema_version: 8\n"
    );
    // reading made nothing
    assert!(fs
        .metadata(Path::new(&at("/home/u/.ctxloom/library")))
        .is_err());
}

/// With no project the one file both scopes name is the old root's too.
#[test]
fn test_a_home_config_at_the_old_root_is_read_with_no_project() {
    let fs = rooted();
    file(&fs, "/home/u/.ctxloom/config.yaml", "schema_version: 8\n");
    let app = AppDir {
        path: PathBuf::from(at("/home/u/.ctxloom/library")),
        source: Source::Home,
        ignored_root: None,
    };
    let layers = files_of(fs, app).layers().unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].text, "schema_version: 8\n");
}

/// A write lands in the library, seeded by what was read from the old root: from then on the
/// library's file is the home's, and the old one is left as it was.
#[test]
fn test_a_write_over_an_old_root_config_lands_in_the_library_and_then_wins() {
    let fs = rooted();
    file(&fs, "/home/u/.ctxloom/config.yaml", "schema_version: 8\n");
    let files = files_of(fs.clone(), project_app());
    files
        .write_layer(Scope::Home, "schema_version: 8\nextra: 1\n")
        .unwrap();
    assert_eq!(
        files.layer(Scope::Home).unwrap().unwrap().text,
        "schema_version: 8\nextra: 1\n"
    );
    assert_eq!(files.layers().unwrap().len(), 1);
    assert_eq!(
        fs.read_to_string(Path::new(&at("/home/u/.ctxloom/config.yaml")))
            .unwrap(),
        "schema_version: 8\n"
    );
}

/// Bundles, remotes and a lock at the home's root are the old layout too.
#[test]
fn test_any_library_file_at_the_homes_root_is_the_old_layout() {
    for old in [
        "remotes.yaml",
        "lock.yaml",
        "content/bundles/v2/a/bundle.yaml",
    ] {
        let fs = rooted();
        file(&fs, &format!("/home/u/.ctxloom/{old}"), "x\n");
        assert!(
            files_of(fs, project_app()).layers().is_err(),
            "{old} at the root of the home"
        );
    }
}

/// A home with its library is read as it is, whatever else its root holds (the store, the
/// daemon's state: the library's siblings).
#[test]
fn test_a_home_with_a_library_is_never_refused_for_what_is_beside_it() {
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom/library");
    file(&fs, "/home/u/.ctxloom/ctxloom.db", "the store");
    file(
        &fs,
        "/home/u/.ctxloom/library/config.yaml",
        "schema_version: 8\n",
    );
    let layers = files_of(fs, project_app()).layers().unwrap();
    assert_eq!(layers.len(), 1);
}

/// A home with nothing in it (a first run) is not the old layout.
#[test]
fn test_an_empty_home_is_not_the_old_layout() {
    let fs = rooted();
    assert!(files_of(fs, project_app()).layers().unwrap().is_empty());
}

/// A library directory that is there but empty (made by anything) does not hide a home's old
/// config: it is read from the root; and does not hide old library files, which are refused.
#[test]
fn test_an_empty_library_directory_does_not_hide_the_old_layout() {
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom/library");
    file(&fs, "/home/u/.ctxloom/config.yaml", "schema_version: 8\n");
    let layers = files_of(fs.clone(), project_app()).layers().unwrap();
    assert_eq!(layers.len(), 1);
    file(&fs, "/home/u/.ctxloom/lock.yaml", "x\n");
    let refused = files_of(fs, project_app()).layers().unwrap_err();
    assert_eq!(refused.code(), "config-files-home-not-migrated");
}

/// A migration cut off after its library was put in place leaves originals at the root beside the
/// backup directory: the home is refused until the next migrate finishes it.
#[test]
fn test_originals_left_beside_a_backup_are_the_old_layout_even_with_a_library() {
    let fs = rooted();
    dir(&fs, "/home/u/.ctxloom/library");
    file(
        &fs,
        "/home/u/.ctxloom/library/config.yaml",
        "schema_version: 8\n",
    );
    file(&fs, "/home/u/.ctxloom/config.yaml", "schema_version: 8\n");
    assert!(
        files_of(fs.clone(), project_app()).layers().unwrap().len() == 1,
        "no backup: the library wins"
    );
    dir(&fs, "/home/u/.ctxloom/library-pre-migrate");
    assert!(
        files_of(fs.clone(), project_app()).layers().unwrap().len() == 1,
        "the library's config still wins"
    );
    file(&fs, "/home/u/.ctxloom/lock.yaml", "x\n");
    let refused = files_of(fs, project_app()).layers().unwrap_err();
    assert_eq!(refused.code(), "config-files-home-not-migrated");
}
