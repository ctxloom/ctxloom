use super::*;
use std::path::Path;

fn env() -> Arc<EnvSnapshot> {
    Arc::new(
        EnvSnapshot::of([
            ("HOME", "/home/u"),
            ("USERPROFILE", "/home/u"),
            ("CTXLOOM_ROOT", "/other"),
        ])
        .with_cwd("/work/here"),
    )
}

/// The joined directory is the host's: `\` joins on Windows, so the paths are
/// compared as paths, which take either separator there.
fn assert_same_path(got: Option<&str>, want: &str) {
    assert_eq!(got.map(Path::new), Some(Path::new(want)));
}

/// Without --root the environment's CTXLOOM_ROOT is left as it is.
#[test]
fn test_the_flag_omitted_leaves_the_environment_as_it_is() {
    let applied = applied(&env(), None).expect("applied");
    assert_eq!(applied.utf8("CTXLOOM_ROOT"), Some("/other"));
}

/// A directory given with --root overrides CTXLOOM_ROOT and leaves the rest of the environment alone.
#[test]
fn test_a_given_directory_wins_over_ctxloom_root() {
    let applied = applied(&env(), Some("/proj")).expect("applied");
    assert_eq!(applied.utf8("CTXLOOM_ROOT"), Some("/proj"));
    assert_eq!(applied.utf8("HOME"), Some("/home/u"));
}

/// A relative --root is joined to the working directory.
#[test]
fn test_a_relative_directory_is_resolved_against_the_working_directory() {
    let applied = applied(&env(), Some("sub")).expect("applied");
    assert_same_path(applied.utf8("CTXLOOM_ROOT"), "/work/here/sub");
}

/// A bare `--root` is refused with its own error whether or not a home is known; it once made the user's home the project root, and `--root=<dir>` says which directory is meant.
#[test]
fn test_a_bare_flag_is_refused_with_its_own_code_home_or_none() {
    for env in [env(), Arc::new(EnvSnapshot::of::<&str, &str>([]))] {
        assert!(matches!(
            applied(&env, Some("")),
            Err(LibError::BareRoot { .. })
        ));
    }
}

fn daemon_env() -> Arc<EnvSnapshot> {
    Arc::new(
        EnvSnapshot::of([("HOME", "/home/u"), ("CTXLOOM_DATA_DIR", "/old")]).with_cwd("/work/here"),
    )
}

/// Without the daemon's root flag its data-dir variable is left as it is.
#[test]
fn test_the_daemon_root_flag_omitted_leaves_the_environment_as_it_is() {
    let applied = data_dir_applied(&daemon_env(), None);
    assert_eq!(applied.utf8("CTXLOOM_DATA_DIR"), Some("/old"));
}

/// A daemon root given by flag overrides the data-dir variable and leaves the rest of the environment alone.
#[test]
fn test_a_given_daemon_root_wins_over_the_variable() {
    let applied = data_dir_applied(&daemon_env(), Some("/elsewhere"));
    assert_eq!(applied.utf8("CTXLOOM_DATA_DIR"), Some("/elsewhere"));
    assert_eq!(applied.utf8("HOME"), Some("/home/u"));
}

/// A relative daemon root is joined to the working directory.
#[test]
fn test_a_relative_daemon_root_is_resolved_against_the_working_directory() {
    let applied = data_dir_applied(&daemon_env(), Some("sub"));
    assert_same_path(applied.utf8("CTXLOOM_DATA_DIR"), "/work/here/sub");
}

/// The daemon's root flag sets only its data dir, never CTXLOOM_ROOT.
#[test]
fn test_the_daemon_root_flag_leaves_the_project_root_alone() {
    let applied = data_dir_applied(&env(), Some("/elsewhere"));
    assert_eq!(applied.utf8("CTXLOOM_ROOT"), Some("/other"));
}

/// A root named by the flag is marked pinned; one inherited from the environment is not.
#[test]
fn test_a_root_named_by_the_flag_is_pinned_and_one_inherited_is_not() {
    let given = applied(&env(), Some("/proj")).expect("applied");
    assert_eq!(given.utf8(PINNED), Some("1"));
    let omitted = applied(&env(), None).expect("applied");
    assert_eq!(omitted.utf8(PINNED), None);
}
