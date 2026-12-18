use ports::{Project, ProjectIdentity};

use super::{output_root, run_env, sync_at_start, Told};
use process_env::EnvSnapshot;
use std::path::{Path, PathBuf};

fn project() -> Project {
    Project {
        id: "calm-otter".to_string(),
        root: Some("/work/proj".to_string()),
        store: "/h/.ctxloom/projects/calm-otter/ctxloom.db".into(),
        legacy_dissent: None,
    }
}

/// A project already told is handed to the use case as it was, with no second lookup before the store is opened.
#[test]
fn a_project_already_told_is_told_again_as_it_was() {
    let mut told = Told(project());
    assert_eq!(told.for_write(None).unwrap(), project());
    assert_eq!(told.for_read(None).unwrap(), Some(project()));
    assert_eq!(told.every_project().unwrap(), vec![project()]);
    assert_eq!(told.rootless_directory().unwrap(), None);
}

// Step 1b-ii, and the journey's promise: Alice leaves by deleting `.ctxloom`
// and `~/.ctxloom`, so a project that is told for a run is marked inside
// `.ctxloom` (the registry's marker setting), never at the work root.
mod told {
    use std::collections::VecDeque;
    use std::path::Path;
    use std::sync::Arc;

    use coded_diagnostic::Diagnostic;
    use file_system::{Fs, Perms, Rooted};
    use os::Mode;
    use ports::Names;
    use project_registry::Environment;

    use super::super::tell_project;

