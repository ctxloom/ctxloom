// The characterization pins set the process's own environment and working
// directory, to pin what the program takes of them when it reads them once.
#![allow(clippy::disallowed_methods)]

use harp_core::{ADJECTIVES, NOUNS};

use super::{project_harp, run_id, session_harp};

const SESSION: &str = "0197a5c0-1b6e-7a41-8c3d-5e2f4a9b7d10";

/// A minted session harp is two adjectives and a noun drawn from the harp word lists.
#[test]
fn test_a_session_harp_is_two_adjectives_and_a_noun() {
    for _ in 0..20 {
        let name = session_harp();
        let words: Vec<&str> = name.split('-').collect();
        assert_eq!(words.len(), 3, "{name}");
        assert!(ADJECTIVES.contains(&words[0]) && ADJECTIVES.contains(&words[1]));
        assert!(NOUNS.contains(&words[2]));
    }
}

/// A minted project harp has the same shape, and is minted by its own name: a
/// project's harp is never read off a function that says it mints a session's.
#[test]
fn test_a_project_harp_is_two_adjectives_and_a_noun() {
    for _ in 0..20 {
        let name = project_harp();
        let words: Vec<&str> = name.split('-').collect();
        assert_eq!(words.len(), 3, "{name}");
        assert!(ADJECTIVES.contains(&words[0]) && ADJECTIVES.contains(&words[1]));
        assert!(NOUNS.contains(&words[2]));
    }
}

/// A run id is a deterministic UUID v5 of the session and incarnation, so the same pair always names the same run and a new incarnation a new one.
#[test]
fn test_a_run_id_is_uuid_v5_of_the_session_and_the_incarnation() {
    let id = run_id(SESSION, 1).unwrap();
    assert_eq!(id.get_version_num(), 5);
    assert_eq!(run_id(SESSION, 1).unwrap(), id);
    assert_ne!(run_id(SESSION, 2).unwrap(), id);
}

/// A session id that is no UUID cannot name a run and is refused.
#[test]
fn test_a_session_that_is_no_uuid_has_no_run() {
    assert!(run_id("jolly-mute-magma", 1).is_err());
}

// ---------------------------------------------------------------- characterization
//
// Pinned before the process's environment is read in one place (A0): every
// `std::env` read the wiring makes, what it does with an unset, empty or
// non-UTF-8 value, and what each is read for.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use ctxloom_ports::{Executables, Source};
use ports::ProjectIdentity;

use std::sync::Arc;

use ::process_env::EnvSnapshot;

use super::{LibError, Wiring};
use crate::fixtures::{
    canonical, exists, fs, home_var, mkdirs, put_mode, remove_dir, removes_its_cwd, root,
    runs_scripts, temp_var,
};

pub use crate::fixtures::{enclosing_session, host_snapshot, without_enclosing_session, ENV_LOCK};

/// Run inside a ctxloom session, a test starts without that session's variables (home, listener, bearer, engine config dirs), so a hook under test cannot deliver to the real daemon.
#[test]
fn test_a_test_starts_from_none_of_an_enclosing_session_s_variables() {
    let caller = EnvSnapshot::of([
        ("CTXLOOM_DATA_DIR", "/caller/.ctxloom-rs"),
        ("CTXLOOM_ENDPOINT", "https://127.0.0.1:4000"),
        ("CTXLOOM_BEARER", "run.secret"),
        ("CLAUDE_CONFIG_DIR", "/caller/session/home"),
        ("OPENCODE_CONFIG_DIR", "/caller/session/home"),
        ("XDG_STATE_HOME", "/caller/session/home/xdg/state"),
        ("PATH", "/usr/bin"),
        ("LANG", "C.UTF-8"),
        ("HOME", "/caller/session/home"),
    ]);
    let names: Vec<String> = without_enclosing_session(&caller)
        .vars()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["PATH", "LANG", "HOME"]);
}

/// The host snapshot a test starts from reaches no real home: CTXLOOM_DATA_DIR is dropped and HOME is the unwritable null device, never the account's.
#[test]
fn test_the_host_snapshot_resolves_no_home_under_the_real_one() {
    let snapshot = host_snapshot();
    let real = os::host().user_home().expect("the account has a home");
    // `Wiring::new` reads CTXLOOM_DATA_DIR, else `<home>/.ctxloom`; asked of the
    // snapshot, not by building a wiring, which would touch the real directory
    // were the snapshot wrong.
    assert!(snapshot.non_empty(run_ports::DATA_DIR_VARIABLE).is_none());
    let user = std::path::PathBuf::from(snapshot.home().expect("a home is named"));
    assert!(
        !user.starts_with(&real),
        "{} is under the real home {}",
        user.display(),
        real.display()
    );
    assert_eq!(
        snapshot.non_empty(home_var()).unwrap(),
        crate::fixtures::unwritable_home(snapshot.flavor())
    );
}

