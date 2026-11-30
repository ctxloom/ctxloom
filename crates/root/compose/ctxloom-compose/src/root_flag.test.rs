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

#[test]
fn test_the_flag_omitted_leaves_the_environment_as_it_is() {
    let applied = applied(&env(), None).expect("applied");
    assert_eq!(applied.utf8("CTXLOOM_ROOT"), Some("/other"));
}

#[test]
fn test_a_given_directory_wins_over_ctxloom_root() {
    let applied = applied(&env(), Some("/proj")).expect("applied");
    assert_eq!(applied.utf8("CTXLOOM_ROOT"), Some("/proj"));
    assert_eq!(applied.utf8("HOME"), Some("/home/u"));
}

#[test]
fn test_a_relative_directory_is_resolved_against_the_working_directory() {
    let applied = applied(&env(), Some("sub")).expect("applied");
    assert_same_path(applied.utf8("CTXLOOM_ROOT"), "/work/here/sub");
}

#[test]
fn test_a_bare_flag_names_the_users_home() {
    let applied = applied(&env(), Some("")).expect("applied");
    assert_same_path(applied.utf8("CTXLOOM_ROOT"), "/home/u");
}

#[test]
fn test_a_bare_flag_with_no_home_is_refused() {
    let none = Arc::new(EnvSnapshot::of::<&str, &str>([]));
    assert!(matches!(
        applied(&none, Some("")),
        Err(LibError::NoHome { .. })
    ));
}

fn daemon_env() -> Arc<EnvSnapshot> {
    Arc::new(
        EnvSnapshot::of([("HOME", "/home/u"), ("CTXLOOM_HOME", "/old")]).with_cwd("/work/here"),
    )
}

#[test]
fn test_the_daemon_root_flag_omitted_leaves_the_environment_as_it_is() {
    let applied = home_dir_applied(&daemon_env(), None);
    assert_eq!(applied.utf8("CTXLOOM_HOME"), Some("/old"));
}

#[test]
fn test_a_given_daemon_root_wins_over_the_variable() {
    let applied = home_dir_applied(&daemon_env(), Some("/elsewhere"));
    assert_eq!(applied.utf8("CTXLOOM_HOME"), Some("/elsewhere"));
    assert_eq!(applied.utf8("HOME"), Some("/home/u"));
}

#[test]
fn test_a_relative_daemon_root_is_resolved_against_the_working_directory() {
    let applied = home_dir_applied(&daemon_env(), Some("sub"));
    assert_same_path(applied.utf8("CTXLOOM_HOME"), "/work/here/sub");
}

#[test]
fn test_the_daemon_root_flag_leaves_the_project_root_alone() {
    let applied = home_dir_applied(&env(), Some("/elsewhere"));
    assert_eq!(applied.utf8("CTXLOOM_ROOT"), Some("/other"));
}

#[test]
fn test_a_root_named_by_the_flag_is_pinned_and_one_inherited_is_not() {
    let given = applied(&env(), Some("/proj")).expect("applied");
    assert_eq!(given.utf8(PINNED), Some("1"));
    let omitted = applied(&env(), None).expect("applied");
    assert_eq!(omitted.utf8(PINNED), None);
}