    struct Scripted(VecDeque<&'static str>);

    impl Names for Scripted {
        fn task_id(&mut self) -> String {
            unreachable!("a project is named with three words")
        }
        fn task_id_for(&mut self, _: &str, _: u64) -> String {
            unreachable!("a project is named with three words")
        }
        fn project_id(&mut self) -> String {
            self.0.pop_front().expect("a name was scripted").to_string()
        }
    }

    /// `path`, absolute and spelled the unix way, as the host spells it
    /// (`C:\\work\\proj` on Windows): the fixture's paths are the host's.
    fn at(path: &str) -> String {
        os::host().flavor().from_top(path)
    }

    fn world() -> (Arc<Rooted>, Environment) {
        let fs = Arc::new(Rooted::temp_with_cwd(Path::new(&at("/work/proj"))).unwrap());
        fs.create_dir_all(Path::new(&at("/work/proj")), Mode::from_bits(0o755))
            .unwrap();
        fs.create_dir_all(Path::new(&at("/home/u")), Mode::from_bits(0o755))
            .unwrap();
        let env = Environment {
            home: Some(at("/home/u").into()),
            data_dir: Some(at("/home/u/.ctxloom").into()),
            root: None,
            project_id: None,
        };
        (fs, env)
    }

    fn text(fs: &Rooted, path: &str) -> Option<String> {
        fs.read_to_string(Path::new(path)).ok()
    }

    fn mark(fs: &Rooted, path: &str, id: &str) {
        if let Some(dir) = Path::new(path).parent() {
            fs.create_dir_all(dir, Mode::from_bits(0o755)).unwrap();
        }
        fs.write_atomic(
            Path::new(path),
            format!("{id}\n").as_bytes(),
            Perms::Exact(Mode::from_bits(0o644)),
        )
        .unwrap();
    }

    /// A run in an unmarked project names it and marks it inside `.ctxloom`, never at the work root, so deleting `.ctxloom` leaves nothing behind.
    #[test]
    fn a_new_project_is_named_and_marked_inside_ctxloom_alone() {
        let (fs, env) = world();
        let project = tell_project(fs.clone(), env, Scripted(["jolly-mute-magma"].into())).unwrap();
        assert_eq!(project.id, "jolly-mute-magma");
        assert_eq!(project.root.as_deref(), Some(at("/work/proj").as_str()));
        assert_eq!(
            text(&fs, &at("/work/proj/.ctxloom/project")).as_deref(),
            Some("jolly-mute-magma\n")
        );
        assert!(!fs.exists(Path::new(&at("/work/proj/.project-id"))).unwrap());
    }

    /// A marked project keeps its name on the next run and draws no new one.
    #[test]
    fn the_same_project_is_told_again_as_it_was() {
        let (fs, env) = world();
        tell_project(
            fs.clone(),
            env.clone(),
            Scripted(["jolly-mute-magma"].into()),
        )
        .unwrap();
        // No second name is scripted: none may be drawn.
        let again = tell_project(fs.clone(), env, Scripted(VecDeque::new())).unwrap();
        assert_eq!(again.id, "jolly-mute-magma");
        assert!(!fs.exists(Path::new(&at("/work/proj/.project-id"))).unwrap());
    }

    /// A legacy root `.project-id` keeps its id, is adopted into `.ctxloom`, and is left where it is.
    #[test]
    fn a_legacy_root_marker_keeps_its_id_and_is_adopted_into_ctxloom() {
        let (fs, env) = world();
        mark(&fs, &at("/work/proj/.project-id"), "calm-otter");
        let project = tell_project(fs.clone(), env, Scripted(VecDeque::new())).unwrap();
        assert_eq!(project.id, "calm-otter");
        assert_eq!(
            text(&fs, &at("/work/proj/.ctxloom/project")).as_deref(),
            Some("calm-otter\n")
        );
        // The root marker is left where it is.
        assert_eq!(
            text(&fs, &at("/work/proj/.project-id")).as_deref(),
            Some("calm-otter\n")
        );
    }

    /// Retired markers that disagree with each other are refused with the registry's marker-conflict code: there is no
    /// `.ctxloom/project` to adopt one into, and none is picked.
    #[test]
    fn retired_markers_that_disagree_are_refused_with_the_registrys_code() {
        let (fs, env) = world();
        mark(&fs, &at("/work/proj/.project-id"), "calm-otter");
        mark(&fs, &at("/work/proj/.ctxloom/project-id"), "bold-heron");
        let refused = tell_project(fs, env, Scripted(VecDeque::new())).unwrap_err();
        assert_eq!(refused.code(), "project-registry-marker-conflict");
    }

    /// A retired marker that differs from `.ctxloom/project` is not the project: the marker's id stands, nothing is
    /// refused, and the retired file is left as it was.
    #[test]
    fn a_retired_marker_that_differs_from_the_marker_is_not_the_project() {
        let (fs, env) = world();
        mark(&fs, &at("/work/proj/.project-id"), "calm-otter");
        mark(&fs, &at("/work/proj/.ctxloom/project"), "bold-heron");
        let project = tell_project(fs.clone(), env, Scripted(VecDeque::new())).unwrap();
        assert_eq!(project.id, "bold-heron");
        assert_eq!(
            text(&fs, &at("/work/proj/.project-id")).as_deref(),
            Some("calm-otter\n")
        );
        assert_eq!(
            text(&fs, &at("/work/proj/.ctxloom/project")).as_deref(),
            Some("bold-heron\n")
        );
    }
}

/// The engine is given ctxloom's home by name: the run's environment carries the resolved home under the variable whatever the caller had set, beside everything the caller had.
#[test]
fn the_run_environment_names_the_resolved_home() {
    let caller = EnvSnapshot::of([
        ("HOME", "/home/u"),
        ("PATH", "/bin"),
        ("CTXLOOM_DATA_DIR", "/old"),
    ]);
    let env = run_env(&caller, Path::new("/home/u"));
    assert_eq!(
        env.get("CTXLOOM_DATA_DIR").map(String::as_str),
        Some("/home/u")
    );
    assert_eq!(env.get("HOME").map(String::as_str), Some("/home/u"));
    assert_eq!(env.get("PATH").map(String::as_str), Some("/bin"));
}

/// On Windows names compare case-insensitively and PATH is usually spelled `Path`, so the run's environment keys every name uppercased for the run's PATH, the engines' allowlists and the permits to find it.
#[test]
fn on_windows_the_run_environment_keys_each_name_as_the_platform_compares_it() {
    let caller = EnvSnapshot::of([
        ("USERPROFILE", r"C:\Users\u"),
        ("Path", r"C:\Windows;C:\bin"),
        ("SystemRoot", r"C:\Windows"),
        ("ctxloom_permit_acme_token", "t"),
    ])
    .with_flavor(os::Flavor::Windows);
    let env = run_env(&caller, Path::new(r"C:\Users\u\.ctxloom-rs"));
    let names: Vec<&str> = env.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "CTXLOOM_DATA_DIR",
            "CTXLOOM_PERMIT_ACME_TOKEN",
            "PATH",
            "SYSTEMROOT",
            "USERPROFILE"
        ]
    );
    assert_eq!(env["PATH"], r"C:\Windows;C:\bin");
}

