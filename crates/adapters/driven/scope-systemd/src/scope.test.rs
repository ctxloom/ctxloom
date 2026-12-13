//! The scopes' argv, its fallback reasons and notices, and (where a systemd
//! user manager answers) a runaway killed alone by its own cap.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::settings::Settings;

presentation::english_for!(&[EN_US.1]);

const XDG_UNSET: &str = "XDG_RUNTIME_DIR";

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
    assert!(
        line.ends_with("-- /usr/bin/env -u INVOCATION_ID claude -p hi"),
        "{line}"
    );
}

/// The engine's environment is its own whole: the runtime directory `systemd-run` needs is added only when absent, and removed again before the program runs.
#[test]
fn test_engine_argv_adds_the_runtime_dir_only_when_absent_and_takes_it_out_again() {
    let mut without = BTreeMap::new();
    let (_, args) = engine_argv(&mut without);
    assert_eq!(without[RUNTIME_DIR_VARIABLE], "/run/user/1000");
    assert!(
        args.join(" ")
            .ends_with("-- /usr/bin/env -u INVOCATION_ID -u XDG_RUNTIME_DIR claude -p hi"),
        "{args:?}"
    );

    let mut with = BTreeMap::from([(RUNTIME_DIR_VARIABLE.to_string(), "/elsewhere".into())]);
    let (_, args) = engine_argv(&mut with);
    assert_eq!(with[RUNTIME_DIR_VARIABLE], "/elsewhere");
    assert!(!args.contains(&XDG_UNSET.to_string()), "{args:?}");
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
    assert_eq!(no_run.code(), "scope-systemd-no-systemd-run");
    assert!(no_run.english().contains("without a memory cap"));
    let no_bus = Uncapped::NoUserBus {
        runtime_dir: PathBuf::from("/run/user/7"),
    };
    assert_eq!(no_bus.code(), "scope-systemd-no-user-bus");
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

/// A filesystem holding what a reachable systemd user manager needs: `systemd-run` on `/usr/bin` and a bus in `/run/user/7`; `bare` holds neither.
fn host_with_systemd(present: bool) -> (std::sync::Arc<dyn Fs>, EnvSnapshot) {
    let fs = file_system::Rooted::temp().unwrap();
    if present {
        for file in ["usr/bin/systemd-run", "run/user/7/bus"] {
            let at = fs.root().join(file);
            fs.create_dir_all(at.parent().unwrap(), os::Mode::from_bits(0o755))
                .unwrap();
            fs.write_atomic(
                &at,
                b"",
                file_system::Perms::Exact(os::Mode::from_bits(0o644)),
            )
            .unwrap();
        }
    }
    let root = fs.root().display().to_string();
    let env = EnvSnapshot::of([
        ("PATH", format!("{root}/usr/bin")),
        (RUNTIME_DIR_VARIABLE, format!("{root}/run/user/7")),
    ]);
    (std::sync::Arc::new(fs), env)
}

fn silent() -> (Arc<std::sync::Mutex<Vec<String>>>, Say) {
    let said = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let into = Arc::clone(&said);
    (
        said,
        Arc::new(move |line: &str| into.lock().unwrap().push(line.to_string())),
    )
}

/// An engine's command is placed in a scope capped as the settings say, found from the filesystem and environment it was given.
#[test]
fn test_an_engine_is_placed_in_a_scope_capped_as_the_settings_say() {
    let (fs, env) = host_with_systemd(true);
    let settings = Settings {
        memory_max: Some("12G".to_string()),
        swap_max: "512M".to_string(),
        ..Settings::default()
    };
    let scope = EngineScope::new((fs, &env), &settings, silent().1).unwrap();
    let mut command_env = BTreeMap::new();
    let (program, args) = scope.place("claude", &["-p".to_string()], &mut command_env);
    assert!(program.ends_with("usr/bin/systemd-run"), "{program}");
    let line = args.join(" ");
    assert!(line.contains("-p MemoryMax=12G"), "{line}");
    assert!(line.contains("-p MemorySwapMax=512M"), "{line}");
    assert!(line.ends_with("claude -p"), "{line}");
}

/// With the memory cap off there is no engine placement at all.
#[test]
fn test_no_engine_placement_when_the_memory_cap_is_off() {
    let (fs, env) = host_with_systemd(true);
    let settings = Settings::resolve(
        &crate::settings::ConfigSays {
            memory_max: "none",
            ..Default::default()
        },
        &env,
    )
    .unwrap();
    assert!(EngineScope::new((fs, &env), &settings, silent().1).is_none());
}

/// Where no user manager answers an engine runs as it is, and the notice is said once however many commands are placed.
#[test]
fn test_an_engine_runs_as_it_is_and_says_so_once_where_no_manager_answers() {
    let (fs, env) = host_with_systemd(false);
    let (said, say) = silent();
    let scope = EngineScope::new((fs, &env), &Settings::default(), say).unwrap();
    for _ in 0..3 {
        let (program, args) = scope.place("claude", &["x".to_string()], &mut BTreeMap::new());
        assert_eq!((program.as_str(), args), ("claude", vec!["x".to_string()]));
    }
    let said = said.lock().unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("without a memory cap"), "{said:?}");
}

