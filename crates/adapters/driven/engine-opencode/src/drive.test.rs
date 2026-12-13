//! The drive half: a child's turn is one `opencode run --format json` with the
//! prompt on stdin (the probe: an argument with a space reaches the model
//! wrapped in literal quotes, and `run` reads stdin to its end); the human's
//! session is the TUI; both get the session home as `OPENCODE_CONFIG_DIR`,
//! every XDG base and HOME relocated into it, and a curated environment.

use std::collections::BTreeMap;

use run_ports::{
    AuthSetting, Credentials, Engine, EngineError, EngineSettings, SessionHome, TurnCommand,
    TurnRequest,
};

use crate::{
    Opencode, ENV_ALLOWLIST, INTERACTIVE_ENV_ALLOWLIST, LOGIN_FILE, PROVIDER_KEYS, SIGN_IN,
};

const HOME: &str = "/p/.ctxloom/sessions/h/home";

fn request() -> TurnRequest {
    TurnRequest {
        prompt: "Reply with exactly: ok".to_string(),
        home: HOME.to_string(),
        context_path: format!("{HOME}/AGENTS.md"),
        resume: None,
        env: BTreeMap::new(),
        user_home: None,
        cwd: Some("/p".to_string()),
        model: String::new(),
        effort: String::new(),
        settings: EngineSettings::default(),
        approval_prompt: true,
    }
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn turn(request: &TurnRequest) -> TurnCommand {
    Opencode::new().drive_turn(request).unwrap()
}

fn terminal(request: &TurnRequest) -> TurnCommand {
    Opencode::new().drive_interactive(request).unwrap()
}

/// A child turn is `opencode run --format json` with the prompt on stdin, never as an argument, since an argument with a space reaches the model wrapped in literal quotes.
#[test]
fn test_a_turn_is_one_run_command_that_prints_json_with_the_prompt_on_stdin() {
    let command = turn(&request());
    assert_eq!(command.program, "opencode");
    assert_eq!(command.args, ["run", "--format", "json"]);
    assert_eq!(command.stdin, b"Reply with exactly: ok");
    assert!(!command.args.iter().any(|a| a.contains("exactly")));
    assert_eq!(command.cwd.as_deref(), Some("/p"));
}

/// A turn after the first names the native session by `--session` so it continues the same conversation.
#[test]
fn test_a_later_turn_names_the_native_session() {
    let mut later = request();
    later.resume = Some("ses_e3c648397ffesrvA00TD1hAwdC".to_string());
    assert_eq!(
        turn(&later).args,
        [
            "run",
            "--format",
            "json",
            "--session",
            "ses_e3c648397ffesrvA00TD1hAwdC"
        ]
    );
}

/// A model is passed as `-m provider/model` to both a turn and the TUI, while an effort level is dropped because opencode has no verified flag for it.
#[test]
fn test_a_model_is_passed_and_an_effort_is_not() {
    let mut chosen = request();
    chosen.model = "opencode/big-pickle".to_string();
    chosen.effort = "high".to_string();
    assert_eq!(
        turn(&chosen).args,
        ["run", "--format", "json", "-m", "opencode/big-pickle"]
    );
    chosen.prompt = String::new();
    assert_eq!(terminal(&chosen).args, ["-m", "opencode/big-pickle"]);
}

/// opencode permissions live in its config and ctxloom picks no opencode agent, so neither a turn nor the TUI is given a permission or agent flag.
#[test]
fn test_no_permission_or_agent_flag_is_passed() {
    let chosen = request();
    assert_eq!(turn(&chosen).args, ["run", "--format", "json"]);
    let mut chosen = request();
    chosen.prompt = String::new();
    assert!(terminal(&chosen).args.is_empty());
}

/// A configured program path replaces `opencode` for both a turn and the TUI.
#[test]
fn test_the_configured_command_is_run() {
    let mut configured = request();
    configured.settings.command = "/opt/opencode/bin/opencode".to_string();
    assert_eq!(turn(&configured).program, "/opt/opencode/bin/opencode");
    assert_eq!(terminal(&configured).program, "/opt/opencode/bin/opencode");
}

/// The human's session is the TUI, given the prompt as `--prompt` (it has no stdin to read) and resuming by `--session`; a blank prompt passes no flag.
#[test]
fn test_the_humans_session_is_the_tui_with_the_prompt_as_a_flag() {
    let mut opening = request();
    opening.resume = Some("ses_1".to_string());
    let command = terminal(&opening);
    assert_eq!(command.program, "opencode");
    assert_eq!(
        command.args,
        ["--session", "ses_1", "--prompt", "Reply with exactly: ok"]
    );
    assert!(command.stdin.is_empty());
    assert_eq!(command.cwd.as_deref(), Some("/p"));
    let mut bare = request();
    bare.prompt = "  ".to_string();
    assert!(terminal(&bare).args.is_empty());
}

/// HOME, every XDG base and the config dir point into the session home, so the user's own opencode config, data and cache are never read or written, while PATH is kept.
#[test]
fn test_the_engine_is_relocated_into_the_session_home() {
    let caller = env(&[
        ("HOME", "/home/alice"),
        ("XDG_CONFIG_HOME", "/home/alice/.config"),
        ("XDG_DATA_HOME", "/home/alice/.local/share"),
        ("PATH", "/usr/bin"),
    ]);
    for command in [
        turn(&TurnRequest {
            env: caller.clone(),
            ..request()
        }),
        terminal(&TurnRequest {
            env: caller.clone(),
            ..request()
        }),
    ] {
        let got = |k: &str| command.env.get(k).cloned().unwrap_or_default();
        assert_eq!(got("OPENCODE_CONFIG_DIR"), HOME);
        assert_eq!(got("HOME"), HOME);
        assert_eq!(got("XDG_CONFIG_HOME"), format!("{HOME}/xdg/config"));
        assert_eq!(got("XDG_DATA_HOME"), format!("{HOME}/xdg/data"));
        assert_eq!(got("XDG_STATE_HOME"), format!("{HOME}/xdg/state"));
        assert_eq!(got("XDG_CACHE_HOME"), format!("{HOME}/xdg/cache"));
        assert_eq!(got("PATH"), "/usr/bin");
        assert!(
            !command.env.values().any(|v| v.starts_with("/home/alice")),
            "{:?}",
            command.env
        );
    }
}

/// Only allowlisted caller variables pass to the engine; `OPENCODE_PURE` (which would silently disable the capture plugin) and every other opencode-owned or unlisted variable never does, and the hook variables are always on the list.
#[test]
fn test_only_the_curated_variables_pass_and_opencode_pure_never_does() {
    let caller = env(&[
        ("PATH", "/usr/bin"),
        ("OPENAI_API_KEY", "sk-test"),           // gitleaks:allow
        ("CTXLOOM_OPENCODE_API_KEY", "sk-test"), // gitleaks:allow
        ("OPENCODE_PURE", "1"),
        ("OPENCODE_CONFIG", "/home/alice/oc.json"),
        ("OPENCODE_CONFIG_CONTENT", "{}"),
        ("SECRET_OF_ALICE", "x"),
        ("NAMED", "y"),
        ("CTXLOOM_ENDPOINT", "https://127.0.0.1:1"),
        ("CTXLOOM_SESSION_HARP", "amber-swift-owl"),
    ]);
    let settings = EngineSettings {
        env: vec![
            run_ports::EnvEntry::pass_through("NAMED"),
            run_ports::EnvEntry::pass_through("OPENCODE_PURE"),
        ],
        ..EngineSettings::default()
    };
    for command in [
        turn(&TurnRequest {
            env: caller.clone(),
            settings: settings.clone(),
            ..request()
        }),
        terminal(&TurnRequest {
            env: caller.clone(),
            settings: settings.clone(),
            ..request()
        }),
    ] {
        let names: Vec<&str> = command.env.keys().map(String::as_str).collect();
        for passed in ["PATH", "OPENAI_API_KEY", "CTXLOOM_ENDPOINT"] {
            assert!(names.contains(&passed), "{passed}: {names:?}");
        }
        for kept in [
            // s3-Q3: retired; the session's name is `CTXLOOM_SESSION`'s.
            "CTXLOOM_SESSION_HARP",
            "CTXLOOM_OPENCODE_API_KEY",
            "OPENCODE_PURE",
            "OPENCODE_CONFIG",
            "OPENCODE_CONFIG_CONTENT",
            "SECRET_OF_ALICE",
            "NAMED",
        ] {
            assert!(!names.contains(&kept), "{kept}: {names:?}");
        }
    }
    for list in [ENV_ALLOWLIST, INTERACTIVE_ENV_ALLOWLIST] {
        assert!(!list.iter().any(|n| n.starts_with("OPENCODE_")), "{list:?}");
        // Ruling 79: Go's endpoint key is gone, hard migrated.
        assert!(!list.contains(&"CTXLOOM_OPENCODE_API_KEY"));
        for hook in run_ports::HOOK_VARIABLES {
            assert!(list.contains(&hook), "{hook}");
        }
        assert!(list.contains(&run_ports::DATA_DIR_VARIABLE));
        assert!(list.contains(&run_ports::ROOT_VARIABLE));
    }
}

/// The variables named by a configured credential source are passed through to the turn.
#[test]
fn test_a_configured_credential_source_passes_its_variables() {
    let settings = EngineSettings {
        auth: AuthSetting::Source {
            env: vec!["MY_PROVIDER_KEY".to_string()],
            file: None,
        },
        ..EngineSettings::default()
    };
    let command = turn(&TurnRequest {
        env: env(&[("MY_PROVIDER_KEY", "k")]),
        settings,
        ..request()
    });
    assert_eq!(
        command.env.get("MY_PROVIDER_KEY").map(String::as_str),
        Some("k")
    );
}

/// The login file is linked under the relocated XDG data directory, which is exactly where opencode reads it in the session home.
#[test]
fn test_the_login_is_linked_where_the_relocated_data_directory_is() {
    let credentials = Opencode::new().credentials();
    assert_eq!(credentials.user_dir, ".local/share/opencode");
    assert_eq!(
        credentials.user_dir_variable,
        Some(("XDG_DATA_HOME", "opencode"))
    );
    assert_eq!(LOGIN_FILE, "auth.json");
    let command = terminal(&request());
    let data = command.env.get("XDG_DATA_HOME").expect("relocated");
    assert_eq!(
        format!("{HOME}/{}", credentials.home_dir),
        format!("{data}/opencode")
    );
}

/// A missing login is not an error because opencode's free models need none, and the sign-in hint names opencode's own login command and every provider key.
#[test]
fn test_a_missing_login_is_optional_and_signing_in_is_opencodes_own() {
    let credentials = Opencode::new().credentials();
    assert!(credentials.login_optional);
    assert_eq!(credentials.sign_in, SIGN_IN);
    assert!(SIGN_IN.contains("opencode auth login"), "{SIGN_IN}");
    for key in PROVIDER_KEYS {
        assert!(SIGN_IN.contains(key), "{key}: {SIGN_IN}");
    }
}

/// The built-in provider keys (Anthropic and OpenAI) pass to both a child turn and the TUI, and are on both allowlists.
#[test]
fn test_the_builtin_provider_keys_pass_to_a_child_and_to_the_tui() {
    assert_eq!(PROVIDER_KEYS, ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"]);
    let caller = env(&[("ANTHROPIC_API_KEY", "a"), ("OPENAI_API_KEY", "o")]);
    for command in [
        turn(&TurnRequest {
            env: caller.clone(),
            ..request()
        }),
        terminal(&TurnRequest {
            env: caller.clone(),
            ..request()
        }),
    ] {
        for key in PROVIDER_KEYS {
            assert_eq!(
                command.env.get(*key),
                caller.get(*key),
                "{key}: {:?}",
                command.env
            );
        }
    }
    for list in [ENV_ALLOWLIST, INTERACTIVE_ENV_ALLOWLIST] {
        for key in PROVIDER_KEYS {
            assert!(list.contains(key), "{key}");
        }
    }
}

/// A child's turn gets no variable pointing at the login file or the user's home, and its data directory stays the session home's own.
#[test]
fn test_a_childs_turn_is_never_handed_the_login_file() {
    let settings = EngineSettings {
        auth: AuthSetting::Source {
            env: vec!["MY_PROVIDER_KEY".to_string()],
            file: Some("/home/alice/.local/share/opencode/auth.json".to_string()),
        },
        ..EngineSettings::default()
    };
    let command = turn(&TurnRequest {
        env: env(&[("HOME", "/home/alice"), ("MY_PROVIDER_KEY", "k")]),
        settings,
        ..request()
    });
    assert!(
        !command
            .env
            .values()
            .any(|v| v.contains("auth.json") || v.starts_with("/home/alice")),
        "{:?}",
        command.env
    );
    assert_eq!(
        command.env.get("XDG_DATA_HOME").map(String::as_str),
        Some(format!("{HOME}/xdg/data").as_str())
    );
}

/// With `session_home: host` the user's own HOME and config dirs are used in place while the session home is still a config dir so the plugin loads, and having no host home is refused.
#[test]
fn test_a_host_home_keeps_the_users_own_dirs_and_still_loads_the_plugin() {
    let settings = EngineSettings {
        session_home: SessionHome::Host,
        ..EngineSettings::default()
    };
    let command = turn(&TurnRequest {
        env: env(&[
            ("HOME", "/home/alice"),
            ("XDG_CONFIG_HOME", "/home/alice/.cfg"),
        ]),
        user_home: Some("/home/alice".to_string()),
        settings: settings.clone(),
        ..request()
    });
    let got = |k: &str| command.env.get(k).cloned();
    assert_eq!(got("OPENCODE_CONFIG_DIR").as_deref(), Some(HOME));
    assert_eq!(got("HOME").as_deref(), Some("/home/alice"));
    assert_eq!(got("XDG_CONFIG_HOME").as_deref(), Some("/home/alice/.cfg"));
    assert_eq!(got("XDG_DATA_HOME"), None);
    assert_eq!(
        Opencode::new().drive_turn(&TurnRequest {
            settings,
            ..request()
        }),
        Err(EngineError::NoHostHome {
            engine: "opencode".to_string()
        })
    );
}

/// The engine reports itself as `opencode`.
#[test]
fn test_its_name_as_an_engine_is_opencode() {
    assert_eq!(Engine::name(&Opencode::new()), "opencode");
}

/// The credentials description is exactly: no required keys for child or primary, a shared `auth.json` login in the data dir, optional, linked everywhere and copied on Windows.
#[test]
fn test_its_credentials_are_exactly_none_required_and_its_login_shared_by_the_primary() {
    assert_eq!(
        Opencode::new().credentials(),
        Credentials {
            child_env: &[],
            primary_env: &[],
            user_dir: ".local/share/opencode",
            user_dir_variable: Some(("XDG_DATA_HOME", "opencode")),
            login_file: Some("auth.json"),
            home_dir: "xdg/data/opencode",
            sign_in: SIGN_IN,
            login_optional: true,
            no_link_on: &[],
            copy_on: &["windows"],
        }
    );
}

/// HOME, XDG variables the relocation does not set and opencode's own variables are withheld even when the config names them; HOME stays the session home.
#[test]
fn test_home_and_every_xdg_and_opencode_variable_are_withheld_even_when_named() {
    let named = ["HOME", "XDG_RUNTIME_DIR", "OPENCODE_DISABLE_AUTOUPDATE"];
    let settings = EngineSettings {
        env: named
            .iter()
            .map(|name| run_ports::EnvEntry::pass_through(name))
            .collect(),
        ..EngineSettings::default()
    };
    let command = turn(&TurnRequest {
        env: env(&[
            ("HOME", "/home/alice"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
        ]),
        settings,
        ..request()
    });
    assert_eq!(command.env.get("HOME").map(String::as_str), Some(HOME));
    assert_eq!(
        command.env.get("XDG_RUNTIME_DIR"),
        None,
        "{:?}",
        command.env
    );
    assert_eq!(command.env.get("OPENCODE_DISABLE_AUTOUPDATE"), None);
}

/// The TUI receives the terminal type and colour variables so it draws in colour, and a child's turn, which writes to a pipe, gets none.
#[test]
fn test_the_tui_is_told_the_terminal_and_its_colours() {
    let mut asked = request();
    asked.env = env(&[
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("NO_COLOR", "1"),
    ]);
    let command = terminal(&asked);
    assert_eq!(
        command.env.get("TERM").map(String::as_str),
        Some("xterm-256color")
    );
    assert_eq!(
        command.env.get("COLORTERM").map(String::as_str),
        Some("truecolor")
    );
    let child = turn(&asked);
    assert!(!child.env.contains_key("TERM"), "{:?}", child.env.keys());
    // Her colour choice (no-color.org) reaches the terminal session too.
    assert_eq!(command.env.get("NO_COLOR").map(String::as_str), Some("1"));
    assert!(
        !child.env.contains_key("NO_COLOR"),
        "{:?}",
        child.env.keys()
    );
    assert!(
        !child.env.contains_key("COLORTERM"),
        "{:?}",
        child.env.keys()
    );
}

/// A Windows caller's environment, its names as the composition root keys
/// them (uppercase).
fn windows_caller() -> BTreeMap<String, String> {
    env(&[
        ("PATH", r"C:\ctxloom;C:\Windows\system32"),
        ("SYSTEMROOT", r"C:\Windows"),
        ("SYSTEMDRIVE", "C:"),
        ("WINDIR", r"C:\Windows"),
        ("TEMP", r"C:\Users\her\AppData\Local\Temp"),
        ("TMP", r"C:\Users\her\AppData\Local\Temp"),
        ("PATHEXT", ".COM;.EXE;.BAT;.CMD"),
        ("COMSPEC", r"C:\Windows\system32\cmd.exe"),
        ("USERPROFILE", r"C:\Users\her"),
        ("APPDATA", r"C:\Users\her\AppData\Roaming"),
        ("LOCALAPPDATA", r"C:\Users\her\AppData\Local"),
    ])
}

/// Every Windows startup and profile variable is on both allowlists, since a program cannot start on Windows without them and opencode finds its home through USERPROFILE.
#[test]
fn test_every_windows_startup_and_profile_variable_is_on_both_allowlists() {
    let profile = run_ports::WINDOWS_PROFILE_VARIABLES.iter().map(|(n, _)| n);
    for name in run_ports::WINDOWS_STARTUP_VARIABLES.iter().chain(profile) {
        assert!(ENV_ALLOWLIST.contains(name), "{name} reaches a turn");
        assert!(
            INTERACTIVE_ENV_ALLOWLIST.contains(name),
            "{name} reaches the TUI"
        );
    }
}

/// On Windows the session home is the engine's USERPROFILE, APPDATA and LOCALAPPDATA live under it, and the system variables pass on unchanged.
#[test]
fn test_on_windows_the_profile_is_the_session_home_and_the_system_passes_on() {
    let asked = TurnRequest {
        env: windows_caller(),
        ..request()
    };
    for command in [
        turn(&asked),
        Opencode::new().drive_interactive(&asked).unwrap(),
    ] {
        assert_eq!(command.env["USERPROFILE"], HOME);
        assert_eq!(command.env["APPDATA"], format!("{HOME}/AppData/Roaming"));
        assert_eq!(command.env["LOCALAPPDATA"], format!("{HOME}/AppData/Local"));
        for name in run_ports::WINDOWS_STARTUP_VARIABLES {
            assert_eq!(command.env[*name], asked.env[*name], "{name}");
        }
        assert_eq!(command.env["PATH"], asked.env["PATH"]);
    }
}

/// Under `session_home: host` HOME is the home the composition root resolved, not the environment's HOME (Git Bash sets its own), and the Windows profile variables pass on unchanged.
#[test]
fn test_a_host_home_is_the_resolved_home_and_her_profile_passes_on() {
    let mut caller = windows_caller();
    caller.insert("HOME".to_string(), "/c/Users/her".to_string());
    let asked = TurnRequest {
        env: caller,
        user_home: Some(r"C:\Users\her".to_string()),
        settings: EngineSettings {
            session_home: SessionHome::Host,
            ..EngineSettings::default()
        },
        ..request()
    };
    for command in [
        turn(&asked),
        Opencode::new().drive_interactive(&asked).unwrap(),
    ] {
        assert_eq!(command.env["HOME"], r"C:\Users\her");
        for (name, _) in run_ports::WINDOWS_PROFILE_VARIABLES {
            assert_eq!(command.env[*name], asked.env[*name], "{name}");
        }
    }
}

/// The test lifeline variable is on both allowlists, so a daemon started by an engine's hook is reaped with the test that began it.
#[test]
fn test_a_tests_lifeline_reaches_every_engine_the_hooks_of_which_may_start_a_daemon() {
    for (list, which) in [
        (ENV_ALLOWLIST, "a turn"),
        (INTERACTIVE_ENV_ALLOWLIST, "the TUI"),
    ] {
        assert!(
            list.contains(&"CTXLOOM_TEST_LIFELINE"),
            "the lifeline reaches {which}: {list:?}"
        );
    }
}

/// An ended interactive opencode session has nothing to resume by, because the plugin forwards no session start.
#[test]
fn test_an_interactive_session_does_not_resume() {
    assert!(!run_ports::Engine::resumes_interactive(&Opencode::calling(
        "ctxloom"
    )));
}

/// A terminal session binds no wake afterwards from what its MCP server exports: the terminal's
/// feed is the launch's own (`prepare`), which its run client posts through.
#[test]
fn test_a_terminal_session_has_no_wake() {
    use run_ports::TerminalWake as _;
    let exported = |_: &str| Some("/tmp/anything.sock".to_string());
    let wake = crate::TerminalWake::new(std::sync::Arc::new(file_system::Rooted::temp().unwrap()));
    assert!(wake.bind(&exported).is_none());
}