/// On unix a name is its own, so `Path` and `PATH` stay two variables.
#[test]
fn on_unix_the_run_environment_keeps_each_name_as_it_is() {
    let caller = EnvSnapshot::of([("Path", "/x"), ("PATH", "/bin")]).with_flavor(os::Flavor::Unix);
    let env = run_env(&caller, Path::new("/home/u"));
    assert_eq!(env["Path"], "/x");
    assert_eq!(env["PATH"], "/bin");
}

// The second gap of the listener spike: the run waits for its engine in a
// BLOCKING call, so a task spawned on the run's runtime (the listener) must
// make progress while it waits. The test forces the interleaving: the
// "engine wait" is a blocking receive that only the spawned task can satisfy.
mod runtime_shape {
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::frontend::run_runtime;

    /// Spawn a task that signals, then block the driving thread on a std
    /// channel, as `Running::finish` blocks on a process: whether the signal
    /// arrived while blocked.
    fn signalled_while_blocked(runtime: &tokio::runtime::Runtime, wait: Duration) -> bool {
        let (tx, rx) = mpsc::channel();
        runtime.block_on(async move {
            tokio::spawn(async move {
                let _ = tx.send(());
            });
            // Blocking, on the thread that drives the use case.
            rx.recv_timeout(wait).is_ok()
        })
    }

    /// The run waits for its engine in a blocking call, so a task spawned on the run's runtime (the listener) still makes progress while it waits.
    #[test]
    fn a_task_on_the_run_runtime_progresses_while_the_blocking_wait_holds_the_driver() {
        let runtime = run_runtime().unwrap();
        // A generous bound: the task is runnable at once, so this passes as
        // soon as a worker runs it; it fails (never hangs) if none can.
        assert!(signalled_while_blocked(&runtime, Duration::from_secs(30)));
    }

    /// The control for the test above: on a current-thread runtime the same interleaving starves, so the multi-thread result means something.
    #[test]
    fn a_current_thread_runtime_starves_the_same_task() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(!signalled_while_blocked(
            &runtime,
            Duration::from_millis(200)
        ));
    }
}

/// A session's outputs go under `output.dir`, relative to the project root unless absolute, and a trailing slash adds nothing.
#[test]
fn the_output_root_is_the_output_directory_against_the_project_root() {
    let project = Path::new("/work/proj");
    assert_eq!(
        output_root(project, "ctxloom/"),
        PathBuf::from("/work/proj/ctxloom")
    );
    assert_eq!(
        output_root(project, "notes/sessions"),
        PathBuf::from("/work/proj/notes/sessions")
    );
    assert_eq!(output_root(project, "/var/out/"), PathBuf::from("/var/out"));
}

