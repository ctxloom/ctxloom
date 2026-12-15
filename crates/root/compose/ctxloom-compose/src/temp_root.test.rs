use super::*;
use process_env::EnvSnapshot;
use std::path::Path;

const ACCOUNT: &str = "/home/captain";

fn env(vars: &[(&str, &str)]) -> EnvSnapshot {
    EnvSnapshot::of(vars.iter().copied()).with_temp_dir("/var/folders/zz/T")
}

fn fs() -> std::sync::Arc<dyn file_system::Fs> {
    crate::fixtures::fs()
}

fn guarded(vars: &[(&str, &str)], data_dir: &str, root: &str) -> Result<(), LibError> {
    refuse(
        &env(vars),
        fs().as_ref(),
        Some(Path::new(ACCOUNT)),
        Path::new(data_dir),
        Path::new(root),
    )
}

fn refused(data_dir: &str, root: &str) -> LibError {
    LibError::TempRootOnRealStore {
        root: root.to_string(),
        home: data_dir.to_string(),
    }
}

/// A project under /tmp run against the account's own store is refused with its coded error.
#[test]
fn test_a_tmp_root_on_the_real_store_is_refused() {
    assert_eq!(
        guarded(&[], "/home/captain/.ctxloom", "/tmp/proj"),
        Err(refused("/home/captain/.ctxloom", "/tmp/proj"))
    );
}

/// A Claude Code scratchpad is under /tmp, so it needs no base of its own.
#[test]
fn test_an_agent_scratchpad_root_on_the_real_store_is_refused() {
    let root = "/tmp/claude-1000/proj/sess/scratchpad";
    assert!(matches!(
        guarded(&[], "/home/captain/.ctxloom", root),
        Err(LibError::TempRootOnRealStore { .. })
    ));
}

/// The process's own temporary directory (TMPDIR, as the snapshot carries it) counts, wherever it is.
#[test]
fn test_a_root_under_the_environments_temp_dir_is_refused() {
    assert!(matches!(
        guarded(&[], "/home/captain/.ctxloom", "/var/folders/zz/T/p"),
        Err(LibError::TempRootOnRealStore { .. })
    ));
}

/// /var/tmp and /dev/shm are temporary locations too.
#[test]
fn test_var_tmp_and_dev_shm_roots_are_refused() {
    for root in ["/var/tmp/p", "/dev/shm/p"] {
        assert!(matches!(
            guarded(&[], "/home/captain/.ctxloom", root),
            Err(LibError::TempRootOnRealStore { .. })
        ));
    }
}

/// A directory that merely shares /tmp's name as a prefix is not under it.
#[test]
fn test_a_sibling_sharing_the_tmp_prefix_is_not_temporary() {
    assert_eq!(guarded(&[], "/home/captain/.ctxloom", "/tmpfoo/p"), Ok(()));
}

/// A project in the user's own tree on the real store is the normal case.
#[test]
fn test_a_real_project_on_the_real_store_is_allowed() {
    assert_eq!(
        guarded(&[], "/home/captain/.ctxloom", "/home/captain/workspace/p"),
        Ok(())
    );
}

/// A sandbox data directory is what a temporary project should use.
#[test]
fn test_a_tmp_root_on_a_sandbox_data_dir_is_allowed() {
    assert_eq!(guarded(&[], "/tmp/sandbox/.ctxloom", "/tmp/proj"), Ok(()));
}

/// Anything under the real store counts as it, but a sibling sharing the name prefix does not.
#[test]
fn test_a_data_dir_under_the_real_store_is_real_and_a_prefix_sibling_is_not() {
    assert!(guarded(&[], "/home/captain/.ctxloom/x", "/tmp/p").is_err());
    assert_eq!(guarded(&[], "/home/captain/.ctxloom-rs", "/tmp/p"), Ok(()));
}

/// The real store is the passwd home's, never the environment's HOME: a moved HOME does not hide it, and a HOME that points at the data dir does not make a sandbox real.
#[test]
fn test_the_real_store_is_the_account_homes_not_the_environments() {
    assert!(guarded(
        &[("HOME", "/elsewhere")],
        "/home/captain/.ctxloom",
        "/tmp/p"
    )
    .is_err());
    assert_eq!(
        guarded(&[("HOME", "/tmp/sbx")], "/tmp/sbx/.ctxloom", "/tmp/p"),
        Ok(())
    );
}

/// The override variable, set non-empty, lets a temporary project use the real store on purpose.
#[test]
fn test_the_override_variable_allows_the_pair() {
    assert_eq!(
        guarded(
            &[(OVERRIDE_VARIABLE, "1")],
            "/home/captain/.ctxloom",
            "/tmp/p"
        ),
        Ok(())
    );
}

/// An empty override is no override.
#[test]
fn test_an_empty_override_does_not_allow_the_pair() {
    assert!(guarded(
        &[(OVERRIDE_VARIABLE, "")],
        "/home/captain/.ctxloom",
        "/tmp/p"
    )
    .is_err());
}

/// Where the account's home cannot be looked up there is nothing to compare, so nothing is refused (as the harness guard does).
#[test]
fn test_an_unknown_account_home_fails_open() {
    assert_eq!(
        refuse(
            &env(&[]),
            fs().as_ref(),
            None,
            Path::new("/home/captain/.ctxloom"),
            Path::new("/tmp/p")
        ),
        Ok(())
    );
}

/// A root that reaches the temporary directory by a detour that is not lexically under it is still temporary: it is resolved before it is compared.
#[test]
fn test_a_root_is_resolved_before_comparing() {
    let dir = crate::fixtures::root();
    let detour = Path::new("/usr/..").join(dir.root().strip_prefix("/").expect("absolute"));
    let env = EnvSnapshot::of([("X", "1")]).with_temp_dir("/nonexistent-base");
    let got = refuse(
        &env,
        fs().as_ref(),
        Some(Path::new(ACCOUNT)),
        Path::new("/home/captain/.ctxloom"),
        &detour,
    );
    assert!(matches!(got, Err(LibError::TempRootOnRealStore { .. })));
}

/// Through the wiring: a run whose data dir is the account's real store and whose working directory is under /tmp is refused before any command runs.
#[test]
fn test_wiring_new_refuses_a_tmp_cwd_on_the_real_store() {
    let real = os::host()
        .user_home()
        .expect("account home")
        .join(".ctxloom");
    let env = EnvSnapshot::of([("CTXLOOM_DATA_DIR", real.as_os_str())])
        .with_cwd("/tmp/some-scratch-project");
    let got = crate::Wiring::new(std::sync::Arc::new(env));
    assert!(matches!(got, Err(LibError::TempRootOnRealStore { .. })));
}

/// The same working directory on a sandbox data dir wires as before.
#[test]
fn test_wiring_new_allows_a_tmp_cwd_on_a_sandbox_data_dir() {
    let env = EnvSnapshot::of([("CTXLOOM_DATA_DIR", "/tmp/sandbox-home/.ctxloom")])
        .with_cwd("/tmp/some-scratch-project");
    assert!(crate::Wiring::new(std::sync::Arc::new(env)).is_ok());
}