/// The variables that place ctxloom's home or an engine's state, which a
/// test run never inherits from the shell it was started in (OD-34).
const GUARDED_HOMES: [&str; 8] = [
    "CTXLOOM_DATA_DIR",
    "TASKLOOM_HOME",
    "CLAUDE_CONFIG_DIR",
    "OPENCODE_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];

/// The test run inherits no home or state variable that names a writable path; the nextest setup names each as a file, so a test that wrote under one fails instead of writing into the caller's real ctxloom home.
#[test]
fn test_the_run_inherits_no_home_a_test_could_write_into() {
    let process = {
        let _held = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        EnvSnapshot::from_process()
    };
    let open: Vec<String> = GUARDED_HOMES
        .iter()
        .filter_map(|name| {
            let value = process.var(name)?;
            let kind = fs().metadata(Path::new(value)).map(|meta| meta.kind);
            (!matches!(kind, Ok(file_system::Kind::File)))
                .then(|| format!("{name}={} ({kind:?})", value.to_string_lossy()))
        })
        .collect();
    assert!(
        open.is_empty(),
        "the test run inherits a home a test could write into: {open:#?}"
    );
}

/// A hold on the process's environment and working directory: what a test
/// sets is put back when it ends, however it ends.
struct Env {
    _root: file_system::Rooted,
    saved: Vec<(OsString, Option<OsString>)>,
    cwd: Option<PathBuf>,
    dir: PathBuf,
    _held: std::sync::MutexGuard<'static, ()>,
}

impl Env {
    /// A world of the test's own: `<dir>/home` as the home (the host's home
    /// variable, `HOME` or `USERPROFILE`), `<dir>` itself as the temporary
    /// directory (so no walk up from the work directory looks above the
    /// test's own, whatever the host's temporary directory is spelled as),
    /// and none of the variables the wiring reads set.
    fn new(_name: &str) -> Env {
        let held = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = root();
        let dir = temp.root().to_path_buf();
        mkdirs(dir.join("home"));
        mkdirs(dir.join("work"));
        let mut env = Env {
            _root: temp,
            saved: Vec::new(),
            cwd: std::env::current_dir().ok(),
            dir,
            _held: held,
        };
        env.set(home_var(), env.dir.join("home"));
        env.set(temp_var(), env.dir.clone());
        // An enclosing ctxloom session's variables, whatever they are, then
        // the rest the wiring reads.
        let enclosing: Vec<String> = std::env::vars_os()
            .filter(|(name, _)| enclosing_session(name))
            .filter_map(|(name, _)| name.into_string().ok())
            .collect();
        for var in enclosing.iter().map(String::as_str).chain([
            "CTXLOOM_DATA_DIR",
            "CTXLOOM_ROOT",
            "CTXLOOM_PROJECT_ID",
            "CTXLOOM_DEGRADED",
            "PATH",
        ]) {
            env.unset(var);
        }
        std::env::set_current_dir(env.dir.join("work")).unwrap();
        env
    }

    fn keep(&mut self, var: &str) {
        if !self.saved.iter().any(|(v, _)| v == var) {
            self.saved.push((var.into(), std::env::var_os(var)));
        }
    }

    fn set(&mut self, var: &str, value: impl AsRef<OsStr>) {
        self.keep(var);
        std::env::set_var(var, value);
    }

    fn unset(&mut self, var: &str) {
        self.keep(var);
        std::env::remove_var(var);
    }

    fn work(&self) -> PathBuf {
        self.dir.join("work")
    }

    fn home(&self) -> PathBuf {
        self.dir.join("home")
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        if let Some(cwd) = &self.cwd {
            let _ = std::env::set_current_dir(cwd);
        }
        for (var, value) in &self.saved {
            match value {
                Some(v) => std::env::set_var(var, v),
                None => std::env::remove_var(var),
            }
        }
    }
}

/// The wiring over the process's environment as it is now: read once, as the
/// composition root reads it.
fn from_process() -> Result<Wiring, LibError> {
    Wiring::new(Arc::new(EnvSnapshot::from_process()))
}

/// The library over the process's environment as it is now.
fn wired_library() -> Result<library_application::Library, LibError> {
    crate::library_build::build(&from_process()?)
}

/// With no override, ctxloom's home is `.ctxloom` under the user's home variable.
#[test]
fn test_the_home_is_the_home_variable_as_given() {
    let env = Env::new("home");
    let wiring = from_process().ok().unwrap();
    assert_eq!(wiring.home(), env.home().join(".ctxloom"));
}

/// An interactive engine's hook processes run without HOME, so with HOME unset the home comes from CTXLOOM_DATA_DIR.
#[test]
fn test_without_home_the_home_is_the_ctxloom_home_variable() {
    let mut env = Env::new("ctxloomhome");
    let variable = os::host().flavor().home_var().to_string();
    env.unset(&variable);
    env.set("CTXLOOM_DATA_DIR", env.dir.join("elsewhere"));
    let wiring = from_process().ok().unwrap();
    assert_eq!(wiring.home(), env.dir.join("elsewhere"));
}

/// CTXLOOM_DATA_DIR outranks HOME, since an engine's HOME is its session directory, not ctxloom's home.
#[test]
fn test_the_ctxloom_home_variable_wins_over_home() {
    let mut env = Env::new("ctxloomwins");
    env.set("CTXLOOM_DATA_DIR", env.dir.join("elsewhere"));
    let wiring = from_process().ok().unwrap();
    assert_eq!(wiring.home(), env.dir.join("elsewhere"));
}

/// The permission bits of the directory at `path`; none where the platform
/// has no modes.
fn dir_mode(path: &std::path::Path) -> Option<u32> {
    let meta = crate::fixtures::fs().metadata(path).unwrap();
    meta.mode.map(|mode| mode.bits() & 0o777)
}

/// Opening a wiring narrows a home made wider than 0700, since it holds the store, keys and every session and is the user's alone.
#[test]
fn test_opening_a_wiring_holds_a_wider_home_to_0700() {
    let mut world = crate::fixtures::World::new("widehome");
    let home = world.dir().join("ctxhome");
    crate::fixtures::mkdirs(&home);
    crate::fixtures::fs()
        .set_permissions(&home, os::Mode::from_bits(0o770))
        .unwrap();
    world.set("CTXLOOM_DATA_DIR", &home);
    let wiring = world.wiring();
    assert_eq!(wiring.home(), home);
    if let Some(mode) = dir_mode(&home) {
        assert_eq!(mode, 0o700);
    }
}

/// Opening a wiring is a read and creates no home, so a read-only command leaves nothing behind, even under a HOME that is not the process's own.
#[test]
fn test_opening_a_wiring_creates_no_home() {
    let mut world = crate::fixtures::World::new("missinghome");
    let home = world.dir().join("fresh").join("ctxhome");
    world.set("CTXLOOM_DATA_DIR", &home);
    let _ = world.wiring();
    assert!(!crate::fixtures::exists(&home));
    assert!(!crate::fixtures::exists(home.parent().unwrap()));
}

/// An empty CTXLOOM_DATA_DIR names nothing, so the home falls back to HOME.
#[test]
fn test_an_empty_ctxloom_home_falls_back_to_home() {
    let mut env = Env::new("emptyfallsback");
    env.set("CTXLOOM_DATA_DIR", "");
    let wiring = from_process().ok().unwrap();
    assert_eq!(wiring.home(), env.home().join(".ctxloom"));
}

/// With HOME unset, an empty CTXLOOM_DATA_DIR gives no home and is refused naming the home variable.
#[test]
fn test_an_empty_ctxloom_home_is_none() {
    let mut env = Env::new("emptyctxloomhome");
    let variable = os::host().flavor().home_var().to_string();
    env.unset(&variable);
    env.set("CTXLOOM_DATA_DIR", "");
    assert_eq!(from_process().err(), Some(LibError::NoHome { variable }));
}

/// With no usable home, whether the variable is unset or empty, the wiring is refused naming the variable.
#[test]
fn test_no_home_is_refused_naming_the_variable_whether_unset_or_empty() {
    let mut env = Env::new("nohome");
    let variable = os::host().flavor().home_var().to_string();
    env.unset(&variable);
    assert_eq!(
        from_process().err(),
        Some(LibError::NoHome {
            variable: variable.clone()
        })
    );
    env.set(&variable, "");
    assert_eq!(from_process().err(), Some(LibError::NoHome { variable }));
}

/// A home that is not valid UTF-8 is used byte for byte rather than rejected.
#[test]
fn test_a_home_that_is_not_utf_8_is_taken_as_it_is() {
    let mut env = Env::new("homebytes");
    let odd = os::not_unicode("/h");
    env.set(home_var(), &odd);
    let wiring = from_process().ok().unwrap();
    assert_eq!(wiring.home(), Path::new(&odd).join(".ctxloom"));
}

/// A deleted working directory does not stop the wiring from being built; the surroundings then name `.` and only what needs the cwd fails.
#[test]
fn test_the_wiring_is_made_though_the_working_directory_is_gone_and_surroundings_say_dot() {
    if !removes_its_cwd() {
        return;
    }
    let env = Env::new("nocwd");
    let gone = env.dir.join("gone");
    mkdirs(&gone);
    std::env::set_current_dir(&gone).unwrap();
    remove_dir(&gone);
    let wiring = from_process().expect("only what needs the cwd fails");
    assert_eq!(wiring.surroundings().cwd, Path::new("."));
}

/// The surroundings are the root variable, the cwd, the home and the temp dir, read once as a snapshot; an empty root variable is passed on as given.
#[test]
fn test_the_surroundings_are_the_root_variable_the_cwd_the_home_and_the_temp_dir() {
    let mut env = Env::new("around");
    env.set(temp_var(), env.dir.join("tmp"));
    let wiring = from_process().ok().unwrap();
    let around = wiring.surroundings();
    assert_eq!(around.root_env, None, "unset");
    assert_eq!(around.cwd, std::env::current_dir().unwrap());
    assert_eq!(around.home, env.home().join(".ctxloom"));
    assert_eq!(around.temp_root, env.dir.join("tmp"));
    // The environment is read once: a wiring made before the change does not
    // see it, one made after does.
    env.set("CTXLOOM_ROOT", "");
    assert_eq!(wiring.surroundings().root_env, None, "a snapshot");
    assert_eq!(
        from_process()
            .ok()
            .unwrap()
            .surroundings()
            .root_env
            .as_deref(),
        Some(""),
        "empty is passed on as given: finding the app dir treats it as unset"
    );
    env.set("CTXLOOM_ROOT", "/some/where");
    assert_eq!(
        from_process()
            .ok()
            .unwrap()
            .surroundings()
            .root_env
            .as_deref(),
        Some("/some/where")
    );
}

/// A CTXLOOM_ROOT that is not valid UTF-8 reads as unset.
#[test]
fn test_a_root_variable_that_is_not_utf_8_reads_as_unset() {
    let mut env = Env::new("rootbytes");
    env.set("CTXLOOM_ROOT", os::not_unicode("/"));
    let wiring = from_process().ok().unwrap();
    assert_eq!(wiring.surroundings().root_env, None);
}

/// With no root and no project `.ctxloom` in reach, locating falls back to the home's app dir.
#[test]
fn test_locating_with_no_root_and_no_app_dir_is_the_homes() {
    let env = Env::new("locate-home");
    let wiring = from_process().ok().unwrap();
    let (_, app) = wiring.locate();
    assert_eq!(app.path, env.home().join(".ctxloom").join("library"));
    assert_eq!(app.source, Source::Home);
    assert_eq!(app.ignored_root, None);
}

/// Locating walks up from the working directory to the nearest `.ctxloom`, which is the project's.
#[test]
fn test_locating_walks_up_from_the_cwd_to_the_nearest_app_dir() {
    let env = Env::new("locate-walk");
    mkdirs(env.work().join(".ctxloom"));
    mkdirs(env.work().join("a/b"));
    std::env::set_current_dir(env.work().join("a/b")).unwrap();
    let wiring = from_process().ok().unwrap();
    let (_, app) = wiring.locate();
    assert_eq!(app.source, Source::Project);
    assert_eq!(canonical(&app.path), canonical(env.work().join(".ctxloom")));
}

/// The project directory is the one holding the app dir found, and is the home when there is no project.
#[test]
fn test_the_project_dir_holds_the_app_dir_found_and_is_the_home_without_one() {
    let env = Env::new("project-dir");
    let wiring = from_process().ok().unwrap();
    assert_eq!(wiring.project_dir(), env.home());
    mkdirs(env.work().join(".ctxloom"));
    mkdirs(env.work().join("a/b"));
    std::env::set_current_dir(env.work().join("a/b")).unwrap();
    let wiring = from_process().ok().unwrap();
    assert_eq!(canonical(wiring.project_dir()), canonical(env.work()));
}

/// The upward walk stops at the temp dir, so a `.ctxloom` there is not taken for a project.
#[test]
fn test_locating_stops_at_the_temp_dir_the_variable_names() {
    let mut env = Env::new("locate-tmp");
    // the temporary directory is `work` itself, and has an app dir: not a project
    mkdirs(env.work().join(".ctxloom"));
    mkdirs(env.work().join("sub"));
    env.set(temp_var(), env.work());
    std::env::set_current_dir(env.work().join("sub")).unwrap();
    let wiring = from_process().ok().unwrap();
    let (_, app) = wiring.locate();
    assert_eq!(app.source, Source::Home);
}

/// A CTXLOOM_ROOT naming a directory is the project; one that is not a directory is ignored, falls back to the home, and is reported.
#[test]
fn test_locating_honours_a_root_that_is_a_directory_and_says_one_that_is_not() {
    let mut env = Env::new("locate-root");
    env.set("CTXLOOM_ROOT", env.dir.join("home"));
    let wiring = from_process().ok().unwrap();
    let (_, app) = wiring.locate();
    assert_eq!(app.path, env.home().join(".ctxloom"));
    assert_eq!(app.source, Source::Project, "a named root is a project");
    let missing = env.dir.join("missing");
    env.set("CTXLOOM_ROOT", &missing);
    let wiring = from_process().ok().unwrap();
    let (_, app) = wiring.locate();
    assert_eq!(app.source, Source::Home);
    assert_eq!(app.ignored_root, Some(missing.display().to_string()));
}

/// An executable file `name` in `dir`.
fn executable(dir: &Path, name: &str, mode: u32) {
    mkdirs(dir);
    put_mode(dir.join(name), "#!/bin/sh\n", mode);
}

/// A program is found on the PATH in directory order and only as an executable file; a non-executable earlier match is skipped and a directory is no program.
#[test]
fn test_programs_are_found_on_the_path_in_its_order_and_only_if_executable_files() {
    if !runs_scripts() {
        return;
    }
    let mut env = Env::new("path");
    let (first, second) = (env.dir.join("first"), env.dir.join("second"));
    executable(&first, "both", 0o644);
    executable(&first, "plain", 0o755);
    executable(&second, "both", 0o755);
    mkdirs(second.join("adir"));
    env.set(
        "PATH",
        std::env::join_paths([&first, &second]).expect("a path"),
    );
    let wiring = from_process().ok().unwrap();
    let search = wiring.path_search();
    assert_eq!(
        search.find("plain"),
        Some(first.join("plain").display().to_string())
    );
    assert_eq!(
        search.find("both"),
        Some(second.join("both").display().to_string()),
        "the first is no executable, so the second's is found"
    );
    assert_eq!(search.find("adir"), None, "a directory is no program");
    assert_eq!(search.find("nosuch"), None);
}

/// A name containing a separator is that file itself, must be runnable, and the PATH is not searched for it, even when relative.
#[test]
fn test_a_name_with_a_separator_is_that_file_and_the_path_is_not_searched() {
    if !runs_scripts() {
        return;
    }
    let mut env = Env::new("pathfile");
    let (on_path, elsewhere) = (env.dir.join("on_path"), env.dir.join("elsewhere"));
    mkdirs(&on_path);
    mkdirs(&elsewhere);
    for dir in [&on_path, &elsewhere] {
        fixture_program::install_program(&*fs(), &dir.join("tool"), "#!/bin/sh\n").unwrap();
    }
    executable(&elsewhere, "plain", 0o644);
    env.set("PATH", on_path.clone().into_os_string());
    let wiring = from_process().ok().unwrap();
    let search = wiring.path_search();
    let named = elsewhere.join("tool").display().to_string();
    assert_eq!(search.find(&named), Some(named.clone()));
    assert_eq!(
        search.find(&elsewhere.join("plain").display().to_string()),
        None,
        "a file that cannot be run"
    );
    assert_eq!(
        search.find(&elsewhere.join("missing").display().to_string()),
        None
    );
    // A relative name with a separator is not looked for in the PATH's
    // directories either.
    assert_eq!(search.find("./tool"), None);
}

/// A Windows search finds a command by PATHEXT's extensions in order, directory by directory (`git` is `git.exe`); unix searches by the name alone.
#[test]
fn test_a_windows_search_finds_a_command_by_its_pathext_extensions() {
    let env = Env::new("pathext");
    let (first, second) = (env.dir.join("first"), env.dir.join("second"));
    executable(&first, "tool.cmd", 0o755);
    executable(&second, "git.exe", 0o755);
    executable(&second, "tool.exe", 0o755);
    let search = |flavor: os::Flavor| super::library_build::PathSearch {
        fs: fs(),
        dirs: vec![first.clone(), second.clone()],
        flavor,
        // Lower case: the extensions are tried as written, and this host may
        // tell case apart (Windows does not).
        pathext: Some(".exe;.cmd".to_string()),
    };
    let windows = search(os::Flavor::Windows);
    assert_eq!(
        windows.find("git"),
        Some(second.join("git.exe").display().to_string())
    );
    assert_eq!(
        windows.find("tool"),
        Some(first.join("tool.cmd").display().to_string()),
        "the first directory with any of the names wins"
    );
    assert_eq!(
        windows.find("git.exe"),
        Some(second.join("git.exe").display().to_string())
    );
    assert_eq!(search(os::Flavor::Unix).find("git"), None);
    drop(env);
}

/// With no PATH variable the search has no directories, so no program is found.
#[test]
fn test_with_no_path_variable_no_program_is_found() {
    let env = Env::new("nopath");
    let wiring = from_process().ok().unwrap();
    assert!(wiring.path_search().dirs.is_empty());
    drop(env);
}

/// CTXLOOM_PROJECT_ID pins the project, whose registry store is `state.db` under the home (taskloom's; ctxloom's own is `ctxloom.db` beside it).
#[test]
fn test_the_project_is_the_one_the_environment_pins_and_its_store_is_state_db_under_the_home() {
    let mut env = Env::new("pinned");
    env.set("CTXLOOM_PROJECT_ID", "pinned-by-env");
    let wiring = from_process().ok().unwrap();
    let mut identity = crate::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames);
    let project = identity.for_write(None).unwrap();
    assert_eq!(project.id, "pinned-by-env");
    assert_eq!(
        project.store,
        env.home().join(".ctxloom/projects/pinned-by-env/state.db"),
        "the identity's store is taskloom's; ctxloom's own is ctxloom.db beside it"
    );
}