/// With `sync.on_run: missing` a run installs what profiles reference and lacks, saying so; `none` pulls nothing; a failed pull (offline) is said and the run goes on; one that installed nothing says nothing.
#[test]
fn a_run_installs_the_missing_dependencies_at_its_start_unless_on_run_is_none() {
    use library_application::OnRun;
    use std::cell::Cell;
    let asked = Cell::new(0);
    let pull = |answer: Result<u64, coded_diagnostic::Report>| {
        let asked = &asked;
        move || {
            asked.set(asked.get() + 1);
            answer
        }
    };
    assert!(sync_at_start(OnRun::None, pull(Ok(3))).is_empty());
    assert_eq!(asked.get(), 0, "none pulls nothing");
    assert!(sync_at_start(OnRun::Missing, pull(Ok(0))).is_empty());
    assert_eq!(asked.get(), 1);
    use library_application::Notice;
    assert!(matches!(
        &sync_at_start(OnRun::Missing, pull(Ok(2)))[..],
        [Notice::DependenciesInstalled { count: 2 }]
    ));
    let failed = coded_diagnostic::Report::new("deps-application-pull-failed")
        .arg("count", 1u64)
        .arg("refs", "ctxloom+git://h/r//bundles/a");
    let said = sync_at_start(OnRun::Missing, pull(Err(failed.clone())));
    // The pull's own diagnostic is the notice's cause, whole.
    assert!(
        matches!(&said[..], [Notice::DependenciesNotInstalled { cause }] if *cause == failed),
        "{said:?}"
    );
}

// Owner ruling 112: the git identity a session home is seeded with is git's
// own answer in the project, in the caller's environment: either part known
// is an identity, neither is none.
mod git_identity {
    use std::sync::Arc;

    use process_env::EnvSnapshot;

    use super::super::git_user;
    use crate::fixtures::{mkdirs, put_mode, root};
    use crate::Wiring;

    /// The identity git answers under a home whose global config is `config`.
    fn asked(config: &str) -> Option<run_ports::GitUser> {
        let dir = root();
        let home = dir.root().join("home");
        let project = dir.root().join("proj");
        mkdirs(&home);
        mkdirs(&project);
        put_mode(home.join(".gitconfig"), config, 0o644);
        let host = crate::tests::host_snapshot();
        let path = host
            .non_empty("PATH")
            .and_then(|p| p.to_str().map(String::from))
            .unwrap_or_default();
        // Her home by the host's home variable; on Windows git also needs
        // the system root to start.
        let mut pairs = vec![
            (
                crate::fixtures::home_var(),
                home.to_str().unwrap().to_string(),
            ),
            ("PATH", path),
            ("GIT_CONFIG_NOSYSTEM", "1".to_string()),
        ];
        if let Some(root) = host.utf8("SYSTEMROOT") {
            pairs.push(("SYSTEMROOT", root.to_string()));
        }
        let env = EnvSnapshot::of(pairs);
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        git_user(&wiring, &project)
    }

    /// A git user with both name and email is the identity a session home is seeded with.
    #[test]
    fn test_both_parts_are_the_identity() {
        assert_eq!(
            asked("[user]\n\tname = Alice Example\n\temail = alice@example.com\n"),
            Some(run_ports::GitUser {
                name: "Alice Example".to_string(),
                email: "alice@example.com".to_string(),
            })
        );
    }

    /// Either a name or an email alone is still an identity, with the other part empty.
    #[test]
    fn test_either_part_alone_is_an_identity() {
        assert_eq!(
            asked("[user]\n\tname = Alice\n"),
            Some(run_ports::GitUser {
                name: "Alice".to_string(),
                email: String::new(),
            })
        );
        assert_eq!(
            asked("[user]\n\temail = a@x\n"),
            Some(run_ports::GitUser {
                name: String::new(),
                email: "a@x".to_string(),
            })
        );
    }

    /// A git config with neither name nor email gives no identity.
    #[test]
    fn test_neither_part_is_none() {
        assert_eq!(asked("[core]\n\tpager = cat\n"), None);
    }
}

// Owner ruling 169 (166 its special case): the session home's settings start
// from the user's own claude `settings.json`, read from claude's config dir as
// claude finds it, `$CLAUDE_CONFIG_DIR` when set, else `~/.claude`: her
// acceptance of the bypass-permissions warning crosses with the rest of it.
mod claude_user_settings {
    use std::sync::Arc;

    use process_env::EnvSnapshot;

    use super::super::claude_user_settings;
    use crate::fixtures::{mkdirs, put_mode, root};
    use crate::Wiring;

    const ACCEPTED: &str = r#"{"skipDangerousModePermissionPrompt": true}"#;

