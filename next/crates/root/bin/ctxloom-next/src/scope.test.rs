use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use test_dir::TestDir;

use super::*;

fn real_fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("fs"))
}

fn args() -> Vec<String> {
    ["runner", "brave-otter", "run-1"]
        .map(String::from)
        .to_vec()
}

/// A host whose user manager answers: a `systemd-run` on the PATH and a bus in the runtime directory.
#[allow(
    clippy::disallowed_methods,
    reason = "a test makes a stand-in program and a bus file in its own directory"
)]
fn host_with_manager(dir: &TestDir) -> (EnvSnapshot, PathBuf) {
    let bin = dir.path().join("bin");
    let runtime = dir.path().join("runtime");
    std::fs::create_dir_all(&bin).expect("bin");
    std::fs::create_dir_all(&runtime).expect("runtime");
    std::fs::write(runtime.join("bus"), "").expect("bus");
    std::fs::write(bin.join("systemd-run"), "#!/bin/sh\n").expect("systemd-run");
    std::fs::set_permissions(
        bin.join("systemd-run"),
        std::fs::Permissions::from_mode(0o755),
    )
    .expect("executable");
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = EnvSnapshot::of([
        ("PATH", path.as_str()),
        ("XDG_RUNTIME_DIR", runtime.to_str().unwrap()),
    ]);
    (env, runtime)
}

/// Where a systemd user manager answers the runner is placed in a scope of its own, named for runners, and the
/// runtime directory the manager is reached through is asked for.
#[test]
fn a_runner_is_placed_in_a_scope_where_systemd_answers() {
    let dir = TestDir::new("scope-placement");
    let (env, runtime) = host_with_manager(&dir);
    let scope = SystemdScope::new(real_fs(), env, ScopeSettings::default());
    let mut log = Vec::new();
    let placed = scope.place("/p/ctxloom-next", &args(), &mut log);
    assert!(placed.program.ends_with("bin/systemd-run"), "{placed:?}");
    let said = placed.args.join(" ");
    assert!(said.contains("--user --scope"), "{said}");
    assert!(said.contains("--unit ctxloom-runner-"), "{said}");
    assert!(
        said.ends_with("-- /p/ctxloom-next runner brave-otter run-1"),
        "{said}"
    );
    assert_eq!(
        placed.env_unless_set,
        [("XDG_RUNTIME_DIR".into(), runtime.into_os_string())]
    );
    assert!(log.is_empty(), "nothing to say of a scope that was made");
}

/// Without a manager the runner is placed as it is, and the log says why it is in no scope.
#[test]
fn without_systemd_the_runner_is_placed_as_it_is_and_the_log_says_why() {
    let env = EnvSnapshot::of([("PATH", "/nonexistent")]);
    let scope = SystemdScope::new(real_fs(), env, ScopeSettings::default());
    let mut log = Vec::new();
    let placed = scope.place("/p/ctxloom-next", &args(), &mut log);
    assert_eq!(placed, Placed::as_is("/p/ctxloom-next", &args()));
    let said = String::from_utf8(log).unwrap();
    assert!(said.contains("systemd-run"), "{said}");
}

/// A setting that turns the scope off is obeyed without a word: it is no fault.
#[test]
fn a_setting_that_turns_the_scope_off_places_the_runner_as_it_is() {
    let dir = TestDir::new("scope-placement");
    let (env, _) = host_with_manager(&dir);
    let settings = ScopeSettings {
        daemon_scope: false,
        ..ScopeSettings::default()
    };
    let scope = SystemdScope::new(real_fs(), env, settings);
    let mut log = Vec::new();
    let placed = scope.place("/p/ctxloom-next", &args(), &mut log);
    assert_eq!(placed, Placed::as_is("/p/ctxloom-next", &args()));
    assert!(log.is_empty());
}