/// An explicitly named project beats the one the environment pins.
#[test]
fn test_an_explicit_project_beats_the_environments() {
    let mut env = Env::new("pinned-arg");
    env.set("CTXLOOM_PROJECT_ID", "pinned-by-env");
    let wiring = from_process().ok().unwrap();
    let mut identity = crate::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames);
    let project = identity.for_write(Some("asked")).unwrap();
    assert_eq!(project.id, "asked");
}

/// An empty CTXLOOM_PROJECT_ID pins nothing: a read finds no project and a write mints a fresh three-word id.
#[test]
fn test_an_empty_project_variable_pins_nothing_and_a_read_finds_no_project() {
    let mut env = Env::new("pinned-empty");
    env.set("CTXLOOM_PROJECT_ID", "");
    let wiring = from_process().ok().unwrap();
    let mut identity = crate::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames);
    assert_eq!(identity.for_read(None).unwrap(), None);
    let minted = identity.for_write(None).unwrap();
    assert!(!minted.id.is_empty());
    assert_eq!(minted.id.split('-').count(), 3, "a minted harp id");
}

/// A CTXLOOM_PROJECT_ID that is not valid UTF-8 pins nothing.
#[test]
fn test_a_project_variable_that_is_not_utf_8_pins_nothing() {
    let mut env = Env::new("pinned-bytes");
    env.set("CTXLOOM_PROJECT_ID", os::not_unicode("p"));
    let wiring = from_process().ok().unwrap();
    let mut identity = crate::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames);
    assert_eq!(identity.for_read(None).unwrap(), None);
}