    /// What is read under a home whose `.claude/settings.json` is `in_home`
    /// and a `CLAUDE_CONFIG_DIR` whose settings are `in_config_dir`, when set:
    /// the bytes, and whether the path is under the config dir.
    fn asked(
        in_home: Option<&str>,
        in_config_dir: Option<Option<&str>>,
    ) -> Option<(Option<Vec<u8>>, bool)> {
        let dir = root();
        let home = dir.root().join("home");
        let config = dir.root().join("config");
        mkdirs(home.join(".claude"));
        mkdirs(&config);
        if let Some(text) = in_home {
            put_mode(home.join(".claude/settings.json"), text, 0o644);
        }
        let mut pairs = vec![(
            crate::fixtures::home_var(),
            home.to_str().unwrap().to_string(),
        )];
        if let Some(text) = in_config_dir {
            if let Some(text) = text {
                put_mode(config.join("settings.json"), text, 0o644);
            }
            pairs.push(("CLAUDE_CONFIG_DIR", config.to_str().unwrap().to_string()));
        }
        let env = EnvSnapshot::of(pairs.iter().map(|(k, v)| (*k, v.as_str())));
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        claude_user_settings(&wiring).map(|user| {
            (
                user.bytes,
                user.path == config.join("settings.json").to_str().unwrap(),
            )
        })
    }

    /// The session home's claude settings start from the user's own `~/.claude/settings.json`, read byte for byte, and are none when absent.
    #[test]
    fn test_her_own_settings_are_read_from_her_home_as_they_are() {
        assert_eq!(
            asked(Some(ACCEPTED), None),
            Some((Some(ACCEPTED.as_bytes().to_vec()), false))
        );
        assert_eq!(
            asked(Some("[not an object]"), None),
            Some((Some(b"[not an object]".to_vec()), false))
        );
        assert_eq!(asked(None, None), None);
    }

    /// A settings file that exists but cannot be read is reported as present and unread, so the run says it was left out.
    #[test]
    fn test_a_file_she_has_that_does_not_read_is_told_unread() {
        let dir = root();
        let home = dir.root().join("home");
        mkdirs(home.join(".claude/settings.json"));
        let env = EnvSnapshot::of([(crate::fixtures::home_var(), home.to_str().unwrap())]);
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        let user = claude_user_settings(&wiring).expect("there");
        assert_eq!(user.bytes, None);
        assert_eq!(
            std::path::Path::new(&user.path),
            home.join(".claude").join("settings.json"),
            "{user:?}"
        );
    }

    /// On Windows the user's home is USERPROFILE, never a HOME that Git Bash set.
    #[test]
    fn test_on_windows_her_settings_are_read_under_her_profile() {
        let dir = root();
        let profile = dir.root().join("profile");
        mkdirs(profile.join(".claude"));
        put_mode(profile.join(".claude/settings.json"), ACCEPTED, 0o644);
        let env = EnvSnapshot::of([
            ("USERPROFILE", profile.to_str().unwrap()),
            ("HOME", dir.root().join("msys").to_str().unwrap()),
        ])
        .with_flavor(os::Flavor::Windows);
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        assert_eq!(
            claude_user_settings(&wiring).and_then(|user| user.bytes),
            Some(ACCEPTED.as_bytes().to_vec())
        );
    }

    /// `CLAUDE_CONFIG_DIR`, when set, is where claude's settings are read from, and a missing file there is none even if `~/.claude` has one.
    #[test]
    fn test_a_config_dir_she_named_is_where_claude_reads_them() {
        assert_eq!(
            asked(None, Some(Some(ACCEPTED))),
            Some((Some(ACCEPTED.as_bytes().to_vec()), true))
        );
        assert_eq!(asked(Some(ACCEPTED), Some(None)), None);
    }
}

// Owner ruling 169, by analogy: the session home's `opencode.json` starts from
// the user's own global one, read where opencode reads it
// (`$XDG_CONFIG_HOME/opencode`, else `~/.config/opencode`).
mod opencode_user_config {
    use std::sync::Arc;

    use process_env::EnvSnapshot;

    use super::super::opencode_user_config;
    use crate::fixtures::{mkdirs, put_mode, root};
    use crate::Wiring;