/// The daemon is placed in a scope of its own where a manager answers, as it is when the settings turn the scope off, and as it is with the reason where none answers.
#[test]
fn test_the_daemon_is_scoped_unless_turned_off_or_unreachable() {
    let args = ["daemon".to_string(), "supervise".to_string()];
    let (fs, env) = host_with_systemd(true);
    let placed = place_daemon(
        (fs.as_ref(), &env),
        &Settings::default(),
        ("/bin/ctxloom", &args),
    );
    assert!(placed.program.ends_with("systemd-run"), "{placed:?}");
    assert!(
        placed.args.join(" ").contains("--unit ctxloom-daemon-"),
        "{placed:?}"
    );
    assert!(placed.runtime_dir.is_some() && placed.uncapped.is_none());

    let off = Settings {
        daemon_scope: false,
        ..Settings::default()
    };
    let plain = place_daemon((fs.as_ref(), &env), &off, ("/bin/ctxloom", &args));
    assert_eq!(
        (plain.program.as_str(), &plain.args),
        ("/bin/ctxloom", &args.to_vec())
    );
    assert!(plain.uncapped.is_none(), "off is a choice, not a notice");

    let (bare, bare_env) = host_with_systemd(false);
    let unreachable = place_daemon(
        (bare.as_ref(), &bare_env),
        &Settings::default(),
        ("/bin/ctxloom", &args),
    );
    assert_eq!(unreachable.program, "/bin/ctxloom");
    assert_eq!(unreachable.uncapped, Some(Uncapped::NoSystemdRun));
}

/// An engine that outgrows its cap is OOM-killed alone: the process that placed it, and the next engine, go on. Skipped, saying so, where no user manager answers.
#[test]
fn test_a_runaway_engine_meets_its_own_cap_and_dies_alone() {
    let fs: Arc<dyn Fs> = Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap());
    let env = EnvSnapshot::from_process();
    if Reach::on_host(fs.as_ref(), &env).is_err() {
        eprintln!("SKIP test_a_runaway_engine_meets_its_own_cap_and_dies_alone: no systemd user manager answers here");
        return;
    }
    let settings = Settings {
        memory_max: Some("64M".to_string()),
        swap_max: "0".to_string(),
        ..Settings::default()
    };
    let scope = EngineScope::new((fs, &env), &settings, silent().1).unwrap();
    let run = |script: &str| {
        let mut command_env = BTreeMap::new();
        let (program, args) = scope.place(
            "/bin/sh",
            &["-c".to_string(), script.to_string()],
            &mut command_env,
        );
        let mut command = std::process::Command::new(program);
        command.args(args).env_clear().envs(command_env);
        command.output().unwrap()
    };
    let runaway =
        run("x=$(/usr/bin/head -c 400000000 /dev/zero | /usr/bin/tr '\\0' a); echo survived");
    assert!(!runaway.status.success(), "{runaway:?}");
    assert!(!String::from_utf8_lossy(&runaway.stdout).contains("survived"));
    let next = run("echo again");
    assert_eq!(next.stdout, b"again\n", "{next:?}");
}
