use std::collections::BTreeMap;

use engine_ports::{
    AuthSetting, Engine, EngineError, EngineSettings, PrepareRequest, SessionHome, TurnRequest,
};

use crate::drive::{
    COPY_IN_ALLOWLIST, EFFORT_LEVELS, ENV_ALLOWLIST, INTERACTIVE_ENV_ALLOWLIST, OUR_TOOLS,
};
use crate::{Claude, CONTEXT_PROMPT_FILE};

fn request() -> TurnRequest {
    TurnRequest {
        prompt: "what does this project expect of me?".to_string(),
        home: "/p/.ctxloom/sessions/h/home".to_string(),
        context_path: "/p/.ctxloom/sessions/h/home/ctxloom-context.md".to_string(),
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

/// A child turn is one `claude -p` command streaming JSON, carrying the context file, MCP config, hook settings and approval prompt tool, run in the project directory.
#[test]
fn a_turn_is_one_print_command_that_streams_json() {
    let command = Claude::new().drive_turn(&request()).unwrap();
    assert_eq!(command.program, "claude");
    assert_eq!(
        command.args,
        vec![
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--append-system-prompt-file",
            "/p/.ctxloom/sessions/h/home/ctxloom-context.md",
            "--mcp-config",
            "/p/.ctxloom/sessions/h/home/ctxloom-mcp.json",
            "--settings",
            "/p/.ctxloom/sessions/h/home/ctxloom-hooks.json",
            "--permission-prompt-tool",
            "mcp__ctxloom__approval_prompt",
        ]
    );
    assert_eq!(command.cwd.as_deref(), Some("/p"));
}

/// The approval prompt tool is named only for a turn whose launch carries ctxloom's server, so a launch with no context names no prompt claude could not find and the terminal session, which asks at its own terminal, never does.
#[test]
fn only_a_turn_that_carries_ctxloom_s_server_names_its_approval_prompt() {
    assert_eq!(crate::APPROVAL_PROMPT_TOOL, "mcp__ctxloom__approval_prompt");
    assert!(crate::APPROVAL_PROMPT_TOOL.starts_with(OUR_TOOLS.trim_end_matches('*')));
    let mut bare = request();
    bare.approval_prompt = false;
    let command = Claude::new().drive_turn(&bare).unwrap();
    assert!(
        !command
            .args
            .contains(&"--permission-prompt-tool".to_string()),
        "{:?}",
        command.args
    );
    let mut terminal = request();
    terminal.prompt = String::new();
    let tui = Claude::new().drive_interactive(&terminal).unwrap();
    assert!(
        !tui.args.contains(&"--permission-prompt-tool".to_string()),
        "{:?}",
        tui.args
    );
}

/// A turn's prompt is written to stdin, never put on the command line where it could be exposed or mis-split.
#[test]
fn the_prompt_goes_on_stdin_and_never_on_the_command_line() {
    let command = Claude::new().drive_turn(&request()).unwrap();
    assert_eq!(command.stdin, b"what does this project expect of me?");
    assert!(!command.args.iter().any(|a| a.contains("expect of me")));
}

/// A turn after the first resumes claude's native session by id, and the first turn passes no resume flag.
#[test]
fn a_later_turn_resumes_the_native_session() {
    let mut later = request();
    later.resume = Some("native-1".to_string());
    let command = Claude::new().drive_turn(&later).unwrap();
    let at = command.args.iter().position(|a| a == "--resume").unwrap();
    assert_eq!(command.args[at + 1], "native-1");
    assert!(!Claude::new()
        .drive_turn(&request())
        .unwrap()
        .args
        .contains(&"--resume".to_string()));
}

/// The engine's config dir is the session home even if the caller has its own `CLAUDE_CONFIG_DIR`, so the user's own claude state is never touched.
#[test]
fn the_config_dir_is_the_session_home() {
    let mut asked = request();
    // Even a CLAUDE_CONFIG_DIR the caller has is not the user's to give.
    asked.env = env(&[("CLAUDE_CONFIG_DIR", "/home/alice/.claude")]);
    let command = Claude::new().drive_turn(&asked).unwrap();
    assert_eq!(
        command.env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some("/p/.ctxloom/sessions/h/home")
    );
}

/// Only allowlisted variables reach claude (the child's token, proxy, HOME and PATH plus the config dir), and cloud credentials, the SSH agent and project-dir overrides do not.
#[test]
fn only_the_allowlisted_environment_is_passed_on() {
    let mut asked = request();
    asked.env = env(&[
        ("PATH", "/usr/bin"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "tok"), // gitleaks:allow
        ("HTTPS_PROXY", "http://proxy"),
        ("HOME", "/home/alice"),
        ("AWS_SECRET_ACCESS_KEY", "nope"),
        ("SSH_AUTH_SOCK", "/s"),
        ("CLAUDE_PROJECT_DIR", "/elsewhere"),
    ]);
    let command = Claude::new().drive_turn(&asked).unwrap();
    let names: Vec<&str> = command.env.keys().map(String::as_str).collect();
    // HOME is the caller's own (owner ruling 2026-12-08, withdrawing 112).
    assert_eq!(
        names,
        vec![
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CONFIG_DIR",
            "HOME",
            "HTTPS_PROXY",
            "PATH"
        ]
    );
    assert_eq!(command.env["HOME"], "/home/alice");
}

/// Preparing a home writes the context file the command names plus the hooks, MCP config, permission settings and state files, and copies nothing from the user's own configuration.
#[test]
fn preparing_a_home_writes_the_context_file_it_names() {
    let prepared = Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "the context".to_string(),
            offered: vec!["settings.json".to_string(), ".credentials.json".to_string()],
            interactive: false,
            cwd: None,
            existing: Default::default(),
            permissions: None,
            session_home: engine_ports::SessionHome::Session,
            surfaces: Default::default(),
        })
        .unwrap();
    assert_eq!(prepared.context_path, format!("/h/{CONTEXT_PROMPT_FILE}"));
    // The context, ctxloom's hooks (the `--settings` file), its MCP config
    // (the `--mcp-config` file), the user-scope settings that hold the
    // agent's permissions (ruling 145), and claude's own state (ruling 113).
    assert_eq!(prepared.files.len(), 5);
    assert_eq!(prepared.files[0].rel, CONTEXT_PROMPT_FILE);
    assert_eq!(prepared.files[0].bytes, b"the context");
    // Nothing of the user's own configuration is on the allowlist yet.
    assert!(prepared.copy_in.is_empty());
}

/// The terminal session is plain `claude` (no print mode) with the context, MCP config and hook settings flags, no stdin, and a minimal environment.
#[test]
fn the_interactive_run_is_the_terminal_command_with_the_context_and_no_print_mode() {
    let mut asked = request();
    asked.prompt = String::new();
    asked.env = env(&[("PATH", "/usr/bin"), ("HOME", "/home/alice")]);
    let command = Claude::new().drive_interactive(&asked).unwrap();
    assert_eq!(command.env["HOME"], "/home/alice");
    assert_eq!(command.program, "claude");
    assert_eq!(
        command.args,
        vec![
            "--append-system-prompt-file",
            "/p/.ctxloom/sessions/h/home/ctxloom-context.md",
            "--mcp-config",
            "/p/.ctxloom/sessions/h/home/ctxloom-mcp.json",
            "--settings",
            "/p/.ctxloom/sessions/h/home/ctxloom-hooks.json"
        ]
    );
    assert!(command.stdin.is_empty());
    assert_eq!(command.cwd.as_deref(), Some("/p"));
    let names: Vec<&str> = command.env.keys().map(String::as_str).collect();
    assert_eq!(names, vec!["CLAUDE_CONFIG_DIR", "HOME", "PATH"]);
    assert_eq!(
        command.env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some("/p/.ctxloom/sessions/h/home")
    );
}

/// An interactive run given a prompt opens on it, with the prompt as the command's last word.
#[test]
fn an_interactive_run_given_a_prompt_opens_on_it() {
    let command = Claude::new().drive_interactive(&request()).unwrap();
    assert_eq!(
        command.args.last().map(String::as_str),
        Some("what does this project expect of me?")
    );
}

/// The launcher finds this engine by the name `claude-code`.
#[test]
fn the_run_engine_is_named_claude_code() {
    assert_eq!(Engine::name(&Claude::new()), "claude-code");
}

/// The engine's HOME is the caller's own for the terminal and a turn alike, and only the config dir isolates claude's state in the session home, while ctxloom's data dir still reaches hook processes.
#[test]
fn the_engines_home_is_the_callers_and_its_config_dir_is_the_session_home() {
    let mut asked = request();
    asked.env = env(&[
        ("PATH", "/usr/bin"),
        ("HOME", "/home/alice"),
        ("CTXLOOM_DATA_DIR", "/home/alice/.ctxloom"),
    ]);
    for command in [
        Claude::new().drive_interactive(&asked).unwrap(),
        Claude::new().drive_turn(&asked).unwrap(),
    ] {
        let names: Vec<&str> = command.env.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            vec!["CLAUDE_CONFIG_DIR", "CTXLOOM_DATA_DIR", "HOME", "PATH"]
        );
        assert_eq!(command.env["HOME"], "/home/alice");
        assert_eq!(
            command.env["CLAUDE_CONFIG_DIR"],
            "/p/.ctxloom/sessions/h/home"
        );
        assert_eq!(command.env["CTXLOOM_DATA_DIR"], "/home/alice/.ctxloom");
    }
}

/// A caller with no HOME gives the engine none, so claude is never handed a made-up one.
#[test]
fn a_caller_without_a_home_gives_the_engine_none() {
    let mut asked = request();
    asked.env = env(&[("PATH", "/usr/bin")]);
    let command = Claude::new().drive_turn(&asked).unwrap();
    assert!(!command.env.contains_key("HOME"));
}

fn prepared(interactive: bool) -> engine_ports::Prepared {
    Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "the context".to_string(),
            offered: Vec::new(),
            interactive,
            cwd: None,
            existing: Default::default(),
            permissions: None,
            session_home: engine_ports::SessionHome::Session,
            surfaces: Default::default(),
        })
        .unwrap()
}