    const HERS: &str = r#"{"theme":"x"}"#;

    fn asked(in_home: Option<&str>, in_config_home: Option<Option<&str>>) -> Option<Vec<u8>> {
        let dir = root();
        let home = dir.root().join("home");
        let config = dir.root().join("xdg");
        mkdirs(home.join(".config/opencode"));
        mkdirs(config.join("opencode"));
        if let Some(text) = in_home {
            put_mode(home.join(".config/opencode/opencode.json"), text, 0o644);
        }
        let mut pairs = vec![(
            crate::fixtures::home_var(),
            home.to_str().unwrap().to_string(),
        )];
        if let Some(text) = in_config_home {
            if let Some(text) = text {
                put_mode(config.join("opencode/opencode.json"), text, 0o644);
            }
            pairs.push(("XDG_CONFIG_HOME", config.to_str().unwrap().to_string()));
        }
        let env = EnvSnapshot::of(pairs.iter().map(|(k, v)| (*k, v.as_str())));
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        opencode_user_config(&wiring).and_then(|user| user.bytes)
    }

    /// The session home's opencode config starts from the user's own global one under `~/.config/opencode`, and is none when absent.
    #[test]
    fn test_hers_is_read_from_her_home() {
        assert_eq!(asked(Some(HERS), None), Some(HERS.as_bytes().to_vec()));
        assert_eq!(asked(None, None), None);
    }

    /// `XDG_CONFIG_HOME`, when set, is where opencode's config is read from, overriding the home default.
    #[test]
    fn test_a_config_home_she_named_is_where_opencode_reads_it() {
        assert_eq!(
            asked(None, Some(Some(HERS))),
            Some(HERS.as_bytes().to_vec())
        );
        assert_eq!(asked(Some(HERS), Some(None)), None);
    }
}

// Owner ruling 167: the session home is seeded with the user's own opencode
// `model.json`, read where opencode keeps it (`$XDG_STATE_HOME/opencode`,
// else `~/.local/state/opencode`), as it is; none, or one that does not read,
// is none.
mod opencode_recent_models {
    use std::sync::Arc;

    use process_env::EnvSnapshot;

    use super::super::opencode_recent_models;
    use crate::fixtures::{mkdirs, put_mode, root};
    use crate::Wiring;

    const HERS: &str = r#"{"recent":[{"providerID":"openrouter","modelID":"m"}]}"#;

    /// The answer under a home whose `.local/state/opencode/model.json` is
    /// `in_home` and an `XDG_STATE_HOME` whose `opencode/model.json` is
    /// `in_state_home`, when set.
    fn asked(in_home: Option<&str>, in_state_home: Option<Option<&str>>) -> Option<Vec<u8>> {
        let dir = root();
        let home = dir.root().join("home");
        let state = dir.root().join("state");
        mkdirs(home.join(".local/state/opencode"));
        mkdirs(state.join("opencode"));
        if let Some(text) = in_home {
            put_mode(home.join(".local/state/opencode/model.json"), text, 0o644);
        }
        let mut pairs = vec![(
            crate::fixtures::home_var(),
            home.to_str().unwrap().to_string(),
        )];
        if let Some(text) = in_state_home {
            if let Some(text) = text {
                put_mode(state.join("opencode/model.json"), text, 0o644);
            }
            pairs.push(("XDG_STATE_HOME", state.to_str().unwrap().to_string()));
        }
        let env = EnvSnapshot::of(pairs.iter().map(|(k, v)| (*k, v.as_str())));
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        opencode_recent_models(&wiring)
    }

    /// The session home is seeded with the user's own opencode `model.json` from `~/.local/state/opencode`, as it is, and none when absent.
    #[test]
    fn test_hers_is_read_from_her_home_as_it_is() {
        assert_eq!(asked(Some(HERS), None), Some(HERS.as_bytes().to_vec()));
        assert_eq!(asked(None, None), None);
    }