/// CTXLOOM_ROOT sets the work root, and the project is marked inside that root's `.ctxloom`, never at the root or in the working directory.
#[test]
fn test_the_root_variable_makes_the_work_root_and_the_project_is_marked_there() {
    let mut env = Env::new("workroot");
    let root = env.dir.join("elsewhere");
    mkdirs(&root);
    env.set("CTXLOOM_ROOT", &root);
    let wiring = from_process().ok().unwrap();
    let mut identity = crate::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames);
    let project = identity.for_write(None).unwrap();
    assert_eq!(
        project.root.as_deref().map(Path::new),
        Some(canonical(&root).as_path())
    );
    assert!(
        exists(root.join(".ctxloom/project")),
        "marked inside the root's .ctxloom"
    );
    assert!(!exists(root.join(".project-id")), "not at the root");
    assert!(
        !exists(env.work().join(".project-id")),
        "not in the working directory"
    );
}

/// Two git repositories under the test's directory, each with a `.ctxloom`
/// of its own: `(inherited, here)`, the working directory inside `here`.
fn two_repositories(env: &Env) -> (PathBuf, PathBuf) {
    let (inherited, here) = (env.dir.join("inherited"), env.dir.join("here"));
    for repository in [&inherited, &here] {
        mkdirs(repository.join(".git"));
        mkdirs(repository.join(".ctxloom"));
    }
    mkdirs(here.join("sub"));
    std::env::set_current_dir(here.join("sub")).unwrap();
    (inherited, here)
}