/// The terminal session's hook settings install ctxloom's capture events in the form `ctxloom hook claude-code execute <Event>`.
#[test]
fn an_interactive_home_gets_settings_whose_hooks_call_ctxloom_execute() {
    let prepared = prepared(true);
    let settings = prepared
        .files
        .iter()
        .find(|f| f.rel == HOOKS_FILE)
        .expect("ctxloom's hooks file in the home");
    let doc = surface_ports::Json::parse(std::str::from_utf8(&settings.bytes).unwrap()).unwrap();
    assert!(crate::hooks::has_callback(&doc, "ctxloom"), "{doc:?}");
    let hooks = doc.get("hooks").unwrap();
    for event in [
        "Elicitation",
        "ElicitationResult",
        "InstructionsLoaded",
        "MessageDisplay",
        "PostCompact",
        "PostToolBatch",
        "PostToolUse",
        "PreCompact",
        "SessionStart",
        "Stop",
        "TaskCompleted",
        "TaskCreated",
        "UserPromptExpansion",
        "UserPromptSubmit",
    ] {
        let group = hooks
            .get(event)
            .and_then(|g| g.as_array())
            .unwrap_or_else(|| panic!("{event}"));
        let hook = group[0].get("hooks").and_then(|h| h.as_array()).unwrap()[0].clone();
        assert_eq!(
            hook.get("command").and_then(|c| c.as_str()),
            Some("ctxloom")
        );
        let args: Vec<&str> = hook
            .get("args")
            .and_then(|a| a.as_array())
            .unwrap()
            .iter()
            .filter_map(|a| a.as_str())
            .collect();
        assert_eq!(args, ["hook", "claude-code", "execute", event]);
    }
}

/// The native events a prepared home's `settings.json` registers, each checked
/// to call `ctxloom hook claude-code execute <Event>`.
fn registered_events(prepared: &engine_ports::Prepared) -> Vec<String> {
    let settings = prepared
        .files
        .iter()
        .find(|f| f.rel == HOOKS_FILE)
        .expect("ctxloom's hooks file in the home");
    let doc = surface_ports::Json::parse(std::str::from_utf8(&settings.bytes).unwrap()).unwrap();
    let Some(surface_ports::Json::Object(events)) = doc.get("hooks").cloned() else {
        panic!("no hooks in {doc:?}");
    };
    let mut names = Vec::new();
    for (event, groups) in events {
        let groups = groups.as_array().unwrap().to_vec();
        assert_eq!(groups.len(), 1, "{event}");
        let hooks = groups[0]
            .get("hooks")
            .and_then(|h| h.as_array())
            .unwrap()
            .to_vec();
        assert_eq!(hooks.len(), 1, "{event}");
        assert_eq!(
            hooks[0].get("command").and_then(|c| c.as_str()),
            Some("ctxloom")
        );
        let args: Vec<String> = hooks[0]
            .get("args")
            .and_then(|a| a.as_array())
            .unwrap()
            .iter()
            .filter_map(|a| a.as_str().map(String::from))
            .collect();
        assert_eq!(args, ["hook", "claude-code", "execute", event.as_str()]);
        names.push(event);
    }
    names.sort();
    names
}

/// A child's home registers only per-turn hook events, not SessionStart or SessionEnd, since `claude -p` fires those once per process and every turn would repeat them.
#[test]
fn a_childs_home_registers_the_per_turn_events_and_not_the_per_process_ones() {
    let prepared = prepared(false);
    assert_eq!(
        prepared.files.len(),
        5,
        "the context, the hooks, the MCP config, the permissions settings and claude's state (ruling 113)"
    );
    assert_eq!(
        registered_events(&prepared),
        [
            "Elicitation",
            "ElicitationResult",
            "MessageDisplay",
            "PermissionDenied",
            "PostCompact",
            "PostToolBatch",
            "PostToolUse",
            "PostToolUseFailure",
            "PreCompact",
            "PreToolUse",
            "Stop",
            "StopFailure",
            "SubagentStart",
            "SubagentStop",
            "TaskCompleted",
            "TaskCreated",
            "UserPromptExpansion",
            "UserPromptSubmit",
        ]
    );
}

/// The terminal session registers the per-turn events plus the session start and end events, the notification, the interrupt and the instruction-load events.
#[test]
fn an_interactive_home_registers_the_session_start_too() {
    assert_eq!(
        registered_events(&prepared(true)),
        [
            "Elicitation",
            "ElicitationResult",
            "InstructionsLoaded",
            "Interrupt",
            "MessageDisplay",
            "Notification",
            "PermissionDenied",
            "PostCompact",
            "PostToolBatch",
            "PostToolUse",
            "PostToolUseFailure",
            "PreCompact",
            "PreToolUse",
            "SessionEnd",
            "SessionStart",
            "Stop",
            "StopFailure",
            "SubagentStart",
            "SubagentStop",
            "TaskCompleted",
            "TaskCreated",
            "UserPromptExpansion",
            "UserPromptSubmit",
        ]
    );
}

/// A child gets only an environment credential and never the login file or the primary's token, and its credential variables are on the child allowlist.
#[test]
fn a_child_is_given_only_an_env_credential_and_never_the_login_file() {
    let mut asked = request();
    asked.env = env(&[
        ("CLAUDE_CODE_OAUTH_TOKEN", "tok"),       // gitleaks:allow
        ("ANTHROPIC_AUTH_TOKEN", "primary-only"), // gitleaks:allow
    ]);
    let command = Claude::new().drive_turn(&asked).unwrap();
    assert!(command.env.contains_key("CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(!command.env.contains_key("ANTHROPIC_AUTH_TOKEN"));
    // The login file is none of a child's home: nothing is offered to copy.
    assert!(COPY_IN_ALLOWLIST.is_empty());
    let credentials = Claude::new().credentials();
    assert_eq!(
        credentials.child_env,
        ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]
    );
    for var in credentials.child_env {
        assert!(ENV_ALLOWLIST.contains(var), "{var} reaches a child");
    }
}

/// The test lifeline variable is on both allowlists, so a daemon started by an engine's hook is reaped with the test that began it.
#[test]
fn a_tests_lifeline_reaches_every_engine_the_hooks_of_which_may_start_a_daemon() {
    for (list, which) in [
        (ENV_ALLOWLIST, "a turn"),
        (INTERACTIVE_ENV_ALLOWLIST, "a session"),
    ] {
        assert!(
            list.contains(&"CTXLOOM_TEST_LIFELINE"),
            "the lifeline reaches {which}: {list:?}"
        );
    }
}

/// The primary may authenticate through any of three credential variables, each reaches the terminal session, and its login file is `.credentials.json` under `.claude`.
#[test]
fn the_primary_may_be_authenticated_by_any_of_three_variables_and_is_passed_each() {
    let credentials = Claude::new().credentials();
    assert_eq!(
        credentials.primary_env,
        [
            "CLAUDE_CODE_OAUTH_TOKEN",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN"
        ]
    );
    assert_eq!(credentials.user_dir, ".claude");
    assert_eq!(credentials.login_file, Some(".credentials.json"));
    for var in credentials.primary_env {
        assert!(INTERACTIVE_ENV_ALLOWLIST.contains(var), "{var} reaches it");
    }
}

/// The login lives in the config dir itself, is required, and its absence is explained with claude's own ways to sign in; macOS and Windows are the no-link platforms and are never copied.
#[test]
fn the_login_is_the_homes_own_file_and_a_missing_one_says_how_to_sign_in() {
    let credentials = Claude::new().credentials();
    assert_eq!(credentials.home_dir, "");
    assert_eq!(credentials.user_dir_variable, None);
    assert!(!credentials.login_optional);
    assert!(credentials.sign_in.contains("/login"));
    assert!(credentials.sign_in.contains("claude setup-token"));
    assert!(credentials.sign_in.contains("CLAUDE_CODE_OAUTH_TOKEN"));
    // Ruling 80: claude's macOS keychain and Windows' symlink privilege are
    // claude's no-link platforms; nothing of its login is ever copied.
    assert_eq!(credentials.no_link_on, ["macos", "windows"]);
    assert!(credentials.copy_on.is_empty());
}

/// Both the terminal and a child's turn are passed the listener endpoint, bearer, run, certificate and data-dir variables so hook processes can find the daemon, and the retired session-harp variable is dropped.
#[test]
fn the_terminal_and_a_childs_turn_are_both_passed_the_listener_variables() {
    let mut asked = request();
    asked.env = env(&[
        ("PATH", "/usr/bin"),
        ("CTXLOOM_ENDPOINT", "https://127.0.0.1:9"),
        ("CTXLOOM_BEARER", "run.secret"),
        ("CTXLOOM_RUN", "run"),
        ("CTXLOOM_TLS_CERT", "MAMBAgM="),
        ("CTXLOOM_SESSION_HARP", "brisk-copper-moth"),
    ]);
    for command in [
        Claude::new().drive_interactive(&asked).unwrap(),
        Claude::new().drive_turn(&asked).unwrap(),
    ] {
        for name in engine_ports::HOOK_VARIABLES {
            assert_eq!(command.env.get(name), asked.env.get(name), "{name}");
        }
        // s3-Q3: retired; the session's name is `CTXLOOM_SESSION`'s alone.
        assert!(!command.env.contains_key("CTXLOOM_SESSION_HARP"));
    }
    for name in engine_ports::HOOK_VARIABLES
        .into_iter()
        .chain([engine_ports::DATA_DIR_VARIABLE, engine_ports::ROOT_VARIABLE])
    {
        assert!(INTERACTIVE_ENV_ALLOWLIST.contains(&name), "{name}");
        assert!(ENV_ALLOWLIST.contains(&name), "{name} reaches a turn");
    }
}

/// A child's command debug output never shows the bearer secret, even though the variable is passed.
#[test]
fn a_childs_turn_never_renders_the_bearer() {
    let mut asked = request();
    asked.env = env(&[("CTXLOOM_BEARER", "run.TOPSECRET")]);
    let command = Claude::new().drive_turn(&asked).unwrap();
    assert!(command.env.contains_key("CTXLOOM_BEARER"));
    assert!(!format!("{command:?} {asked:?}").contains("TOPSECRET"));
}

/// The terminal command's debug output never shows the bearer secret.
#[test]
fn the_interactive_command_never_renders_the_bearer() {
    let mut asked = request();
    asked.env = env(&[("CTXLOOM_BEARER", "run.TOPSECRET")]);
    let command = Claude::new().drive_interactive(&asked).unwrap();
    assert!(!format!("{command:?} {asked:?}").contains("TOPSECRET"));
}

/// A configured model is passed as `--model` for both a turn and the terminal session, with the prompt still the terminal command's last word.
#[test]
fn a_configured_model_is_passed_to_claude_for_a_turn_and_for_the_terminal() {
    let mut asked = request();
    asked.model = "haiku".to_string();
    let turn = Claude::new().drive_turn(&asked).unwrap();
    let at = turn.args.iter().position(|a| a == "--model").unwrap();
    assert_eq!(turn.args[at + 1], "haiku");
    let terminal = Claude::new().drive_interactive(&asked).unwrap();
    let at = terminal.args.iter().position(|a| a == "--model").unwrap();
    assert_eq!(terminal.args[at + 1], "haiku");
    assert_eq!(
        terminal.args.last().map(String::as_str),
        Some("what does this project expect of me?")
    );
}

/// With no model configured, no `--model` flag is passed.
#[test]
fn no_configured_model_is_no_model_flag() {
    for command in [
        Claude::new().drive_turn(&request()).unwrap(),
        Claude::new().drive_interactive(&request()).unwrap(),
    ] {
        assert!(!command.args.iter().any(|a| a == "--model"), "{command:?}");
    }
}

/// Each effort level claude accepts is passed as `--effort` for both a turn and the terminal session.
#[test]
fn a_configured_effort_is_passed_to_claude_for_a_turn_and_for_the_terminal() {
    for level in EFFORT_LEVELS {
        let mut asked = request();
        asked.effort = level.to_string();
        for command in [
            Claude::new().drive_turn(&asked).unwrap(),
            Claude::new().drive_interactive(&asked).unwrap(),
        ] {
            let at = command.args.iter().position(|a| a == "--effort").unwrap();
            assert_eq!(command.args[at + 1], level);
        }
    }
}

/// With no effort configured, no `--effort` flag is passed.
#[test]
fn no_configured_effort_is_no_effort_flag() {
    for command in [
        Claude::new().drive_turn(&request()).unwrap(),
        Claude::new().drive_interactive(&request()).unwrap(),
    ] {
        assert!(!command.args.iter().any(|a| a == "--effort"), "{command:?}");
    }
}

/// An effort level claude does not accept is refused before launch with an error listing the known levels.
#[test]
fn an_effort_claude_does_not_take_is_refused_before_launch() {
    let mut asked = request();
    asked.effort = "extreme".to_string();
    for refused in [
        Claude::new().drive_turn(&asked),
        Claude::new().drive_interactive(&asked),
    ] {
        assert_eq!(
            refused,
            Err(EngineError::UnknownEffort {
                engine: "claude-code".to_string(),
                level: "extreme".to_string(),
                known: "low, medium, high, xhigh, max".to_string(),
            })
        );
    }
}

/// ctxloom's own settings file in the session home: the hooks, which the
/// command names with `--settings` (owner ruling 145).
const HOOKS_FILE: &str = "ctxloom-hooks.json";

/// The file of a prepared home at `rel`, as text.
fn file_of(prepared: &engine_ports::Prepared, rel: &str) -> Option<String> {
    prepared
        .files
        .iter()
        .find(|f| f.rel == rel)
        .map(|f| String::from_utf8(f.bytes.clone()).unwrap())
}

/// A session-home `prepare`, given `permissions` and what the home holds.
fn prepare_home(
    interactive: bool,
    permissions: Option<&str>,
    existing: BTreeMap<String, Vec<u8>>,
) -> engine_ports::Prepared {
    Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "c".to_string(),
            offered: Vec::new(),
            interactive,
            cwd: None,
            existing,
            permissions: permissions.map(String::from),
            session_home: engine_ports::SessionHome::Session,
            surfaces: Default::default(),
        })
        .unwrap()
}