    /// `XDG_STATE_HOME`, when set, is where opencode's model file is read from, overriding the home default.
    #[test]
    fn test_a_state_home_she_named_is_where_opencode_keeps_it() {
        assert_eq!(
            asked(None, Some(Some(HERS))),
            Some(HERS.as_bytes().to_vec())
        );
        assert_eq!(asked(Some(HERS), Some(None)), None);
    }

    /// On Windows the opencode model file is found under USERPROFILE, never a HOME that Git Bash set.
    #[test]
    fn test_on_windows_hers_is_read_under_her_profile() {
        let dir = root();
        let profile = dir.root().join("profile");
        mkdirs(profile.join(".local/state/opencode"));
        put_mode(
            profile.join(".local/state/opencode/model.json"),
            HERS,
            0o644,
        );
        let env = EnvSnapshot::of([
            ("USERPROFILE", profile.to_str().unwrap()),
            ("HOME", dir.root().join("msys").to_str().unwrap()),
        ])
        .with_flavor(os::Flavor::Windows);
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        assert_eq!(
            opencode_recent_models(&wiring),
            Some(HERS.as_bytes().to_vec())
        );
    }

    /// On Windows a state home with a drive letter is taken as absolute, not placed under the user's profile.
    #[test]
    fn test_on_windows_a_state_home_with_a_drive_is_where_opencode_keeps_it() {
        let wiring = Wiring::new(Arc::new(
            EnvSnapshot::of([("USERPROFILE", r"C:\Users\u"), ("XDG_STATE_HOME", r"D:\s")])
                .with_flavor(os::Flavor::Windows),
        ))
        .unwrap();
        assert_eq!(wiring.os_name(), "windows");
        // Nothing is there to read; the file asked for is the state home's.
        assert_eq!(opencode_recent_models(&wiring), None);
        assert_eq!(
            engine_opencode::user_model_file(Some(r"C:\Users\u"), Some(r"D:\s"), wiring.os_name())
                .as_deref(),
            Some(r"D:\s/opencode/model.json")
        );
    }

    /// A model file that exists but cannot be read counts as none.
    #[test]
    fn test_one_that_does_not_read_is_none() {
        let dir = root();
        let home = dir.root().join("home");
        // A directory where the file would be: there, and unreadable as one.
        mkdirs(home.join(".local/state/opencode/model.json"));
        let env = EnvSnapshot::of([(crate::fixtures::home_var(), home.to_str().unwrap())]);
        let wiring = Wiring::new(Arc::new(env)).unwrap();
        assert_eq!(opencode_recent_models(&wiring), None);
    }
}

// A name `list` prints is a name `run --agent` and `run -p` take back
// (AIP-122): it is planned as the short text it stands for, and one in
// another project, or of another kind, is refused before the daemon is asked.
mod named_in {
    use coded_diagnostic::Diagnostic;
    use run_control::OneShot;

    use super::super::named_in;

    const PARENT: &str = "projects/calm-otter";

    fn asked(agent: &str, profile: &str) -> OneShot {
        let mut request = OneShot::default();
        request.run.agent = agent.to_string();
        request.run.profile = profile.to_string();
        request
    }

    fn code_of(request: &OneShot) -> String {
        named_in(PARENT, request)
            .map(|_| String::new())
            .unwrap_or_else(|error| error.code().to_string())
    }

    /// The full resource names `list` prints are accepted by `run --agent` and `run -p` and planned as the short text they stand for.
    #[test]
    fn test_the_full_names_list_prints_are_planned_as_the_short_text() {
        let full = asked(
            &format!("{PARENT}/agents/captain"),
            &format!("{PARENT}/bundles/project/profiles/dev"),
        );
        let short = named_in(PARENT, &asked("captain", "project#profiles/dev")).unwrap();
        let named = named_in(PARENT, &full).unwrap();
        assert_eq!(named.run.agent, short.run.agent);
        assert_eq!(named.run.profile, short.run.profile);
        assert_eq!(named.run.agent, "captain");
    }

    /// Short agent and profile text passes through unchanged.
    #[test]
    fn test_the_short_text_is_left_as_it_is() {
        let request = asked("captain", "personal");
        let named = named_in(PARENT, &request).unwrap();
        assert_eq!(
            (named.run.agent, named.run.profile),
            ("captain".to_string(), "personal".to_string())
        );
    }

