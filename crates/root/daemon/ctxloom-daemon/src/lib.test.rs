//! What the daemon's server half builds for a call it serves: the caller's
//! wiring and environment, its temporary directory, a child's plan, the log.

use std::collections::BTreeMap;
use std::path::Path;

use super::{logger, served_exit};
use ctxloom_compose::daemon::{caller_env, caller_temp, caller_wiring, spawn_waits_on};

/// `daemon serve` that lost the single-instance lock to another daemon exits as a decline (20, a
/// lock another process holds), and one that could not serve exits as a failure (32) (owner ruling
/// 2026-11-18, daemon cluster's cap).
#[test]
fn a_daemon_that_lost_the_lock_declines_and_one_that_could_not_serve_failed() {
    use super::serve::Unserved;
    use cli_support::Exit;
    assert_eq!(served_exit(Ok(())).ok(), Some(Exit::OK));
    assert_eq!(
        served_exit(Err(Unserved::Held { lock: "l".into() }))
            .err()
            .map(|f| f.exit),
        Some(Exit::REFUSED)
    );
    assert_eq!(
        served_exit(Err(Unserved::Failed("no store".into())))
            .err()
            .map(|f| f.exit),
        Some(Exit::FAILED)
    );
}
/// A client whose spawned daemon exited waits on only when it lost the lock to another daemon,
/// which advertises; any other exit or a signal means no daemon is coming and the wait ends (same
/// ruling).
#[test]
fn a_spawn_wait_goes_on_only_for_a_daemon_that_lost_the_lock() {
    use super::serve::Unserved;
    let lost = served_exit(Err(Unserved::Held { lock: "l".into() })).expect_err("a decline");
    let lost = i32::from(lost.exit.code(false));
    assert!(spawn_waits_on(Some(lost)), "another daemon holds the lock");
    let failed = served_exit(Err(Unserved::Failed("x".into()))).expect_err("a failure");
    assert!(!spawn_waits_on(Some(i32::from(failed.exit.code(false)))));
    assert!(!spawn_waits_on(Some(0)), "it served and exited");
    assert!(!spawn_waits_on(None), "a signal ended it");
}
/// A launch hands the daemon where its launcher finds its user's settings (claude config dir, XDG
/// bases) and nothing else of the launcher's environment, including no credentials and no empty
/// values (T21, S7).
#[test]
fn a_launch_names_where_its_launcher_finds_its_users_settings() {
    let caller: BTreeMap<String, String> = [
        ("CLAUDE_CONFIG_DIR", "/home/alice/.claude-work"),
        ("XDG_CONFIG_HOME", "/home/alice/.cfg"),
        ("XDG_STATE_HOME", ""),
        ("ANTHROPIC_API_KEY", "k"), // gitleaks:allow
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let places = super::settings_places(&caller);
    assert_eq!(
        places.keys().map(String::as_str).collect::<Vec<_>>(),
        ["CLAUDE_CONFIG_DIR", "XDG_CONFIG_HOME"]
    );
}
/// The daemon's log is opened where it starts and written through that handle, so a line said after
/// the log or its home was removed recreates nothing (j000100; owner 2026-11-17).
#[test]
fn the_log_is_opened_at_the_start_and_never_made_again() {
    let root = crate::fixtures::root();
    let home = root.root().join("home");
    let log = home.join(".ctxloom/daemon/daemon.log");
    let mut say = logger(crate::fixtures::fs(), log.clone());
    assert!(
        crate::fixtures::exists(log.parent().unwrap()),
        "made at the start"
    );
    say("serving");
    let text = crate::fixtures::fs().read_to_string(&log).unwrap();
    let line: serde_json::Value = serde_json::from_str(text.trim_end()).expect("one envelope");
    assert_eq!(line["type"], "ctxloom.cli.v1.DaemonLog", "{text}");
    assert_eq!(line["value"]["message"], "serving", "{text}");
    assert!(line["value"]["at"].is_u64(), "{text}");
    assert!(text.ends_with('\n') && text.lines().count() == 1, "{text}");
    crate::fixtures::fs().remove_file(&log).unwrap();
    say("the discovery file was removed: exiting");
    assert!(!crate::fixtures::exists(&log), "the log made again");
    crate::fixtures::remove_dir(home.join(".ctxloom"));
    say("the single-instance lock file was replaced or removed: exiting");
    say("exited");
    assert!(
        !crate::fixtures::exists(home.join(".ctxloom")),
        "made again"
    );
}
/// A call the daemon serves is read as a process at the caller's directory and environment, with
/// ctxloom's own home as its home and the caller's home its own; a named project becomes
/// `CTXLOOM_ROOT` over the caller's, as the platform compares names (step 10a U2).
#[test]
fn a_callers_process_has_ctxlooms_home_and_keeps_the_callers_own() {
    let own = Path::new("C:\\own");
    for (flavor, caller, root) in [
        (os::Flavor::Windows, "USERPROFILE", "Ctxloom_Root"),
        (os::Flavor::Unix, "HOME", "CTXLOOM_ROOT"),
    ] {
        let env = [(caller, "C:\\caller"), (root, "C:\\elsewhere")];
        let rooted = caller_env(
            flavor,
            Path::new("C:\\tmp"),
            ("C:\\work", Some("C:\\work")),
            env,
        );
        assert_eq!(rooted.utf8("CTXLOOM_ROOT"), Some("C:\\work"), "{flavor:?}");
        assert_eq!(
            rooted.home(),
            Some(std::ffi::OsStr::new("C:\\caller")),
            "{flavor:?}"
        );
        assert_eq!(rooted.cwd().unwrap(), Path::new("C:\\work"));
        let kept = caller_env(flavor, Path::new("C:\\tmp"), ("C:\\work", None), env);
        assert_eq!(
            kept.utf8("CTXLOOM_ROOT"),
            Some("C:\\elsewhere"),
            "{flavor:?}"
        );
    }
    let wiring = caller_wiring(
        own,
        Path::new("/tmp"),
        ("/work", None),
        [("HOME", "/caller")],
    );
    assert_eq!(wiring.home(), own);
    if os::host().flavor() == os::Flavor::Unix {
        assert_eq!(wiring.user_home().as_deref(), Some(Path::new("/caller")));
    }
}
/// `pairs` as a snapshot's variables.
fn vars_of(pairs: &[(&str, &str)]) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).into(), (*value).into()))
        .collect()
}
/// A call's temporary directory is the caller's, read from its environment as the platform's
/// standard library reads it, never the daemon's own (owner ruling 2026-11-18).
#[test]
fn a_calls_temporary_directory_is_the_callers() {
    use os::Flavor::{Unix, Windows};
    let own = Path::new("/daemon-tmp");
    let temp = |flavor, pairs: &[(&str, &str)]| caller_temp(flavor, &vars_of(pairs), own);
    assert_eq!(
        temp(Unix, &[("TMPDIR", "/her/tmp"), ("HOME", "/h")]),
        Path::new("/her/tmp")
    );
    assert_eq!(temp(Unix, &[("HOME", "/h")]), Path::new("/tmp"));
    assert_eq!(
        temp(Unix, &[("TMPDIR", ""), ("HOME", "/h")]),
        Path::new("/tmp")
    );
    assert_eq!(
        temp(Windows, &[("tmp", "C:\\a"), ("TEMP", "C:\\t")]),
        Path::new("C:\\a")
    );
    assert_eq!(
        temp(Windows, &[("Temp", "C:\\t"), ("UserProfile", "C:\\u")]),
        Path::new("C:\\t")
    );
    assert_eq!(
        temp(Windows, &[("USERPROFILE", "C:\\u")]),
        Path::new("C:\\u")
    );
    assert_eq!(temp(Windows, &[("windir", "C:\\W")]), Path::new("C:\\W"));
    let snapshot = caller_env(Unix, own, ("/work", None), [("TMPDIR", "/her/tmp")]);
    assert_eq!(snapshot.temp_dir(), Path::new("/her/tmp"));
}
/// A call carrying no environment falls back to the daemon's own temporary directory.
#[test]
fn a_call_with_no_environment_is_in_the_daemons_temporary_directory() {
    let own = Path::new("/daemon-tmp");
    assert_eq!(caller_temp(os::Flavor::Unix, &[], own), own);
    assert_eq!(caller_temp(os::Flavor::Windows, &[], own), own);
    let snapshot = caller_env(os::Flavor::Unix, own, ("/work", None), []);
    assert_eq!(snapshot.temp_dir(), own);
}
/// The daemon plans a child as a process in its project would, so a profile naming a bundle
/// installed from a remote resolves instead of raising a fatal finding (claim B).
#[test]
fn a_childs_plan_reads_the_bundles_installed_from_remotes() {
    let (root, dir) = crate::fixtures::project_with_a_remote_bundle();
    let home = root.root().join("home");
    let env = BTreeMap::from([(
        crate::fixtures::home_var().to_string(),
        home.display().to_string(),
    )]);
    let previewed = super::child_plan(
        &home,
        Path::new("/tmp"),
        "claude-code",
        "orch",
        &dir,
        &env,
        true,
    )
    .expect("planned");
    let said: Vec<String> = previewed.fatal.iter().map(|f| f.text.clone()).collect();
    assert!(said.is_empty(), "fatal findings: {said:?}");
}

