//! The scopes' argv, its fallback reasons and notices, and (where a systemd
//! user manager answers) a runaway killed alone by its own cap.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;

presentation::english_for!(&[EN_US.1]);

fn reach() -> Reach {
    let there = |path: &Path| path.starts_with("/usr/bin") || path.starts_with("/run/user/1000");
    Reach::probe("/opt/bin:/usr/bin", Path::new("/run/user/1000"), there).unwrap()
}

fn engine_argv(env: &mut BTreeMap<String, String>) -> Argv {
    reach().engine(
        "ctxloom-engine-1-0",
        ("8G", "1G"),
        "claude",
        &["-p".to_string(), "hi".to_string()],
        env,
    )
}

/// An engine's command is run by `systemd-run` in a scope of its own, capped on memory and swap, and its program and arguments come last and untouched.
#[test]
fn test_engine_argv_runs_the_program_in_a_capped_scope_of_its_own() {
    let mut env = BTreeMap::from([(RUNTIME_DIR_VARIABLE.to_string(), "/run/user/1000".into())]);
    let (program, args) = engine_argv(&mut env);
    assert_eq!(program, "/usr/bin/systemd-run");
    let line = args.join(" ");
    assert!(line.starts_with("--user --scope"), "{line}");
    for wanted in [
        "--unit ctxloom-engine-1-0",
        "-p MemoryMax=8G",
        "-p MemorySwapMax=1G",
        "-p OOMPolicy=continue",
        "--collect",
    ] {
        assert!(line.contains(wanted), "{wanted} missing from {line}");
    }
    assert!(line.ends_with("-- claude -p hi"), "{line}");
}

/// The engine's environment is its own whole: the runtime directory `systemd-run` needs is added only when absent, and removed again before the program runs.
#[test]
fn test_engine_argv_adds_the_runtime_dir_only_when_absent_and_takes_it_out_again() {
    let mut without = BTreeMap::new();
    let (_, args) = engine_argv(&mut without);
    assert_eq!(without[RUNTIME_DIR_VARIABLE], "/run/user/1000");
    assert!(
        args.join(" ")
            .ends_with("-- /usr/bin/env -u XDG_RUNTIME_DIR claude -p hi"),
        "{args:?}"
    );

    let mut with = BTreeMap::from([(RUNTIME_DIR_VARIABLE.to_string(), "/elsewhere".into())]);
    let (_, args) = engine_argv(&mut with);
    assert_eq!(with[RUNTIME_DIR_VARIABLE], "/elsewhere");
    assert!(!args.contains(&"/usr/bin/env".to_string()), "{args:?}");
}

/// The daemon's scope has no cap, only OOMPolicy=continue, so a runaway elsewhere never stops it and nothing it hosts is stopped with its launcher.
#[test]
fn test_daemon_argv_is_a_scope_of_its_own_without_a_cap() {
    let (program, args) = reach().daemon(
        "ctxloom-daemon-1-0",
        "/bin/ctxloom",
        &["daemon".to_string(), "supervise".to_string()],
    );
    assert_eq!(program, "/usr/bin/systemd-run");
    let line = args.join(" ");
    assert!(line.contains("--unit ctxloom-daemon-1-0"), "{line}");
    assert!(line.contains("-p OOMPolicy=continue"), "{line}");
    assert!(!line.contains("MemoryMax"), "{line}");
    assert!(line.ends_with("-- /bin/ctxloom daemon supervise"), "{line}");
}

/// Without `systemd-run` on the PATH, no cap can be had, and the reason is typed.
#[test]
fn test_probe_without_systemd_run_says_so() {
    let found = Reach::probe("/opt/bin", Path::new("/run/user/1000"), |_| true);
    assert!(found.is_ok());
    let found = Reach::probe("/opt/bin:/usr/bin", Path::new("/run/user/1000"), |_| false);
    assert_eq!(found, Err(Uncapped::NoSystemdRun));
}

/// With `systemd-run` but no bus in the runtime directory (a container), no cap can be had, and the reason names the directory.
#[test]
fn test_probe_without_a_user_bus_names_the_runtime_dir() {
    let only_the_program = |path: &Path| path.ends_with("systemd-run");
    let found = Reach::probe("/usr/bin", Path::new("/run/user/1000"), only_the_program);
    assert_eq!(
        found,
        Err(Uncapped::NoUserBus {
            runtime_dir: PathBuf::from("/run/user/1000")
        })
    );
}

/// Each notice has a crate-prefixed code, its args and an en-US message that says the engines run uncapped and what to do.
#[test]
fn test_each_uncapped_notice_has_a_code_args_and_a_message() {
    let no_run = Uncapped::NoSystemdRun;
    assert_eq!(no_run.code(), "host-launcher-no-systemd-run");
    assert!(no_run.english().contains("without a memory cap"));
    let no_bus = Uncapped::NoUserBus {
        runtime_dir: PathBuf::from("/run/user/7"),
    };
    assert_eq!(no_bus.code(), "host-launcher-no-user-bus");
    assert_eq!(no_bus.args().len(), 1);
    assert!(
        no_bus.english().contains("/run/user/7"),
        "{}",
        no_bus.english()
    );
}

/// Two scope names of one process differ, so two engines never ask for one.
#[test]
fn test_unit_names_are_unique_within_a_process() {
    assert_ne!(unit_name("engine"), unit_name("engine"));
    assert!(unit_name("engine").starts_with("ctxloom-engine-"));
}

/// The runtime directory is the variable's when set and not empty, else the one of the real user the process's status names, else a path nothing is at.
#[test]
fn test_runtime_dir_prefers_the_variable_then_the_users_own() {
    let status = "Name:\tx\nUid:\t1234\t1234\t1234\t1234\n";
    assert_eq!(runtime_dir_of(Some("/v"), status), PathBuf::from("/v"));
    assert_eq!(
        runtime_dir_of(Some(""), status),
        PathBuf::from("/run/user/1234")
    );
    assert_eq!(
        runtime_dir_of(None, status),
        PathBuf::from("/run/user/1234")
    );
    assert_eq!(runtime_dir_of(None, ""), PathBuf::from("/nonexistent"));
}