    /// A name in another project is refused with its code before the daemon is asked.
    #[test]
    fn test_a_name_in_another_project_is_refused_with_its_code() {
        let foreign = asked("projects/able-baker/agents/captain", "");
        assert_eq!(code_of(&foreign), "library-api-name-foreign-project");
        let foreign = asked("", "projects/able-baker/bundles/project/profiles/dev");
        assert_eq!(code_of(&foreign), "library-api-name-foreign-project");
    }

    /// A name of another resource kind is refused with its code before the daemon is asked.
    #[test]
    fn test_a_name_of_another_kind_is_refused_with_its_code() {
        let wrong = asked(&format!("{PARENT}/engines/claude-code"), "");
        assert_eq!(code_of(&wrong), "library-api-name-wrong-kind");
        let wrong = asked("", &format!("{PARENT}/agents/captain"));
        assert_eq!(code_of(&wrong), "library-api-name-wrong-kind");
    }
}

// What a launch's observation reports of the user's settings files: each of
// the three where it is looked for, its bytes when it is there and none when
// it is not, so a file deleted since the last launch is seen to be gone. A
// file that is there but does not read is not reported: it is not gone.
mod user_files {
    use std::sync::Arc;

    use process_env::EnvSnapshot;
    use run_ports::SettingsFileKind;

    use super::super::user_files;
    use crate::fixtures::{mkdirs, put_mode, root};
    use crate::Wiring;

    fn wiring_under(home: &std::path::Path) -> Wiring {
        let env = EnvSnapshot::of([(crate::fixtures::home_var(), home.to_str().unwrap())]);
        Wiring::new(Arc::new(env)).unwrap()
    }

    fn bytes_of(files: &[run_ports::SettingsFile], kind: SettingsFileKind) -> Vec<Option<Vec<u8>>> {
        files
            .iter()
            .filter(|file| file.kind == kind)
            .map(|file| file.bytes.clone())
            .collect()
    }

    /// Files that are there are reported with their bytes.
    #[test]
    fn test_files_that_are_there_are_reported_with_their_bytes() {
        let dir = root();
        let home = dir.root().join("home");
        mkdirs(home.join(".claude"));
        mkdirs(home.join(".config/opencode"));
        mkdirs(home.join(".local/state/opencode"));
        put_mode(home.join(".claude/settings.json"), "c", 0o644);
        put_mode(home.join(".config/opencode/opencode.json"), "o", 0o644);
        put_mode(home.join(".local/state/opencode/model.json"), "m", 0o644);
        let files = user_files(&wiring_under(&home));
        assert_eq!(
            bytes_of(&files, SettingsFileKind::Claude),
            [Some(b"c".to_vec())]
        );
        assert_eq!(
            bytes_of(&files, SettingsFileKind::OpencodeConfig),
            [Some(b"o".to_vec())]
        );
        assert_eq!(
            bytes_of(&files, SettingsFileKind::OpencodeModel),
            [Some(b"m".to_vec())]
        );
    }

    /// A file that is not there is reported with no bytes, whichever of the three it is.
    #[test]
    fn test_a_file_that_is_not_there_is_reported_absent() {
        let dir = root();
        let home = dir.root().join("home");
        mkdirs(&home);
        let files = user_files(&wiring_under(&home));
        for kind in [
            SettingsFileKind::Claude,
            SettingsFileKind::OpencodeConfig,
            SettingsFileKind::OpencodeModel,
        ] {
            assert_eq!(bytes_of(&files, kind), [None], "{kind:?}");
        }
    }

    /// A file that is there but does not read (a directory in its place) is not reported at all: it is not gone.
    #[test]
    fn test_a_file_that_does_not_read_is_not_reported() {
        let dir = root();
        let home = dir.root().join("home");
        mkdirs(home.join(".claude/settings.json"));
        let files = user_files(&wiring_under(&home));
        assert!(bytes_of(&files, SettingsFileKind::Claude).is_empty());
    }
}