// ---- the engines the daemon hosts children on (from the wiring's commands)

use super::hosted_engines;
use ::process_env::EnvSnapshot;
use ctxloom_compose::Wiring;

/// The daemon hosts children on claude-code and opencode by name, and those are exactly the child
/// engines the sessions policy grants every delivery, so an adapter added here is granted there too
/// (T18, OD-58).
#[test]
fn the_daemon_hosts_children_on_claude_and_opencode() {
    let env = EnvSnapshot::of([(ctxloom_compose::fixtures::home_var(), "/nowhere")]);
    let wiring = Wiring::new(std::sync::Arc::new(env)).unwrap();
    let names: Vec<String> = hosted_engines(&wiring, "ctxloom")
        .iter()
        .map(|engine| engine.name().to_string())
        .collect();
    assert_eq!(names, ["claude-code", "opencode"]);
    assert_eq!(names, session_policies::CHILD_ENGINES);
}

/// Each hosted engine's adapter declares the same deliveries as the sessions domain's table, so a
/// send the aggregate accepts is one the adapter can write.
#[test]
fn the_sessions_table_of_deliveries_is_the_adapters() {
    let env = EnvSnapshot::of([(ctxloom_compose::fixtures::home_var(), "/nowhere")]);
    let wiring = Wiring::new(std::sync::Arc::new(env)).unwrap();
    for engine in hosted_engines(&wiring, "ctxloom") {
        let adapter: Vec<&str> = engine
            .child
            .deliveries()
            .iter()
            .map(|delivery| delivery.name())
            .collect();
        let table: Vec<&str> = sessions::engine_deliveries(engine.name())
            .iter()
            .map(|delivery| sessions::delivery_word(*delivery))
            .collect();
        assert_eq!(adapter, table, "{}", engine.name());
    }
}
/// What `engine` prepares for a child's home at `/h` (no context, no
/// permissions): its files and seeds, by path, as text.
fn prepared(engine: &dyn run_ports::Engine) -> Vec<(String, String)> {
    let prepared = engine
        .prepare(&run_ports::PrepareRequest {
            home: "/h".to_string(),
            context: String::new(),
            offered: Vec::new(),
            interactive: false,
            cwd: Some("/work".to_string()),
            existing: std::collections::BTreeMap::new(),
            permissions: None,
            session_home: run_ports::SessionHome::Session,
            surfaces: run_ports::LaunchSurfaces::default(),
        })
        .unwrap();
    prepared
        .files
        .iter()
        .chain(&prepared.seeds)
        .map(|file| {
            (
                file.rel.clone(),
                String::from_utf8_lossy(&file.bytes).into_owned(),
            )
        })
        .collect()
}
/// The hosted engines are composed as every launch's are: callbacks run the running program,
/// claude's settings start from the user's, and opencode seeds the user's recent models (owner
/// 2026-11-12; rulings 163, 169, 167).
#[test]
fn the_hosted_engines_are_composed_as_every_launchs_are() {
    let dir = ctxloom_compose::fixtures::root();
    let home = dir.root().join("home");
    let state = dir.root().join("state");
    ctxloom_compose::fixtures::mkdirs(home.join(".claude"));
    ctxloom_compose::fixtures::mkdirs(state.join("opencode"));
    ctxloom_compose::fixtures::put_mode(
        home.join(".claude/settings.json"),
        r#"{"theme": "hers-alone"}"#,
        0o644,
    );
    ctxloom_compose::fixtures::put_mode(
        state.join("opencode/model.json"),
        r#"{"recent":["hers"]}"#,
        0o644,
    );
    let env = EnvSnapshot::of([
        (
            ctxloom_compose::fixtures::home_var(),
            home.to_str().unwrap(),
        ),
        ("XDG_STATE_HOME", state.to_str().unwrap()),
    ]);
    let wiring = Wiring::new(std::sync::Arc::new(env)).unwrap();
    let hosted = hosted_engines(&wiring, "ctxloom-elsewhere");
    let claude = prepared(&*hosted[0].engine);
    let settings = claude
        .iter()
        .find(|(rel, _)| rel == "settings.json")
        .map(|(_, text)| text.clone())
        .expect("claude's settings");
    assert!(settings.contains("hers-alone"), "{settings}");
    assert!(
        claude.iter().any(|(rel, text)| rel == "ctxloom-hooks.json"
            && text.contains(r#""command": "ctxloom-elsewhere""#)),
        "{claude:?}"
    );
    let opencode = prepared(&*hosted[1].engine);
    assert!(
        opencode.iter().any(|(_, text)| text.contains("\"hers\"")),
        "her recent models seeded: {opencode:?}"
    );
    assert!(
        opencode
            .iter()
            .any(|(_, text)| text.contains("ctxloom-elsewhere")),
        "{opencode:?}"
    );
}

/// The daemon's catalog renders each of its five project-move error samples, so the move's messages
/// reach the binary that composes the catalogs.
#[test]
fn the_daemons_catalog_renders_every_move_sample_it_hands_the_binary() {
    let catalog = presentation::Catalog::en_us(&super::catalog_sources()).expect("a catalog");
    let samples = super::diagnostic_samples();
    let moves: Vec<_> = samples
        .iter()
        .filter(|sample| sample.code().starts_with("ctxloom-daemon-project-move-"))
        .collect();
    assert_eq!(moves.len(), 6, "one sample of each move error");
    for sample in moves {
        if let Err(unrendered) = catalog.render(sample.as_ref()) {
            panic!("{} does not render: {unrendered:?}", sample.code());
        }
    }
}

/// The git user of a child whose project is in a temporary location and whose launcher's data
/// directory is the account's real store is still read on the daemon's side: the client guard
/// (`ctxloom_compose::temp_root`) refuses the launcher's command, and never turns this read into
/// a silent none.
#[test]
fn a_temp_child_project_on_the_real_store_still_yields_its_git_user() {
    let dir = ctxloom_compose::fixtures::root();
    let home = dir.root().join("home");
    let project = dir.root().join("proj");
    ctxloom_compose::fixtures::mkdirs(&home);
    ctxloom_compose::fixtures::mkdirs(&project);
    ctxloom_compose::fixtures::put_mode(
        home.join(".gitconfig"),
        "[user]\n\tname = Alice Example\n\temail = alice@example.com\n",
        0o644,
    );
    let real_store = os::host()
        .user_home()
        .expect("the account has a home")
        .join(".ctxloom");
    let env = BTreeMap::from([
        (
            "CTXLOOM_DATA_DIR".to_string(),
            real_store.display().to_string(),
        ),
        (
            "PATH".to_string(),
            EnvSnapshot::from_process()
                .utf8("PATH")
                .unwrap_or_default()
                .to_string(),
        ),
        ("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()),
    ]);
    let got = super::child_git_user(dir.root(), Some(&home), project.to_str().unwrap(), &env);
    assert_eq!(
        got,
        Some(run_ports::GitUser {
            name: "Alice Example".to_string(),
            email: "alice@example.com".to_string(),
        })
    );
}