/// A CTXLOOM_ROOT in another repository than the working directory gives way to the working directory's project, as the notice says, and the inherited root's project is untouched.
#[test]
fn test_an_inherited_root_in_another_repository_gives_way_to_the_projects_the_commands_name() {
    let mut env = Env::new("inherited-root");
    let (inherited, here) = two_repositories(&env);
    env.set("CTXLOOM_ROOT", &inherited);
    let wiring = from_process().ok().unwrap();
    assert!(
        wiring.root_overridden().is_some(),
        "the notice says it gave way"
    );
    let mut identity = crate::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames);
    let project = identity.for_write(None).unwrap();
    assert_eq!(
        project.root.as_deref().map(Path::new),
        Some(canonical(&here).as_path()),
        "the project named is the working directory's, as the notice said"
    );
    assert!(exists(here.join(".ctxloom/project")));
    assert!(
        !exists(inherited.join(".ctxloom/project")),
        "the inherited root's project was not touched"
    );
}

/// The library sees the whole process environment as it was when wired; only CTXLOOM_DEGRADED=1 degrades it, and an already-wired library does not see later changes.
#[test]
fn test_the_libraries_environment_is_the_whole_process_environment_at_the_time_of_wiring() {
    let mut env = Env::new("library-env");
    let library = wired_library().ok().unwrap();
    assert!(!library.degraded_by_environment());
    env.set("CTXLOOM_DEGRADED", "1");
    assert!(wired_library().ok().unwrap().degraded_by_environment());
    // a snapshot: the one built before does not see it
    assert!(!library.degraded_by_environment());
    for other in ["0", "true", "", "yes"] {
        env.set("CTXLOOM_DEGRADED", other);
        assert!(
            !wired_library().ok().unwrap().degraded_by_environment(),
            "{other:?}"
        );
    }
}