/// The agent's permissions document is written as the `permissions` of the session home's user settings exactly as handed, and never into the hooks file, because claude refuses a whole settings file for one invalid value and that would switch off the hooks.
#[test]
fn the_permissions_document_is_the_user_settings_and_never_the_hooks_file() {
    const DOCUMENT: &str = r#"{"mode":"nonsense","defaultMode":"plan","deny":["WebFetch","Bash(rm *)"],"allow":["Read"],"hooks":{"Stop":[]},"blockWritesOutsideWorkingDirectories":true,"n":7}"#;
    for interactive in [false, true] {
        let prepared = prepare_home(interactive, Some(DOCUMENT), BTreeMap::new());
        let text = file_of(&prepared, "settings.json").expect("settings.json in the home");
        let doc = surface_ports::Json::parse(&text).unwrap();
        // The file is the document as its `permissions`, ctxloom's own
        // allowance laid into its `allow` (OD-4), and nothing else.
        assert_eq!(
            without_ours(doc.clone()),
            surface_ports::Json::object([(
                "permissions",
                surface_ports::Json::parse(DOCUMENT).unwrap()
            )]),
            "{text}"
        );
        let keys: Vec<&str> = match doc.get("permissions") {
            Some(surface_ports::Json::Object(members)) => {
                members.iter().map(|(k, _)| k.as_str()).collect()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(
            keys,
            [
                "mode",
                "defaultMode",
                "deny",
                "allow",
                "hooks",
                "blockWritesOutsideWorkingDirectories",
                "n"
            ]
        );
        // The hooks file holds ctxloom's hooks alone, as with no document.
        let hooks = file_of(&prepared, HOOKS_FILE).expect("the hooks file");
        assert_eq!(
            Some(hooks.clone()),
            file_of(
                &prepare_home(interactive, None, BTreeMap::new()),
                HOOKS_FILE
            )
        );
        let hooks = surface_ports::Json::parse(&hooks).unwrap();
        assert_eq!(hooks.get("permissions"), None, "{hooks:?}");
        assert!(crate::hooks::has_callback(&hooks, "ctxloom"), "{hooks:?}");
    }
}

/// The settings and hooks files are written whole at every launch and never merged into what the home holds, so an agent's loosening of its own settings does not survive.
#[test]
fn the_settings_are_regenerated_whatever_the_home_holds() {
    for rel in ["settings.json", HOOKS_FILE] {
        assert!(!Claude::new().merges().contains(&rel));
    }
    let loosened = br#"{"permissions":{"defaultMode":"bypassPermissions"}}"#.to_vec();
    let edited = BTreeMap::from([
        ("settings.json".to_string(), loosened.clone()),
        (HOOKS_FILE.to_string(), loosened),
    ]);
    for interactive in [false, true] {
        let fresh = prepare_home(
            interactive,
            Some(r#"{"defaultMode":"acceptEdits"}"#),
            BTreeMap::new(),
        );
        let again = prepare_home(
            interactive,
            Some(r#"{"defaultMode":"acceptEdits"}"#),
            edited.clone(),
        );
        for rel in ["settings.json", HOOKS_FILE] {
            assert_eq!(
                file_of(&again, rel),
                file_of(&fresh, rel),
                "{rel} interactive={interactive}"
            );
        }
    }
}

/// With no permissions document the user settings hold only ctxloom's own tool allowance, nothing an agent wrote lingers, and the hooks file has no permissions.
#[test]
fn with_no_document_the_settings_hold_ctxlooms_allowance_alone() {
    for interactive in [false, true] {
        let prepared = prepare_home(interactive, None, BTreeMap::new());
        assert_eq!(
            home_settings(&prepared),
            doc(r#"{"permissions":{"allow":["mcp__ctxloom__*"]}}"#)
        );
        let hooks = file_of(&prepared, HOOKS_FILE).expect("the hooks file");
        let hooks = surface_ports::Json::parse(&hooks).unwrap();
        assert_eq!(hooks.get("permissions"), None, "{hooks:?}");
        assert!(crate::hooks::has_callback(&hooks, "ctxloom"), "{hooks:?}");
    }
}

/// A permissions document that is not JSON is refused before anything is written.
#[test]
fn a_document_that_is_not_json_is_refused() {
    let refused = Claude::new().prepare(&PrepareRequest {
        home: "/h".to_string(),
        context: "c".to_string(),
        offered: Vec::new(),
        interactive: false,
        cwd: None,
        existing: Default::default(),
        permissions: Some("{not json".to_string()),
        session_home: engine_ports::SessionHome::Session,
        surfaces: Default::default(),
    });
    assert!(
        matches!(&refused, Err(EngineError::BadPermissions { engine, .. }) if engine == "claude-code"),
        "{refused:?}"
    );
}

/// No `--permission-mode` flag is ever passed for a turn or the terminal, whatever the document says.
#[test]
fn no_permission_mode_flag_is_ever_passed() {
    let asked = request();
    for command in [
        Claude::new().drive_turn(&asked).unwrap(),
        Claude::new().drive_interactive(&asked).unwrap(),
    ] {
        assert!(
            !command
                .args
                .iter()
                .any(|a| a.contains("permission") && a != "--permission-prompt-tool"),
            "{command:?}"
        );
    }
}

// ---- engines.<claude-code>.* (owner rulings 44, 46, 48) ----

fn settings(of: impl FnOnce(&mut EngineSettings)) -> EngineSettings {
    let mut settings = EngineSettings::default();
    of(&mut settings);
    settings
}

fn names(of: &[&str]) -> Vec<String> {
    of.iter().map(ToString::to_string).collect()
}

/// A configured command path replaces `claude` for both a turn and the terminal session.
#[test]
fn the_configured_command_is_the_program_for_a_turn_and_for_the_terminal() {
    let mut asked = request();
    asked.settings = settings(|s| s.command = "/opt/bin/claude-nightly".to_string());
    assert_eq!(
        Claude::new().drive_turn(&asked).unwrap().program,
        "/opt/bin/claude-nightly"
    );
    assert_eq!(
        Claude::new().drive_interactive(&asked).unwrap().program,
        "/opt/bin/claude-nightly"
    );
    // none configured is claude on the PATH, as before
    assert_eq!(
        Claude::new().drive_turn(&request()).unwrap().program,
        "claude"
    );
    assert_eq!(
        Claude::new().drive_interactive(&request()).unwrap().program,
        "claude"
    );
}

/// The primary's token is never given to a child even if the config lists it, while the other hook variables are given to a child and everything to the terminal session.
#[test]
fn the_primarys_token_is_never_a_childs_whatever_the_config_says() {
    let mut asked = request();
    asked.settings =
        settings(|s| s.env = vec![engine_ports::EnvEntry::pass_through("ANTHROPIC_AUTH_TOKEN")]);
    asked.env = env(&[
        ("CTXLOOM_BEARER", "run.secret"),
        ("CTXLOOM_ENDPOINT", "e"),
        ("CTXLOOM_RUN", "r"),
        ("CTXLOOM_DATA_DIR", "/h"),
        (
            "CTXLOOM_SESSION",
            "projects/amber-quiet-heron/sessions/brisk-copper-moth",
        ),
        ("ANTHROPIC_AUTH_TOKEN", "primary-only"), // gitleaks:allow
    ]);
    let turn = Claude::new().drive_turn(&asked).unwrap();
    assert!(
        !turn.env.contains_key("ANTHROPIC_AUTH_TOKEN"),
        "{:?}",
        turn.env
    );
    assert!(!ENV_ALLOWLIST.contains(&"ANTHROPIC_AUTH_TOKEN"));
    for name in asked.env.keys().filter(|n| *n != "ANTHROPIC_AUTH_TOKEN") {
        assert!(turn.env.contains_key(name), "{name} missing from a child");
    }
    // The terminal session is given every one, as before.
    let terminal = Claude::new().drive_interactive(&asked).unwrap();
    for name in asked.env.keys() {
        assert!(terminal.env.contains_key(name), "{name} missing");
    }
}

/// The adapter passes only its allowlist plus the config dir, never everything in the caller's environment and not the variables an env entry names.
#[test]
fn only_the_allowlist_is_passed_by_the_adapter() {
    let mut asked = request();
    asked.settings =
        settings(|s| s.env = vec![engine_ports::EnvEntry::pass_through("ALPHA_TOKEN")]);
    asked.env = env(&[
        ("PATH", "/usr/bin"),
        ("ALPHA_TOKEN", "a"), // gitleaks:allow
        ("AWS_PROFILE", "dev"),
        ("HOME", "/home/alice"),
    ]);
    for command in [
        Claude::new().drive_turn(&asked).unwrap(),
        Claude::new().drive_interactive(&asked).unwrap(),
    ] {
        let names: Vec<&str> = command.env.keys().map(String::as_str).collect();
        assert_eq!(names, vec!["CLAUDE_CONFIG_DIR", "HOME", "PATH"]);
        assert_eq!(
            command.env["CLAUDE_CONFIG_DIR"],
            "/p/.ctxloom/sessions/h/home"
        );
    }
}

/// The variables named by a configured credential source reach both a child's turn and the terminal session.
#[test]
fn the_configured_auth_variables_are_passed_to_a_child_and_to_the_primary() {
    let mut asked = request();
    asked.settings = settings(|s| {
        s.auth = AuthSetting::Source {
            env: names(&["ACME_TOKEN"]),
            file: None,
        }
    });
    asked.env = env(&[("ACME_TOKEN", "t"), ("ANTHROPIC_API_KEY", "k")]); // gitleaks:allow
    for command in [
        Claude::new().drive_turn(&asked).unwrap(),
        Claude::new().drive_interactive(&asked).unwrap(),
    ] {
        assert_eq!(command.env["ACME_TOKEN"], "t");
    }
}

/// Under `session_home: host` the config dir is the user's own `~/.claude` and HOME is the user's home, for a turn and the terminal alike.
#[test]
fn a_host_session_home_is_the_users_own_claude_directory() {
    let mut asked = request();
    asked.settings = settings(|s| s.session_home = SessionHome::Host);
    asked.env = env(&[("HOME", "/home/alice"), ("PATH", "/usr/bin")]);
    asked.user_home = Some("/home/alice".to_string());
    for command in [
        Claude::new().drive_turn(&asked).unwrap(),
        Claude::new().drive_interactive(&asked).unwrap(),
    ] {
        assert_eq!(command.env["CLAUDE_CONFIG_DIR"], "/home/alice/.claude");
        // The user's own home is the engine's.
        assert_eq!(command.env["HOME"], "/home/alice");
    }
}

/// A host session home with no user home known is refused with a no-host-home error.
#[test]
fn a_host_session_home_with_no_home_in_the_environment_is_refused() {
    let mut asked = request();
    asked.settings = settings(|s| s.session_home = SessionHome::Host);
    asked.env = env(&[("PATH", "/usr/bin")]);
    let expected = EngineError::NoHostHome {
        engine: "claude-code".to_string(),
    };
    assert_eq!(Claude::new().drive_turn(&asked).unwrap_err(), expected);
    assert_eq!(
        Claude::new().drive_interactive(&asked).unwrap_err(),
        expected
    );
}

/// The terminal session is always handed exactly one `--settings` file, the ctxloom-owned hooks file in the session dir, even under a host home, so hooks work without touching the user's `~/.claude`.
#[test]
fn the_terminal_session_reads_the_session_dirs_settings_in_both_home_modes() {
    for host in [false, true] {
        let mut asked = request();
        asked.env = env(&[("HOME", "/home/alice"), ("PATH", "/usr/bin")]);
        asked.user_home = Some("/home/alice".to_string());
        asked.settings = settings(|s| {
            if host {
                s.session_home = SessionHome::Host
            }
        });
        let command = Claude::new().drive_interactive(&asked).unwrap();
        let flags: Vec<usize> = command
            .args
            .iter()
            .enumerate()
            .filter(|(_, a)| *a == "--settings")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(flags.len(), 1, "host={host}: {:?}", command.args);
        assert_eq!(
            command.args[flags[0] + 1],
            "/p/.ctxloom/sessions/h/home/ctxloom-hooks.json",
            "host={host}"
        );
        // the prompt stays the last word
        assert_eq!(
            command.args.last().map(String::as_str),
            Some(asked.prompt.as_str())
        );
        if host {
            assert_eq!(command.env["CLAUDE_CONFIG_DIR"], "/home/alice/.claude");
        }
    }
}

/// A child's turn, fresh or resumed, is handed the same single ctxloom-owned `--settings` file in both home modes.
#[test]
fn a_childs_turn_reads_the_session_dirs_settings_in_both_home_modes() {
    for host in [false, true] {
        let mut asked = request();
        asked.env = env(&[("HOME", "/home/alice")]);
        asked.user_home = Some("/home/alice".to_string());
        asked.settings = settings(|s| {
            if host {
                s.session_home = SessionHome::Host
            }
        });
        for resume in [None, Some("native-1".to_string())] {
            asked.resume = resume;
            let command = Claude::new().drive_turn(&asked).unwrap();
            let flags: Vec<usize> = command
                .args
                .iter()
                .enumerate()
                .filter(|(_, a)| *a == "--settings")
                .map(|(i, _)| i)
                .collect();
            assert_eq!(flags.len(), 1, "host={host}: {:?}", command.args);
            assert_eq!(
                command.args[flags[0] + 1],
                "/p/.ctxloom/sessions/h/home/ctxloom-hooks.json",
                "host={host}"
            );
        }
    }
}

/// claude's own state file, `prepare`d for a home whose `.claude.json` holds
/// `existing` (none: not there), for a session run in `cwd`.
fn claude_state(existing: Option<&str>, cwd: Option<&str>) -> Option<String> {
    let prepared = Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "the context".to_string(),
            offered: Vec::new(),
            interactive: true,
            cwd: cwd.map(String::from),
            existing: existing
                .map(|text| {
                    BTreeMap::from([(".claude.json".to_string(), text.as_bytes().to_vec())])
                })
                .unwrap_or_default(),
            permissions: None,
            session_home: engine_ports::SessionHome::Session,
            surfaces: Default::default(),
        })
        .unwrap();
    prepared
        .files
        .iter()
        .find(|file| file.rel == ".claude.json")
        .map(|file| String::from_utf8(file.bytes.clone()).unwrap())
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

/// A fresh home's `.claude.json` is seeded with onboarding done and the session's project directory trusted, so claude shows no theme picker or trust prompt whose default is to exit.
#[test]
fn a_fresh_home_is_seeded_with_onboarding_done_and_the_project_trusted() {
    assert_eq!(Claude::new().merges(), [".claude.json"]);
    let state = claude_state(None, Some("/p")).expect("seeded");
    assert_eq!(
        json(&state),
        serde_json::json!({
            "hasCompletedOnboarding": true,
            "projects": {"/p": {"hasTrustDialogAccepted": true}}
        })
    );
    // No project directory named: the onboarding alone.
    assert_eq!(
        json(&claude_state(None, None).unwrap()),
        serde_json::json!({"hasCompletedOnboarding": true})
    );
}

/// The seed is merged into what claude already keeps in its state file, setting the two keys and keeping everything else.
#[test]
fn the_seed_merges_into_what_claude_keeps_there() {
    let existing = r#"{
  "numStartups": 3,
  "hasCompletedOnboarding": false,
  "projects": {
    "/elsewhere": {"hasTrustDialogAccepted": false},
    "/p": {"allowedTools": ["Bash"], "hasTrustDialogAccepted": false}
  },
  "tipsHistory": {"x": 1}
}"#;
    let state = claude_state(Some(existing), Some("/p")).unwrap();
    assert_eq!(
        json(&state),
        serde_json::json!({
            "numStartups": 3,
            "hasCompletedOnboarding": true,
            "projects": {
                "/elsewhere": {"hasTrustDialogAccepted": false},
                "/p": {"allowedTools": ["Bash"], "hasTrustDialogAccepted": true}
            },
            "tipsHistory": {"x": 1}
        })
    );
}

/// A state file that is not a JSON object is left exactly as it is and nothing is written.
#[test]
fn a_state_file_that_is_not_an_object_is_left_as_it_is() {
    assert_eq!(claude_state(Some("{not json"), Some("/p")), None);
    assert_eq!(claude_state(Some("[1, 2]"), Some("/p")), None);
}

/// Under a host home no user settings file is written, so the agent's permissions document stays in ctxloom's hooks file, and a document that is not JSON is refused in both modes.
#[test]
fn under_a_host_home_the_block_stays_in_the_hooks_file_and_no_user_settings_are_written() {
    const DOCUMENT: &str = r#"{"defaultMode":"plan","allow":["Read"]}"#;
    for interactive in [false, true] {
        let prepared = Claude::new()
            .prepare(&PrepareRequest {
                home: "/h".to_string(),
                context: "c".to_string(),
                offered: Vec::new(),
                interactive,
                cwd: None,
                existing: Default::default(),
                permissions: Some(DOCUMENT.to_string()),
                session_home: SessionHome::Host,
                surfaces: Default::default(),
            })
            .unwrap();
        assert_eq!(file_of(&prepared, "settings.json"), None);
        let hooks = file_of(&prepared, HOOKS_FILE).expect("the hooks file");
        let doc = surface_ports::Json::parse(&hooks).unwrap();
        assert_eq!(
            without_ours(doc.clone()).get("permissions"),
            Some(&surface_ports::Json::parse(DOCUMENT).unwrap())
        );
        assert!(crate::hooks::has_callback(&doc, "ctxloom"), "{hooks}");
    }
    for home in [SessionHome::Session, SessionHome::Host] {
        let refused = Claude::new().prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "c".to_string(),
            offered: Vec::new(),
            interactive: false,
            cwd: None,
            existing: Default::default(),
            permissions: Some("{nope".to_string()),
            session_home: home,
            surfaces: Default::default(),
        });
        assert!(
            matches!(&refused, Err(EngineError::BadPermissions { .. })),
            "{home:?}: {refused:?}"
        );
    }
}

/// A prepared home's hooks call the program the engine was told to call, by file name, for the terminal and a child's turn alike.
#[test]
fn a_home_prepared_by_a_claude_calling_another_program_calls_that_program() {
    for interactive in [true, false] {
        let prepared = Claude::calling("ctxloom-other")
            .prepare(&PrepareRequest {
                home: "/h".to_string(),
                context: "the context".to_string(),
                offered: Vec::new(),
                interactive,
                cwd: None,
                existing: Default::default(),
                permissions: None,
                session_home: engine_ports::SessionHome::Session,
                surfaces: Default::default(),
            })
            .unwrap();
        let settings = prepared
            .files
            .iter()
            .find(|f| f.rel == HOOKS_FILE)
            .expect("ctxloom's hooks file in the home");
        let text = std::str::from_utf8(&settings.bytes).unwrap();
        let doc = surface_ports::Json::parse(text).unwrap();
        assert!(
            crate::hooks::has_callback(&doc, "ctxloom-other"),
            "{interactive}: {text}"
        );
        assert!(!text.contains(r#""command": "ctxloom""#), "{text}");
    }
}

/// The terminal session receives the terminal type and colour variables so claude draws in colour, and a child's turn, which writes to a pipe, gets none.
#[test]
fn the_terminal_session_is_told_the_terminal_and_its_colours() {
    let mut asked = request();
    asked.env = env(&[
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("NO_COLOR", "1"),
    ]);
    let command = Claude::new().drive_interactive(&asked).unwrap();
    assert_eq!(
        command.env.get("TERM").map(String::as_str),
        Some("xterm-256color")
    );
    assert_eq!(
        command.env.get("COLORTERM").map(String::as_str),
        Some("truecolor")
    );
    let turn = Claude::new().drive_turn(&asked).unwrap();
    assert!(!turn.env.contains_key("TERM"), "{:?}", turn.env.keys());
    // Her colour choice (no-color.org) reaches the terminal session too.
    assert_eq!(command.env.get("NO_COLOR").map(String::as_str), Some("1"));
    assert!(!turn.env.contains_key("NO_COLOR"), "{:?}", turn.env.keys());
    assert!(!turn.env.contains_key("COLORTERM"), "{:?}", turn.env.keys());
}

/// The user's own settings file, read, at a path of hers.
fn users(text: &str) -> engine_ports::UserSettings {
    engine_ports::UserSettings {
        path: "/home/a/.claude/settings.json".to_string(),
        bytes: Some(text.as_bytes().to_vec()),
    }
}

/// A `prepare` by a Claude told the user's own settings (`user`), the agent's
/// `permissions` given.
fn prepare_over(
    user: Option<engine_ports::UserSettings>,
    permissions: Option<&str>,
    session_home: engine_ports::SessionHome,
) -> engine_ports::Prepared {
    Claude::new()
        .over_user_settings(user)
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "c".to_string(),
            offered: Vec::new(),
            interactive: true,
            cwd: None,
            existing: BTreeMap::new(),
            permissions: permissions.map(str::to_string),
            session_home,
            surfaces: Default::default(),
        })
        .unwrap()
}

/// The session home's `settings.json`, parsed.
fn home_settings(prepared: &engine_ports::Prepared) -> surface_ports::Json {
    surface_ports::Json::parse(&file_of(prepared, "settings.json").expect("settings.json")).unwrap()
}

/// `settings` with [`OUR_TOOLS`] out of its `permissions.allow` (held to be
/// its last entry), and an `allow`, then a `permissions`, left empty taken out.
fn without_ours(mut settings: surface_ports::Json) -> surface_ports::Json {
    use surface_ports::Json;
    let permissions = settings.get_mut("permissions").expect("permissions");
    let Some(Json::Array(allow)) = permissions.get_mut("allow") else {
        panic!("no allow: {permissions:?}");
    };
    assert_eq!(allow.pop(), Some(Json::text(OUR_TOOLS)), "ours, last");
    if allow.is_empty() {
        permissions.remove("allow");
    }
    if permissions == &Json::Object(Vec::new()) {
        settings.remove("permissions");
    }
    settings
}

/// ctxloom adds `mcp__ctxloom__*` to the agent's `allow` list once, after the document's own entries, in the user settings (or the hooks file under a host home), never in both.
#[test]
fn ctxloom_lays_its_own_allowance_into_the_document_where_it_lives() {
    let cases = [
        (
            Some(r#"{"allow":["Read"],"defaultMode":"plan"}"#),
            r#"{"allow":["Read","mcp__ctxloom__*"],"defaultMode":"plan"}"#,
        ),
        (
            Some(r#"{"allow":["mcp__ctxloom__*"]}"#),
            r#"{"allow":["mcp__ctxloom__*"]}"#,
        ),
        (
            Some(r#"{"allow":"Read"}"#),
            r#"{"allow":["mcp__ctxloom__*"]}"#,
        ),
        (None, r#"{"allow":["mcp__ctxloom__*"]}"#),
    ];
    for (document, laid) in cases {
        for interactive in [false, true] {
            let home = prepare_home(interactive, document, BTreeMap::new());
            assert_eq!(
                home_settings(&home).get("permissions"),
                Some(&doc(laid)),
                "{document:?}"
            );
            let hooks = hooks_doc(&home);
            assert_eq!(hooks.get("permissions"), None, "{hooks:?}");
        }
        let host = Claude::new()
            .prepare(&PrepareRequest {
                home: "/h".to_string(),
                context: "c".to_string(),
                offered: Vec::new(),
                interactive: false,
                cwd: None,
                existing: Default::default(),
                permissions: document.map(str::to_string),
                session_home: SessionHome::Host,
                surfaces: Default::default(),
            })
            .unwrap();
        assert_eq!(
            hooks_doc(&host).get("permissions"),
            Some(&doc(laid)),
            "{document:?}"
        );
    }
    assert_eq!(OUR_TOOLS, "mcp__ctxloom__*");
}

/// ctxloom's allowance and the carried `deny_tools` are laid into the one document together, each list keeping the document's own entries first.
#[test]
fn the_allowance_and_the_deny_list_are_laid_together() {
    let with = prepare_carrying(
        false,
        SessionHome::Session,
        Some(r#"{"allow":["Read"],"deny":["WebFetch"]}"#),
        carried(),
    );
    assert_eq!(
        home_settings(&with).get("permissions"),
        Some(&doc(
            r#"{"allow":["Read","mcp__ctxloom__*"],"deny":["WebFetch","Bash"]}"#
        ))
    );
    assert_eq!(hooks_doc(&with).get("permissions"), None);
    let host = prepare_carrying(false, SessionHome::Host, None, carried());
    assert_eq!(
        hooks_doc(&host).get("permissions"),
        Some(&doc(
            r#"{"deny":["Bash","WebFetch"],"allow":["mcp__ctxloom__*"]}"#
        ))
    );
}

fn doc(text: &str) -> surface_ports::Json {
    surface_ports::Json::parse(text).unwrap()
}

/// The session home's user settings start from the user's own settings, with the agent's document laid over them.
#[test]
fn the_users_own_settings_are_the_session_homes_base() {
    let prepared = prepare_over(
        Some(users(
            r#"{"attribution":{"commit":"","pr":""},"model":"opus","env":{"K":"v"}}"#,
        )),
        Some(r#"{"defaultMode":"acceptEdits"}"#),
        engine_ports::SessionHome::Session,
    );
    assert_eq!(
        without_ours(home_settings(&prepared)),
        doc(
            r#"{"attribution":{"commit":"","pr":""},"model":"opus","env":{"K":"v"},"permissions":{"defaultMode":"acceptEdits"}}"#
        )
    );
    assert!(prepared.left_out.is_empty());
}

/// The agent's permissions replace the user's `permissions` entirely rather than merging, and with no document none of the user's remain.
#[test]
fn the_agents_permissions_replace_the_users_whole() {
    let hers = r#"{"permissions":{"allow":["Bash(*)"],"defaultMode":"bypassPermissions"},"x":1}"#;
    let prepared = prepare_over(
        Some(users(hers)),
        Some(r#"{"deny":["WebFetch"]}"#),
        engine_ports::SessionHome::Session,
    );
    assert_eq!(
        without_ours(home_settings(&prepared)),
        doc(r#"{"permissions":{"deny":["WebFetch"]},"x":1}"#)
    );
    let none = prepare_over(Some(users(hers)), None, engine_ports::SessionHome::Session);
    assert_eq!(without_ours(home_settings(&none)), doc(r#"{"x":1}"#));
}

/// The user's acceptance of claude's bypass-permissions warning crosses with her settings, so a session she already accepted it for is not asked again.
#[test]
fn the_users_acceptance_of_the_bypass_warning_crosses_with_her_settings() {
    let prepared = prepare_over(
        Some(users(r#"{"skipDangerousModePermissionPrompt":true}"#)),
        Some(r#"{"defaultMode":"bypassPermissions"}"#),
        engine_ports::SessionHome::Session,
    );
    assert_eq!(
        without_ours(home_settings(&prepared)),
        doc(
            r#"{"skipDangerousModePermissionPrompt":true,"permissions":{"defaultMode":"bypassPermissions"}}"#
        )
    );
}

/// A user settings file that is not a JSON object, is empty or could not be read is left out and reported by path, never a refusal.
#[test]
fn a_users_file_that_is_no_object_is_left_out_and_named() {
    let unread = engine_ports::UserSettings {
        path: "/home/a/.claude/settings.json".to_string(),
        bytes: None,
    };
    for user in [users("[1]"), users("not json"), users(""), unread] {
        let prepared = prepare_over(
            Some(user.clone()),
            Some(r#"{"defaultMode":"acceptEdits"}"#),
            engine_ports::SessionHome::Session,
        );
        assert_eq!(
            without_ours(home_settings(&prepared)),
            doc(r#"{"permissions":{"defaultMode":"acceptEdits"}}"#),
            "{user:?}"
        );
        assert_eq!(
            prepared.left_out,
            vec![engine_ports::LeftOut {
                engine: "claude-code".to_string(),
                path: "/home/a/.claude/settings.json".to_string(),
            }],
            "{user:?}"
        );
    }
}

/// With no user settings file the home starts from `{}` and nothing is reported.
#[test]
fn a_missing_users_file_is_a_start_from_nothing() {
    let prepared = prepare_over(
        None,
        Some(r#"{"defaultMode":"acceptEdits"}"#),
        engine_ports::SessionHome::Session,
    );
    assert_eq!(
        without_ours(home_settings(&prepared)),
        doc(r#"{"permissions":{"defaultMode":"acceptEdits"}}"#)
    );
    assert!(prepared.left_out.is_empty());
    let bare = prepare_over(None, None, engine_ports::SessionHome::Session);
    assert_eq!(without_ours(home_settings(&bare)), doc("{}"));
}

/// The user's settings are copied into the home afresh at every launch, so her edits reach the next launch and the session's own edits do not survive.
#[test]
fn the_users_settings_are_copied_afresh_at_every_launch() {
    assert!(!Claude::new().merges().contains(&"settings.json"));
    let first = prepare_over(
        Some(users(r#"{"model":"opus"}"#)),
        None,
        engine_ports::SessionHome::Session,
    );
    let second = prepare_over(
        Some(users(r#"{"model":"sonnet"}"#)),
        None,
        engine_ports::SessionHome::Session,
    );
    assert_eq!(
        without_ours(home_settings(&first)),
        doc(r#"{"model":"opus"}"#)
    );
    assert_eq!(
        without_ours(home_settings(&second)),
        doc(r#"{"model":"sonnet"}"#)
    );
}

/// Under a host home the config dir is the user's own and never written, so none of her settings are copied anywhere and nothing is reported.
#[test]
fn under_a_host_home_nothing_of_her_settings_is_copied() {
    for user in [users(r#"{"attribution":{"commit":"MARK"}}"#), users("[1]")] {
        let prepared = prepare_over(
            Some(user),
            Some(r#"{"defaultMode":"acceptEdits"}"#),
            engine_ports::SessionHome::Host,
        );
        assert_eq!(file_of(&prepared, "settings.json"), None);
        assert!(prepared.left_out.is_empty());
        for file in &prepared.files {
            assert!(
                !String::from_utf8_lossy(&file.bytes).contains("MARK"),
                "{}",
                file.rel
            );
        }
    }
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

/// Every Windows startup and profile variable is on both allowlists, since a program cannot start on Windows without them and claude finds its home through USERPROFILE.
#[test]
fn every_windows_startup_and_profile_variable_is_on_both_allowlists() {
    let profile = engine_ports::WINDOWS_PROFILE_VARIABLES
        .iter()
        .map(|(n, _)| n);
    for name in engine_ports::WINDOWS_STARTUP_VARIABLES
        .iter()
        .chain(profile)
    {
        assert!(ENV_ALLOWLIST.contains(name), "{name} reaches a turn");
        assert!(
            INTERACTIVE_ENV_ALLOWLIST.contains(name),
            "{name} reaches the terminal"
        );
    }
}

/// On Windows the caller's profile and system variables pass on to the engine unchanged, for a turn and the terminal.
#[test]
fn on_windows_the_profile_and_the_system_pass_on_as_the_caller_has_them() {
    let mut asked = request();
    asked.env = windows_caller();
    for command in [
        Claude::new().drive_turn(&asked).unwrap(),
        Claude::new().drive_interactive(&asked).unwrap(),
    ] {
        for (name, _) in engine_ports::WINDOWS_PROFILE_VARIABLES {
            assert_eq!(command.env[*name], asked.env[*name], "{name}");
        }
        for name in engine_ports::WINDOWS_STARTUP_VARIABLES {
            assert_eq!(command.env[*name], asked.env[*name], "{name}");
        }
        assert_eq!(command.env["PATH"], asked.env["PATH"]);
    }
}

/// Under a host home HOME is the home the composition root resolved, not the environment's (Git Bash sets its own), and the profile variables pass on unchanged.
#[test]
fn a_host_session_home_is_the_resolved_home_and_her_profile_passes_on() {
    let mut asked = request();
    asked.settings = settings(|s| s.session_home = SessionHome::Host);
    asked.env = windows_caller();
    asked
        .env
        .insert("HOME".to_string(), "/c/Users/her".to_string());
    asked.user_home = Some(r"C:\Users\her".to_string());
    for command in [
        Claude::new().drive_turn(&asked).unwrap(),
        Claude::new().drive_interactive(&asked).unwrap(),
    ] {
        assert_eq!(command.env["HOME"], r"C:\Users\her");
        assert_eq!(command.env["CLAUDE_CONFIG_DIR"], r"C:\Users\her/.claude");
        for (name, _) in engine_ports::WINDOWS_PROFILE_VARIABLES {
            assert_eq!(command.env[*name], asked.env[*name], "{name}");
        }
    }
}

/// claude has no notice to give about a plan that names an agent.
#[test]
fn claude_advises_nothing_of_a_plan() {
    use engine_ports::Engine;
    let planned = engine_ports::Planned {
        agent: "dev".to_string(),
        ..engine_ports::Planned::default()
    };
    assert!(Claude::new().advise(&planned).is_empty());
}

use crate::drive::MCP_CONFIG_FILE;

// ------------------------------------------- what a launch carries (claude)
//
// Owner ruling 2026-11-12: everything ctxloom delivered at rest rides the
// launch, from the run agent's selection, in every working directory. Probed
// on claude 2.1.322 (no model call: the stream's `init` event, from a
// temporary project and a temporary CLAUDE_CONFIG_DIR):
// - `--mcp-config <file>` loads its servers (`source: dynamic`, connected),
//   and a server of the same name as a project `.mcp.json` one replaces it;
// - `commands/<name>.md` and `skills/<name>/SKILL.md` under CLAUDE_CONFIG_DIR
//   are offered (`slash_commands`, `skills`);
// - `--disallowedTools` is variadic, so it is not used: the deny list is
//   `permissions.deny` where the agent's document lives.

/// What a launch with `surfaces` prepares for a session home (`host`: the
/// user's own config dir).
fn prepare_carrying(
    interactive: bool,
    session_home: SessionHome,
    permissions: Option<&str>,
    surfaces: surface_ports::Inputs,
) -> engine_ports::Prepared {
    Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "c".to_string(),
            offered: Vec::new(),
            interactive,
            cwd: Some("/p".to_string()),
            existing: Default::default(),
            permissions: permissions.map(String::from),
            session_home,
            surfaces: engine_ports::LaunchSurfaces(surfaces),
        })
        .unwrap()
}

fn hook(command: &str, args: &[&str]) -> surface_ports::Hook {
    surface_ports::Hook {
        command: command.to_string(),
        args: args.iter().map(ToString::to_string).collect(),
        ..Default::default()
    }
}

fn carried() -> surface_ports::Inputs {
    let mut hooks = std::collections::BTreeMap::new();
    hooks.insert("pre_shell".to_string(), vec![hook("echo", &["AUTHORED"])]);
    hooks.insert(
        "session_start".to_string(),
        vec![hook("ctxloom", &["hook", "session-start"])],
    );
    hooks.insert(
        "post_tool".to_string(),
        vec![surface_ports::Hook {
            tool: "skill".to_string(),
            ..hook("ctxloom", &["hook", "skill-mates"])
        }],
    );
    surface_ports::Inputs {
        hooks,
        statusline: true,
        deny_tools: vec!["Bash".to_string(), "WebFetch".to_string()],
        mcp: vec![surface_ports::McpServer {
            name: "tool".to_string(),
            command: "tool-cmd".to_string(),
            args: vec!["--flag".to_string()],
            ..Default::default()
        }],
        commands: vec![surface_ports::Command {
            name: "demo/example".to_string(),
            description: "Example".to_string(),
            body: "EXAMPLE-BODY".to_string(),
        }],
        skills: vec![surface_ports::Skill {
            name: "reviewer".to_string(),
            description: "Reviews".to_string(),
            files: vec![surface_ports::SkillFile {
                path: "SKILL.md".to_string(),
                bytes: b"---\nname: reviewer\n---\n".to_vec(),
                executable: false,
            }],
        }],
        ..Default::default()
    }
}

fn hooks_doc(prepared: &engine_ports::Prepared) -> surface_ports::Json {
    surface_ports::Json::parse(&file_of(prepared, HOOKS_FILE).expect("the hooks file")).unwrap()
}

/// Every hook command line of `event` in a claude settings document.
fn commands_of(doc: &surface_ports::Json, event: &str) -> Vec<String> {
    doc.get("hooks")
        .and_then(|h| h.get(event))
        .and_then(surface_ports::Json::as_array)
        .into_iter()
        .flatten()
        .flat_map(|group| {
            group
                .get("hooks")
                .and_then(surface_ports::Json::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .map(|h| {
            let mut line = vec![h
                .get("command")
                .and_then(surface_ports::Json::as_str)
                .unwrap_or_default()
                .to_string()];
            for arg in h
                .get("args")
                .and_then(surface_ports::Json::as_array)
                .cloned()
                .unwrap_or_default()
            {
                line.push(arg.as_str().unwrap_or_default().to_string());
            }
            line.join(" ")
        })
        .collect()
}

/// Authored hooks and ctxloom's own callbacks are written to the hooks file beside the capture events, each once, with a callback sharing the capture entry.
#[test]
fn the_authored_hooks_and_ctxlooms_callbacks_ride_the_hooks_file() {
    let prepared = prepare_carrying(true, SessionHome::Session, None, carried());
    let doc = hooks_doc(&prepared);
    let pre = commands_of(&doc, "PreToolUse");
    assert!(pre.contains(&"echo AUTHORED".to_string()), "{pre:?}");
    let start = commands_of(&doc, "SessionStart");
    assert_eq!(
        start,
        ["ctxloom hook claude-code execute SessionStart"],
        "the capture callback and the session-start one are one entry"
    );
    let post = commands_of(&doc, "PostToolUse");
    assert!(
        post.contains(&"ctxloom hook claude-code execute PostToolUse".to_string()),
        "skill-mates: {post:?}"
    );
    // The capture events are still there.
    assert!(!commands_of(&doc, "Stop").is_empty());
}

/// A child's turn registers no session-start hook whatever the launch carries, but keeps its authored tool hooks.
#[test]
fn a_childs_turn_carries_no_session_start_hook() {
    let prepared = prepare_carrying(false, SessionHome::Session, None, carried());
    let doc = hooks_doc(&prepared);
    assert!(commands_of(&doc, "SessionStart").is_empty());
    assert!(commands_of(&doc, "PreToolUse").contains(&"echo AUTHORED".to_string()));
}

/// The statusline is set in the hooks file, which outranks user scope, and is absent when the project manages none.
#[test]
fn the_statusline_rides_the_hooks_file() {
    let prepared = prepare_carrying(true, SessionHome::Session, None, carried());
    let doc = hooks_doc(&prepared);
    assert_eq!(
        doc.get("statusLine")
            .and_then(|s| s.get("command"))
            .and_then(surface_ports::Json::as_str),
        Some("ctxloom hook claude-code execute statusline")
    );
    assert_eq!(
        doc.get("statusLine").and_then(|s| s.get("refreshInterval")),
        Some(&surface_ports::Json::Number(
            crate::STATUSLINE_REFRESH_SECONDS.to_string()
        ))
    );
    let none = prepare_carrying(
        true,
        SessionHome::Session,
        None,
        surface_ports::Inputs::default(),
    );
    assert!(hooks_doc(&none).get("statusLine").is_none());
}

/// `deny_tools` is added to `permissions.deny` of the user settings after the document's own denies, or into the hooks file's permissions under a host home.
#[test]
fn deny_tools_ride_the_permissions_where_the_document_lives() {
    let doc = |prepared: &engine_ports::Prepared| {
        surface_ports::Json::parse(&file_of(prepared, "settings.json").unwrap()).unwrap()
    };
    let deny = |doc: &surface_ports::Json| -> Vec<String> {
        doc.get("permissions")
            .and_then(|p| p.get("deny"))
            .and_then(surface_ports::Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    };
    let with = prepare_carrying(
        false,
        SessionHome::Session,
        Some(r#"{"defaultMode":"plan","deny":["WebFetch"]}"#),
        carried(),
    );
    assert_eq!(deny(&doc(&with)), ["WebFetch", "Bash"]);
    assert_eq!(
        doc(&with)
            .get("permissions")
            .and_then(|p| p.get("defaultMode"))
            .and_then(surface_ports::Json::as_str),
        Some("plan")
    );
    let alone = prepare_carrying(false, SessionHome::Session, None, carried());
    assert_eq!(deny(&doc(&alone)), ["Bash", "WebFetch"]);
    // Under `host` the user's settings are never written: the deny list is
    // the hooks file's permissions, beside the document.
    let host = prepare_carrying(false, SessionHome::Host, None, carried());
    assert!(file_of(&host, "settings.json").is_none());
    assert_eq!(deny(&hooks_doc(&host)), ["Bash", "WebFetch"]);
}

/// The launch's servers are written to the MCP config file the command names with `--mcp-config`, with ctxloom's own server always present and winning over a bundle server of the same name, and an option rather than the prompt following the flag.
#[test]
fn the_servers_ride_an_mcp_config_the_command_names() {
    let prepared = prepare_carrying(false, SessionHome::Session, None, carried());
    let mcp = surface_ports::Json::parse(&file_of(&prepared, MCP_CONFIG_FILE).unwrap()).unwrap();
    assert_eq!(
        mcp.get("mcpServers")
            .and_then(|s| s.get("tool"))
            .and_then(|t| t.get("command"))
            .and_then(surface_ports::Json::as_str),
        Some("tool-cmd")
    );
    let none = prepare_carrying(
        false,
        SessionHome::Session,
        None,
        surface_ports::Inputs::default(),
    );
    // Slice 3 step 3 (T20): every session home registers ctxloom's own
    // server, the running program's `mcp serve`, with no identity in the
    // entry (the engine's environment carries it).
    let ours = surface_ports::Json::parse(&file_of(&none, MCP_CONFIG_FILE).unwrap()).unwrap();
    assert_eq!(
        ours,
        surface_ports::Json::parse(
            r#"{"mcpServers":{"ctxloom":{"command":"ctxloom","args":["mcp","serve","--no-message-notes"]}}}"#
        )
        .unwrap()
    );
    assert_eq!(
        mcp.get("mcpServers")
            .and_then(|s| s.get("ctxloom"))
            .and_then(|t| t.get("command"))
            .and_then(surface_ports::Json::as_str),
        Some("ctxloom")
    );
    // OD-6: a bundle's server named `ctxloom` is shadowed by ctxloom's own.
    let mut shadowing = carried();
    shadowing.mcp[0].name = "ctxloom".to_string();
    let shadowed = prepare_carrying(false, SessionHome::Session, None, shadowing);
    let shadowed =
        surface_ports::Json::parse(&file_of(&shadowed, MCP_CONFIG_FILE).unwrap()).unwrap();
    assert_eq!(
        shadowed
            .get("mcpServers")
            .and_then(|s| s.get("ctxloom"))
            .and_then(|t| t.get("command"))
            .and_then(surface_ports::Json::as_str),
        Some("ctxloom")
    );
    let mut asked = request();
    asked.prompt = "the opening".to_string();
    for command in [
        Claude::new().drive_turn(&asked).unwrap(),
        Claude::new().drive_interactive(&asked).unwrap(),
    ] {
        let at = command
            .args
            .iter()
            .position(|a| a == "--mcp-config")
            .expect("--mcp-config");
        assert_eq!(
            command.args[at + 1],
            format!("{}/{MCP_CONFIG_FILE}", asked.home)
        );
        // It takes many files: an option follows it, never the prompt.
        assert!(command.args[at + 2].starts_with("--"), "{:?}", command.args);
    }
}

/// A launch with no context lists no MCP server (ctxloom's own included) and allows none of its tools, leaving the agent's document as written, while the hooks stay.
#[test]
fn a_launch_with_no_context_registers_no_server_and_allows_none_of_ours() {
    let bare = || surface_ports::Inputs {
        no_context: true,
        ..Default::default()
    };
    for interactive in [false, true] {
        let prepared = prepare_carrying(interactive, SessionHome::Session, None, bare());
        assert_eq!(
            surface_ports::Json::parse(&file_of(&prepared, MCP_CONFIG_FILE).unwrap()).unwrap(),
            doc(r#"{"mcpServers":{}}"#)
        );
        let hooks = hooks_doc(&prepared);
        assert_eq!(hooks.get("permissions"), None, "{hooks:?}");
        assert!(hooks.get("hooks").is_some(), "{hooks:?}");
        assert_eq!(home_settings(&prepared).get("permissions"), None);
        let written = prepare_carrying(
            interactive,
            SessionHome::Session,
            Some(r#"{"allow":["Read"]}"#),
            bare(),
        );
        assert_eq!(
            home_settings(&written).get("permissions"),
            Some(&doc(r#"{"allow":["Read"]}"#))
        );
    }
    let host = prepare_carrying(
        false,
        SessionHome::Host,
        Some(r#"{"allow":["Read"]}"#),
        bare(),
    );
    assert_eq!(
        hooks_doc(&host).get("permissions"),
        Some(&doc(r#"{"allow":["Read"]}"#))
    );
    let none = prepare_carrying(false, SessionHome::Host, None, bare());
    assert_eq!(hooks_doc(&none).get("permissions"), None);
}

/// Commands and skills are written into the session home's user-scope `commands/` and `skills/`.
#[test]
fn the_commands_and_skills_ride_the_session_home() {
    let prepared = prepare_carrying(true, SessionHome::Session, None, carried());
    assert_eq!(
        file_of(&prepared, "commands/demo-example.md").unwrap(),
        "---\ndescription: Example\n---\n\nEXAMPLE-BODY"
    );
    assert!(file_of(&prepared, "skills/reviewer/SKILL.md").is_some());
}

/// A skill's declared script keeps its executable bit where the launch writes it (the session home, or the checkout under a host home) and no other file gets it.
#[test]
fn a_skills_declared_script_rides_the_launch_executable() {
    let mut surfaces = carried();
    surfaces.skills[0].files.push(surface_ports::SkillFile {
        path: "scripts/run.sh".to_string(),
        bytes: b"#!/bin/sh\necho ran\n".to_vec(),
        executable: true,
    });
    let executable = |files: &[engine_ports::HomeFile], rel: &str| {
        files
            .iter()
            .find(|f| f.rel == rel)
            .unwrap_or_else(|| panic!("no {rel}: {files:?}"))
            .executable
    };
    let session = prepare_carrying(true, SessionHome::Session, None, surfaces.clone());
    assert!(executable(&session.files, "skills/reviewer/scripts/run.sh"));
    assert!(!executable(&session.files, "skills/reviewer/SKILL.md"));
    assert!(!executable(&session.files, "commands/demo-example.md"));
    let host = prepare_carrying(true, SessionHome::Host, None, surfaces);
    assert!(executable(
        &host.workspace_files,
        ".claude/skills/reviewer/scripts/run.sh"
    ));
    assert!(!executable(
        &host.workspace_files,
        ".claude/skills/reviewer/SKILL.md"
    ));
}

/// Under a host home commands and skills are written into the checkout's `.claude/` (hidden from git) instead of the user's own config dir, and a session home keeps them in itself.
#[test]
fn under_a_host_home_the_commands_and_skills_ride_into_the_checkout() {
    let host = prepare_carrying(true, SessionHome::Host, None, carried());
    let rels: Vec<&str> = host
        .workspace_files
        .iter()
        .map(|f| f.rel.as_str())
        .collect();
    assert_eq!(
        rels,
        [
            ".claude/commands/demo-example.md",
            ".claude/skills/reviewer/SKILL.md"
        ]
    );
    assert!(file_of(&host, "commands/demo-example.md").is_none());
    assert_eq!(
        Claude::new().workspace_patterns(SessionHome::Host),
        [".claude/commands/", ".claude/skills/"]
    );
    let session = prepare_carrying(true, SessionHome::Session, None, carried());
    assert!(session.workspace_files.is_empty());
    assert!(Claude::new()
        .workspace_patterns(SessionHome::Session)
        .is_empty());
}

/// A carried hook narrowed to a tool class claude has no tool for refuses the launch instead of being silently dropped.
#[test]
fn a_hook_claude_cannot_narrow_refuses_the_launch() {
    let mut surfaces = carried();
    surfaces.hooks.insert(
        "pre_tool".to_string(),
        vec![surface_ports::Hook {
            tool: "browser".to_string(),
            ..hook("x", &[])
        }],
    );
    let refused = Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "c".to_string(),
            offered: Vec::new(),
            interactive: true,
            cwd: Some("/p".to_string()),
            existing: Default::default(),
            permissions: None,
            session_home: SessionHome::Session,
            surfaces: engine_ports::LaunchSurfaces(surfaces),
        })
        .unwrap_err();
    assert!(
        matches!(&refused, EngineError::CannotCarry { engine, ext_err_txt }
            if engine == "claude-code" && ext_err_txt.contains("\"browser\"")),
        "{refused:?}"
    );
}

// ---- MCP_TOOL_TIMEOUT (owner ruling Q12, step 8) ----

/// An MCP tool timeout is set only when the approval timeout exceeds 300 seconds, to that time plus a minute in milliseconds, and never at or under it.
#[test]
fn an_mcp_tool_timeout_is_set_only_past_three_hundred_seconds() {
    use crate::{mcp_tool_timeout, MCP_TOOL_TIMEOUT_FLOOR, MCP_TOOL_TIMEOUT_MARGIN};
    use std::time::Duration;
    assert_eq!(MCP_TOOL_TIMEOUT_FLOOR, Duration::from_secs(300));
    assert_eq!(MCP_TOOL_TIMEOUT_MARGIN, Duration::from_secs(60));
    assert_eq!(
        mcp_tool_timeout(Duration::from_secs(3600)).as_deref(),
        Some("3660000")
    );
    assert_eq!(
        mcp_tool_timeout(Duration::from_secs(301)).as_deref(),
        Some("361000")
    );
    for under in [0, 2, 299, 300] {
        assert_eq!(
            mcp_tool_timeout(Duration::from_secs(under)),
            None,
            "{under}"
        );
    }
}

/// A child's turn and a hosted child get the MCP tool timeout a long approval timeout needs, over whatever the caller had, and the terminal session and the default case get none.
#[test]
fn a_childs_turn_is_given_an_mcp_tool_timeout_past_a_long_approval_timeout() {
    let mut asked = request();
    asked.env = env(&[("PATH", "/usr/bin"), ("MCP_TOOL_TIMEOUT", "1000")]);
    asked.settings.approval_timeout = std::time::Duration::from_secs(3600);
    let turn = Claude::new().drive_turn(&asked).unwrap();
    assert_eq!(
        turn.env.get(crate::MCP_TOOL_TIMEOUT).map(String::as_str),
        Some("3660000")
    );
    let child = crate::child::child_command(&engine_ports::ChildSpec {
        home: asked.home.clone(),
        context_path: asked.context_path.clone(),
        env: asked.env.clone(),
        user_home: None,
        cwd: asked.cwd.clone(),
        model: String::new(),
        effort: String::new(),
        settings: asked.settings.clone(),
        resume: None,
        session_id: None,
        permissions: engine_ports::ChildPermissions::default(),
    })
    .unwrap();
    assert_eq!(
        child.env.get(crate::MCP_TOOL_TIMEOUT).map(String::as_str),
        Some("3660000")
    );
    let mut terminal = asked.clone();
    terminal.prompt = String::new();
    let tui = Claude::new().drive_interactive(&terminal).unwrap();
    assert!(!tui.env.contains_key(crate::MCP_TOOL_TIMEOUT), "{tui:?}");
    let mut default = request();
    default.env = env(&[("PATH", "/usr/bin")]);
    let turn = Claude::new().drive_turn(&default).unwrap();
    assert!(!turn.env.contains_key(crate::MCP_TOOL_TIMEOUT), "{turn:?}");
}

/// When ctxloom sets the MCP tool timeout the name is owned and an env entry of that name is ignored with a notice, while when unset the entry may supply one.
#[test]
fn a_set_mcp_tool_timeout_is_owned_and_no_entry_replaces_it() {
    let caller = env(&[("PATH", "/usr/bin")]);
    let entry = engine_ports::EnvEntry {
        variable: crate::MCP_TOOL_TIMEOUT.to_string(),
        template: engine_ports::EnvTemplate::parse("1000").unwrap(),
    };
    let world = engine_ports::EnvWorld {
        caller: &caller,
        dotenv: None,
        user_home: None,
        project_root: None,
        session_home: None,
    };
    let mut asked = request();
    asked.env = caller.clone();
    asked.settings.approval_timeout = std::time::Duration::from_secs(3600);
    let mut turn = Claude::new().drive_turn(&asked).unwrap();
    let owned = engine_ports::owned_names(&caller, &turn.env, &[]);
    let said = engine_ports::apply_env(
        std::slice::from_ref(&entry),
        &world,
        engine_ports::Dotenv::Absent,
        &mut turn.env,
        &owned,
    );
    assert_eq!(
        turn.env.get(crate::MCP_TOOL_TIMEOUT).map(String::as_str),
        Some("3660000")
    );
    assert_eq!(
        said,
        [engine_ports::Ignored::Owned {
            variable: crate::MCP_TOOL_TIMEOUT.to_string()
        }]
    );
    let mut default = request();
    default.env = caller.clone();
    let mut turn = Claude::new().drive_turn(&default).unwrap();
    let owned = engine_ports::owned_names(&caller, &turn.env, &[]);
    let said = engine_ports::apply_env(
        std::slice::from_ref(&entry),
        &world,
        engine_ports::Dotenv::Absent,
        &mut turn.env,
        &owned,
    );
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(
        turn.env.get(crate::MCP_TOOL_TIMEOUT).map(String::as_str),
        Some("1000")
    );
}

/// A re-assembled context is handed to claude at its next prompt or tool result hook and at no other hook, which stays owed.
#[test]
fn a_context_is_handed_to_claude_at_its_next_prompt_or_tool_result() {
    use agent_feed_port::AgentFeed;
    use agent_feed_port::{Gate, Recorded};
    let claude = Claude::new();
    let token = || Recorded::applied(Gate::ContextRedelivered, true).expect("recorded");
    for hook in ["UserPromptSubmit", "PostToolUse"] {
        assert!(claude.carries_context(hook), "{hook}");
        assert_eq!(
            claude.hand_context(token(), hook, "the context"),
            Some("the context".to_string()),
            "{hook}"
        );
    }
    for hook in ["SessionStart", "Stop", "PreCompact", ""] {
        assert!(!claude.carries_context(hook), "{hook}");
        assert_eq!(
            claude.hand_context(token(), hook, "the context"),
            None,
            "{hook}"
        );
    }
}

/// ctxloom's `mcp serve` entry carries the wake poster only for a terminal session, since the daemon is the one delivery owner for a hosted child.
#[test]
fn test_ctxloom_server_entry_has_the_wake_poster_only_for_a_terminal_session() {
    let args = |interactive: bool| {
        let prepared = prepare_carrying(
            interactive,
            SessionHome::Session,
            None,
            surface_ports::Inputs::default(),
        );
        let mcp =
            surface_ports::Json::parse(&file_of(&prepared, MCP_CONFIG_FILE).unwrap()).unwrap();
        mcp.get("mcpServers")
            .and_then(|s| s.get("ctxloom"))
            .and_then(|t| t.get("args"))
            .cloned()
            .unwrap()
    };
    assert_eq!(
        args(true),
        surface_ports::Json::parse(r#"["mcp","serve"]"#).unwrap()
    );
    assert_eq!(
        args(false),
        surface_ports::Json::parse(r#"["mcp","serve","--no-message-notes"]"#).unwrap()
    );
}

/// An interactive claude session resumes by its native session, since its session-start hook binds it.
#[test]
fn test_an_interactive_session_resumes() {
    assert!(engine_ports::Engine::resumes_interactive(&Claude::calling(
        "ctxloom"
    )));
}

/// The idle window of an MCP call is raised only for an ask that may wait past claude's own (30 minutes), by the ask's time and a minute,
/// so that no other server of the agent is given a shorter one; a child gets it, the terminal and the default case none.
#[test]
fn an_mcp_idle_timeout_is_set_only_for_an_ask_that_may_outwait_claudes_own() {
    use crate::{mcp_tool_idle_timeout, MCP_TOOL_IDLE_TIMEOUT};
    use std::time::Duration;
    assert_eq!(
        mcp_tool_idle_timeout(Duration::from_secs(3600)).as_deref(),
        Some("3660000")
    );
    for under in [0, 300, 1740] {
        assert_eq!(
            mcp_tool_idle_timeout(Duration::from_secs(under)),
            None,
            "{under}"
        );
    }
    let mut asked = request();
    asked.env = env(&[("PATH", "/usr/bin")]);
    asked.settings.approval_timeout = Duration::from_secs(3600);
    let spec = |asked: &engine_ports::TurnRequest| engine_ports::ChildSpec {
        home: asked.home.clone(),
        context_path: asked.context_path.clone(),
        env: asked.env.clone(),
        user_home: None,
        cwd: asked.cwd.clone(),
        model: String::new(),
        effort: String::new(),
        settings: asked.settings.clone(),
        resume: None,
        session_id: None,
        permissions: engine_ports::ChildPermissions::default(),
    };
    let child = crate::child::child_command(&spec(&asked)).unwrap();
    assert_eq!(
        child.env.get(MCP_TOOL_IDLE_TIMEOUT).map(String::as_str),
        Some("3660000")
    );
    let mut terminal = asked.clone();
    terminal.prompt = String::new();
    let tui = Claude::new().drive_interactive(&terminal).unwrap();
    assert!(!tui.env.contains_key(MCP_TOOL_IDLE_TIMEOUT), "{tui:?}");
    let mut default = request();
    default.env = env(&[("PATH", "/usr/bin")]);
    let child = crate::child::child_command(&spec(&default)).unwrap();
    assert!(!child.env.contains_key(MCP_TOOL_IDLE_TIMEOUT));
}

/// A claude whose callbacks are left out (an agent in a container, where ctxloom's program is not): the home's settings and servers name
/// none of ctxloom's own, and an author's hook and server stay.
#[test]
fn without_callbacks_no_file_of_the_home_names_ctxlooms_own_program_and_the_authored_ones_stay() {
    let request = PrepareRequest {
        home: "/h".to_string(),
        context: "c".to_string(),
        offered: Vec::new(),
        interactive: false,
        cwd: Some("/p".to_string()),
        existing: Default::default(),
        permissions: Some(r#"{"deny":["WebFetch"]}"#.to_string()),
        session_home: SessionHome::Session,
        surfaces: engine_ports::LaunchSurfaces(carried()),
    };
    let prepared = Claude::new().without_callbacks().prepare(&request).unwrap();
    let doc = hooks_doc(&prepared);
    for event in ["PreToolUse", "PostToolUse", "Stop", "UserPromptSubmit"] {
        let ours: Vec<String> = commands_of(&doc, event)
            .into_iter()
            .filter(|c| c.starts_with("ctxloom"))
            .collect();
        assert!(ours.is_empty(), "{event}: {ours:?}");
    }
    assert!(commands_of(&doc, "PreToolUse").contains(&"echo AUTHORED".to_string()));
    assert!(
        doc.get("statusLine").is_none(),
        "the statusline is a callback"
    );
    let mcp = surface_ports::Json::parse(&file_of(&prepared, MCP_CONFIG_FILE).unwrap()).unwrap();
    let servers = mcp.get("mcpServers").expect("servers");
    assert!(servers.get("ctxloom").is_none(), "{mcp:?}");
    assert!(servers.get("tool").is_some());
    let settings = file_of(&prepared, "settings.json").unwrap();
    assert!(
        !settings.contains("mcp__ctxloom"),
        "no allowance of tools that are not there: {settings}"
    );
    assert!(
        settings.contains("WebFetch"),
        "the role's own denial stays: {settings}"
    );
    for file in &prepared.files {
        let text = String::from_utf8_lossy(&file.bytes);
        assert!(!text.contains("\"ctxloom\","), "{}: {text}", file.rel);
        assert!(
            !text.contains("hook claude-code execute"),
            "{}: {text}",
            file.rel
        );
    }
}