/// A CTXLOOM_CONFIG__ override in the environment reaches the library's configuration and is gone when unset.
#[test]
fn test_a_config_override_in_the_environment_reaches_the_library() {
    let mut env = Env::new("library-override");
    env.set("CTXLOOM_CONFIG__NON_TTY_FORMAT", "text");
    let library = wired_library().ok().unwrap();
    assert_eq!(
        library
            .preferred_format(&client_args::Flags::default())
            .as_deref(),
        Some("text")
    );
    env.unset("CTXLOOM_CONFIG__NON_TTY_FORMAT");
    let library = wired_library().ok().unwrap();
    assert_eq!(
        library.preferred_format(&client_args::Flags::default()),
        None
    );
}

/// A non-UTF-8 variable anywhere in the environment no longer panics the wiring: the library is wired, the variable is none to it, and the other variables still reach it.
#[test]
fn test_a_variable_that_is_not_utf_8_does_not_stop_the_library_being_wired() {
    let mut env = Env::new("library-bytes");
    env.set("A0_NOT_UTF8", os::not_unicode(""));
    env.set("CTXLOOM_DEGRADED", "1");
    env.set("CTXLOOM_CONFIG__NON_TTY_FORMAT", "text");
    let library = wired_library().expect("wired, though one variable is bytes");
    assert!(library.degraded_by_environment(), "the others are read");
    assert_eq!(
        library
            .preferred_format(&client_args::Flags::default())
            .as_deref(),
        Some("text")
    );
}

/// The compose catalog includes the shared crates' message catalogs (project-dir, duration-text, scheduler and its loop), and the diagnostic samples are non-empty.
#[test]
fn test_the_catalog_has_the_shared_project_dir_messages_and_the_samples_carry_its_error() {
    let sources = crate::catalog_sources();
    assert!(
        sources.contains(&project_dir::EN_US),
        "project-dir's catalog"
    );
    assert!(
        sources.contains(&duration_text::EN_US),
        "duration-text's catalog"
    );
    assert!(sources.contains(&crate::EN_US), "this crate's own");
    assert!(
        sources.contains(&scheduler::EN_US),
        "the scheduler's catalog"
    );
    assert!(
        sources.contains(&scheduler_loop::EN_US),
        "the scheduler loop's catalog"
    );
    let codes: Vec<String> = crate::diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert!(
        codes.len() >= 5 && !crate::catalog_sources().is_empty(),
        "{codes:?}"
    );
}

/// The container runtime's diagnostic samples are re-exported through this crate, ahead of the isolation ports' own.
#[test]
fn test_the_container_runtimes_diagnostic_samples_are_taken_through_this_crate() {
    let through: Vec<String> = crate::container_diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    let own: Vec<String> = container_runtime::diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert!(!own.is_empty());
    assert_eq!(through[..own.len()], own[..]);
    assert!(through
        .iter()
        .any(|code| code.starts_with("isolation-ports-")));
}

/// A command that must name its project mints its id at the resolved root, while a dry run never mints: in an unnamed project it is refused and writes nothing.
#[test]
fn test_a_name_needing_read_mints_at_the_root_and_a_dry_run_never_does() {
    use super::Minting;
    let world = crate::fixtures::world_without_programs("names-mint");
    let wiring = world.wiring();
    let marker = world.work().join(".ctxloom/project");
    let refused = wiring.library_registration(Minting::Never).unwrap_err();
    assert!(
        matches!(refused, LibError::ProjectUnnamed { .. }),
        "{refused:?}"
    );
    assert!(!exists(&marker), "a dry run's names minted");
    let named = wiring
        .library_registration(Minting::AtRoot)
        .unwrap()
        .expect("a ctxloom project");
    assert!(exists(&marker), "minted at the root");
    let read = wiring
        .library_registration(Minting::Never)
        .unwrap()
        .expect("named now");
    assert_eq!(read.project_id, named.project_id);
}

/// A root with no `.ctxloom` is a project nobody has made: no read names, registers or marks it, and only `init` makes it.
#[test]
fn test_a_root_with_no_ctxloom_directory_is_named_and_marked_by_no_read() {
    let mut world = crate::fixtures::world_without_programs("unmade-root");
    let bare = world.dir().join("bare");
    crate::fixtures::mkdirs(&bare);
    world.set("CTXLOOM_ROOT", bare.clone());
    let wiring = world.wiring();
    assert!(wiring.ctxloom_project().is_some(), "the root is named");
    assert!(wiring.made_project().is_none(), "and it holds no project");
    assert!(
        wiring.read_registration().unwrap().is_none(),
        "a read registered a project that was never made"
    );
    assert!(!exists(bare.join(".ctxloom")), "a read made `.ctxloom`");
}

/// A root holding a `.ctxloom` directory is a made project and a read registers it.
#[test]
fn test_a_root_with_a_ctxloom_directory_is_a_made_project() {
    let world = crate::fixtures::world_without_programs("made-root");
    let wiring = world.wiring();
    assert_eq!(wiring.made_project(), Some(world.work()));
    assert!(wiring.read_registration().unwrap().is_some());
}

/// A checkout at `name` under the world's directory carrying the committed
/// marker `id`: what a clone, a shallow clone or a fork of the project has.
fn checkout_with_marker(world: &crate::fixtures::World, name: &str, id: &str) -> PathBuf {
    let root = world.dir().join(name);
    crate::fixtures::mkdirs(root.join(".git"));
    crate::fixtures::mkdirs(root.join(".ctxloom"));
    std::fs::write(root.join(".ctxloom/project"), format!("{id}\n")).unwrap();
    root
}

/// The id the project of the checkout `root` resolves to, read.
fn project_id_at(world: &crate::fixtures::World, root: &Path) -> String {
    let mut world_at = crate::fixtures::World::new("at");
    world_at.set("CTXLOOM_ROOT", root.as_os_str().to_os_string());
    // The home of the world under test, so the registry both read is the same.
    world_at.set(crate::fixtures::home_var(), world.dir().join("home"));
    world_at.wiring().project().unwrap().expect("a project").id
}

/// Two checkouts of one repository carry the same committed marker, so they
/// resolve to the same project (ruling K4: clones, shallow clones and
/// worktrees agree), each rooted at itself.
#[test]
fn test_two_checkouts_with_the_same_committed_marker_are_one_project() {
    let world = crate::fixtures::world_without_programs("agree");
    let first = checkout_with_marker(&world, "first", "calm-otter");
    let second = checkout_with_marker(&world, "second", "calm-otter");
    assert_eq!(project_id_at(&world, &first), "calm-otter");
    assert_eq!(project_id_at(&world, &second), "calm-otter");
}

/// A fork carries the marker of its origin, so it is the origin's project
/// until it is re-minted; the re-mint gives the fork a new harp in its own
/// marker, and the origin keeps its own.
#[test]
fn test_a_fork_shares_the_project_until_it_is_reminted() {
    let world = crate::fixtures::world_without_programs("fork");
    let origin = checkout_with_marker(&world, "origin", "calm-otter");
    let fork = checkout_with_marker(&world, "fork", "calm-otter");
    assert_eq!(
        project_id_at(&world, &origin),
        project_id_at(&world, &fork),
        "a fork shares the project"
    );
    let mut at_fork = crate::fixtures::World::new("remint");
    at_fork.set("CTXLOOM_ROOT", fork.as_os_str().to_os_string());
    at_fork.set(crate::fixtures::home_var(), world.dir().join("home"));
    let reminted = at_fork.wiring().remint_project().unwrap();
    assert_ne!(reminted.id, "calm-otter", "a new harp");
    assert_eq!(
        std::fs::read_to_string(fork.join(".ctxloom/project"))
            .unwrap()
            .trim(),
        reminted.id,
        "written into the marker, for the user to commit"
    );
    assert_eq!(project_id_at(&world, &fork), reminted.id);
    assert_eq!(
        project_id_at(&world, &origin),
        "calm-otter",
        "the origin keeps its project"
    );
}

/// A re-mint of a checkout that has no marker is a plain mint: there is no
/// project to leave.
#[test]
fn test_a_remint_with_no_marker_mints_one() {
    let mut world = crate::fixtures::world_without_programs("remint-fresh");
    let bare = world.dir().join("bare");
    crate::fixtures::mkdirs(bare.join(".git"));
    crate::fixtures::mkdirs(bare.join(".ctxloom"));
    world.set("CTXLOOM_ROOT", bare.as_os_str().to_os_string());
    let reminted = world.wiring().remint_project().unwrap();
    assert_eq!(
        std::fs::read_to_string(bare.join(".ctxloom/project"))
            .unwrap()
            .trim(),
        reminted.id
    );
}
