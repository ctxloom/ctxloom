//! Claude Code's drive half: a child agent runs turn-as-command.
//!
//! One turn is one `claude -p` command: the prompt on stdin, the assembled
//! context in a file given to `--append-system-prompt-file`, the stream of
//! events on stdout (`--output-format stream-json --verbose`, read by
//! [`crate::stream`]). A later turn is a new command carrying
//! `--resume <native session id>`, the id turn 1's stream named. Nothing runs
//! between turns. The turn is heard through its hooks (owner ruling 51): the
//! session home's `ctxloom-hooks.json` registers the per-turn events and the
//! command names it with `--settings` (the agent's permissions are the home's
//! own `settings.json`, apart, owner ruling 145); the stream is read for the reply and the turn's
//! outcome.
//!
//! The command's environment is built here and is all it gets: the session
//! home as `CLAUDE_CONFIG_DIR` (the user's `~/.claude` is never named), the
//! caller's own `HOME` (owner ruling 2026-12-08), and the caller's variables
//! that are on [`ENV_ALLOWLIST`].

use std::collections::BTreeMap;

use engine_ports::{
    copy_in, Credentials, Engine, EngineError, HomeFile, LeftOut, PrepareRequest, Prepared,
    SessionHome, TurnCommand, TurnOutcome, TurnOutput, TurnRequest,
};

use surface_ports::Json;

use crate::{stream, Claude, NAME};

/// ctxloom's own settings file in the session home: its hooks, which the
/// command names with `--settings` (owner ruling 145: apart from the agent's
/// permissions, since claude refuses a settings file whole, hooks and all,
/// for one invalid value).
pub const HOOKS_FILE: &str = "ctxloom-hooks.json";

/// ctxloom's MCP config in the session home: the servers the run's selection
/// carries, which the command names with `--mcp-config` (owner ruling
/// 2026-11-12: they ride the launch). Written at every launch, `{}` of
/// servers with none.
pub const MCP_CONFIG_FILE: &str = "ctxloom-mcp.json";

/// The user-scope settings file of claude's config dir: in the session home,
/// which is the session's CLAUDE_CONFIG_DIR, it holds the user's own
/// settings with the agent's permissions document as their `permissions`
/// (owner rulings 145, 169), and none of ctxloom's hooks.
/// The variable that names a read-only folder of installed plugins and marketplaces, which the program loads in place.
pub(crate) const PLUGIN_SEED_VARIABLE: &str = "CLAUDE_CODE_PLUGIN_SEED_DIR";

/// The two keys of her settings that make her plugins there.
const PLUGIN_KEYS: [&str; 2] = ["enabledPlugins", "extraKnownMarketplaces"];

pub const USER_SETTINGS_FILE: &str = "settings.json";

/// claude's own state file in its config dir (the session home): what it
/// keeps of its onboarding and of each project it ran in.
pub const STATE_FILE: &str = ".claude.json";

/// ctxloom's approval prompt as claude names it: the `approval_prompt` tool
/// of ctxloom's own MCP server (`ctxloom`), which `--permission-prompt-tool`
/// names for a child and a one-shot (step 8, U6, D7), so every ask its
/// permissions make waits on the user's answer through the daemon. It needs
/// no allow entry, and no PermissionRequest hook of ctxloom's decides beside
/// it (probe P0: the hook races the tool). The terminal session asks at its
/// own terminal (S28) and is given none.
pub const APPROVAL_PROMPT_TOOL: &str = "mcp__ctxloom__approval_prompt";

/// The variable claude reads its MCP tool calls' time limit from, in
/// milliseconds (owner ruling Q12, step 8).
pub const MCP_TOOL_TIMEOUT: &str = "MCP_TOOL_TIMEOUT";

/// The longest ask a child's approval prompt call is known to outlast
/// without [`MCP_TOOL_TIMEOUT`] (probe P0: a 310 s wait survived): at or
/// under it, the variable is not set (Q12).
pub const MCP_TOOL_TIMEOUT_FLOOR: std::time::Duration = std::time::Duration::from_secs(300);

/// How far past the ask's own time [`MCP_TOOL_TIMEOUT`] is set, so the ask
/// expires, and its call is answered, before claude gives up on the call.
pub const MCP_TOOL_TIMEOUT_MARGIN: std::time::Duration = std::time::Duration::from_secs(60);

/// The [`MCP_TOOL_TIMEOUT`] a child (a hosted child's or a one-shot's turn)
/// is given for asks that wait `approval_timeout` (Q12): over
/// [`MCP_TOOL_TIMEOUT_FLOOR`], the timeout plus [`MCP_TOOL_TIMEOUT_MARGIN`],
/// in milliseconds; otherwise none, and claude's own limit stands.
pub fn mcp_tool_timeout(approval_timeout: std::time::Duration) -> Option<String> {
    (approval_timeout > MCP_TOOL_TIMEOUT_FLOOR).then(|| {
        (approval_timeout + MCP_TOOL_TIMEOUT_MARGIN)
            .as_millis()
            .to_string()
    })
}

/// The variable claude reads the idle window of its MCP tool calls from, in milliseconds: a call that gets no answer and no progress
/// for this long is given up, whatever `MCP_TOOL_TIMEOUT` says (Claude Code documentation, environment variables; 2.1.203 and later
/// apply it to stdio servers too, with 30 minutes by default). It covers every MCP server of the agent, not ctxloom's alone.
pub const MCP_TOOL_IDLE_TIMEOUT: &str = "CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT";

/// The idle window that claude gives a stdio server's call when none is set.
pub const MCP_IDLE_DEFAULT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// The [`MCP_TOOL_IDLE_TIMEOUT`] for asks that wait `approval_timeout`: only when the ask may wait past claude's own idle window, so
/// that no other server of the agent is given a shorter one than it has; the ask's time plus [`MCP_TOOL_TIMEOUT_MARGIN`], in
/// milliseconds.
pub fn mcp_tool_idle_timeout(approval_timeout: std::time::Duration) -> Option<String> {
    let limit = approval_timeout + MCP_TOOL_TIMEOUT_MARGIN;
    (limit > MCP_IDLE_DEFAULT).then(|| limit.as_millis().to_string())
}

/// The context file's name in the session home.
pub const CONTEXT_PROMPT_FILE: &str = "ctxloom-context.md";

/// The program: found on the `PATH` of the process that runs the command.
const PROGRAM: &str = "claude";

/// The variables of the caller's environment a turn is given: how to find
/// programs, locale and temp space, the proxy and certificate settings a
/// network needs, the two ways claude is handed a credential, and what the
/// turn's hook processes need (owner ruling 51): ctxloom's home by name (their
/// `HOME` is the caller's, not ctxloom's), the live project's root
/// (`CTXLOOM_ROOT`: the engine may work in a checkout), the run and its
/// session, and the env-named arrival's endpoint, bearer and certificate,
/// which no host run sets (slice 4 U7) and which are kept for M10b's
/// container arrival (OD-13). On Windows,
/// what a program needs to start (`engine_ports::WINDOWS_STARTUP_VARIABLES`) and
/// the user's profile directories (`engine_ports::WINDOWS_PROFILE_VARIABLES`),
/// passed on as they are; none of them is set on unix. Every other variable
/// stays behind.
pub const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "TEMP",
    "TMP",
    "PATHEXT",
    "COMSPEC",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    engine_ports::DATA_DIR_VARIABLE,
    engine_ports::ROOT_VARIABLE,
    engine_ports::LIFELINE_VARIABLE,
    engine_ports::RUSTUP_HOME,
    engine_ports::CARGO_HOME,
    engine_ports::NPM_CACHE,
    engine_ports::ENDPOINT_VARIABLE,
    engine_ports::BEARER_VARIABLE,
    engine_ports::RUN_VARIABLE,
    engine_ports::INCARNATION_VARIABLE,
    engine_ports::TLS_CERT_VARIABLE,
    engine_ports::SESSION_VARIABLE,
    engine_ports::DELEGATION_LIMIT_VARIABLE,
];

/// The variables of the caller's environment the human's terminal session is
/// given: a turn's, the primary's own token, and the terminal's type and
/// colour depth (`TERM`, `COLORTERM`), without which claude draws in no
/// colour, with her choice to have none (`NO_COLOR`, no-color.org).
pub const INTERACTIVE_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "TERM",
    "COLORTERM",
    "NO_COLOR",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "TEMP",
    "TMP",
    "PATHEXT",
    "COMSPEC",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    engine_ports::DATA_DIR_VARIABLE,
    engine_ports::ROOT_VARIABLE,
    engine_ports::LIFELINE_VARIABLE,
    engine_ports::RUSTUP_HOME,
    engine_ports::CARGO_HOME,
    engine_ports::NPM_CACHE,
    engine_ports::ENDPOINT_VARIABLE,
    engine_ports::BEARER_VARIABLE,
    engine_ports::RUN_VARIABLE,
    engine_ports::INCARNATION_VARIABLE,
    engine_ports::TLS_CERT_VARIABLE,
    engine_ports::SESSION_VARIABLE,
    engine_ports::DELEGATION_LIMIT_VARIABLE,
];

/// The variables any one of which authenticates a child agent's run: the
/// only credential a child is given (never a shared credentials file).
pub const CHILD_CREDENTIAL_ENV: &[&str] = &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"];

/// The variables any one of which authenticates the human's primary session;
/// with one set it shares no login file. (`ANTHROPIC_AUTH_TOKEN` is the
/// primary's alone: it is in the interactive allowlist, not the turn's.)
pub const PRIMARY_CREDENTIAL_ENV: &[&str] = &[
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
];

/// claude's configuration directory under the user's home.
const LOGIN_DIR: &str = ".claude";

/// claude's login file, in its configuration directory.
pub const LOGIN_FILE: &str = ".credentials.json";

/// How the human gives her primary session a credential when no login is
/// shared with it: claude's own `/login`, or the long-lived token claude's
/// `setup-token` makes for a Pro, Max, Team or Enterprise plan.
pub const SIGN_IN: &str = "sign in with /login in the session, or run `claude setup-token` (it needs a Pro, Max, Team or Enterprise plan), then export CLAUDE_CODE_OAUTH_TOKEN";

/// The files of the user's own claude configuration that are copied into a
/// session home as they are. None: her `settings.json` is the base of the
/// home's own (owner ruling 169, [`Claude::over_user_settings`]), and no
/// other file of `~/.claude` crosses.
pub const COPY_IN_ALLOWLIST: &[&str] = &[];

/// At the next prompt submitted or tool result (step 10c U13; QUESTIONS
/// 3(a)): the hook's context, which claude 2.1.325's hook schema takes
/// as `hookSpecificOutput.additionalContext` on both. It caps one
/// hook's additionalContext at 10,000 characters and shows the model a
/// preview of a longer one, which this hands over whole all the same.
impl agent_feed_port::AgentFeed for Claude {
    fn carries_context(&self, hook: &str) -> bool {
        matches!(hook, "UserPromptSubmit" | "PostToolUse")
    }

    fn hand_context(
        &self,
        _: agent_feed_port::Recorded,
        hook: &str,
        context: &str,
    ) -> Option<String> {
        self.carries_context(hook).then(|| context.to_string())
    }
}

impl Claude {
    /// The plugin keys of a home's `settings.json`: hers, with what the home already says laid over them, key by key, so that an answer
    /// given in the worker (a plugin switched off, a marketplace added) is still there at the next launch and a plugin that she has set up
    /// since is added. None of them where she has no plugins to give.
    fn plugin_keys(&self, existing: Option<&Vec<u8>>) -> Vec<(&'static str, Json)> {
        let Some(person) = &self.person_plugins else {
            return Vec::new();
        };
        let read = |bytes: Option<&[u8]>| {
            bytes
                .and_then(|b| std::str::from_utf8(b).ok())
                .and_then(|t| Json::parse(t).ok())
        };
        let hers = read(person.settings.as_deref());
        let home = read(existing.map(Vec::as_slice));
        let members = |doc: &Option<Json>, key: &str| match doc.as_ref().and_then(|d| d.get(key)) {
            Some(Json::Object(members)) => members.clone(),
            _ => Vec::new(),
        };
        let mut keys = Vec::new();
        for key in PLUGIN_KEYS {
            let mut merged = members(&hers, key);
            for (name, value) in members(&home, key) {
                match merged.iter_mut().find(|(n, _)| *n == name) {
                    Some(slot) => slot.1 = value,
                    None => merged.push((name, value)),
                }
            }
            if !merged.is_empty() {
                keys.push((key, Json::Object(merged)));
            }
        }
        keys
    }
}

impl Engine for Claude {
    fn name(&self) -> &str {
        NAME
    }

    /// claude's SessionStart hook binds the session's native id.
    fn resumes_interactive(&self) -> bool {
        true
    }

    fn declared(&self) -> engine_ports::DeclaredEngine {
        engine_ports::DeclaredEngine::new(NAME, &["subscription", "api-key", "login", "none"])
    }

    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        // Hooks are how a session is heard, the terminal's and a child's turn
        // alike (owner ruling 51); a child registers the per-turn events only.
        let mut files = vec![
            HomeFile {
                executable: false,
                rel: CONTEXT_PROMPT_FILE.to_string(),
                bytes: request.context.clone().into_bytes(),
            },
            HomeFile {
                executable: false,
                rel: HOOKS_FILE.to_string(),
                bytes: hooks_settings(request, &self.program, self.callbacks)?.into_bytes(),
            },
            HomeFile {
                executable: false,
                rel: MCP_CONFIG_FILE.to_string(),
                bytes: mcp_config(
                    &request.surfaces.0,
                    &self.program,
                    request.interactive,
                    self.callbacks,
                )
                .into_bytes(),
            },
        ];
        // The commands and skills: the session home's own (its
        // CLAUDE_CONFIG_DIR's user scope); under `host` the config dir is
        // the user's, never written, so they ride into the checkout the
        // engine works in (owner ruling 2026-11-12, Q3).
        let items = items(&request.surfaces.0);
        let workspace_files = match request.session_home {
            SessionHome::Session => {
                files.extend(items.into_iter().map(|file| {
                    HomeFile {
                        executable: file.executable,
                        rel: file
                            .rel
                            .strip_prefix(".claude/")
                            .unwrap_or(&file.rel)
                            .to_string(),
                        bytes: file.bytes,
                    }
                }));
                Vec::new()
            }
            SessionHome::Host => items,
        };
        let mut left_out = Vec::new();
        if request.session_home == SessionHome::Session {
            let (base, skipped) = user_base(self.user_settings.as_ref());
            left_out.extend(skipped);
            files.push(HomeFile {
                executable: false,
                rel: USER_SETTINGS_FILE.to_string(),
                bytes: user_settings(
                    request,
                    base,
                    self.plugin_keys(request.existing.get(USER_SETTINGS_FILE)),
                    self.callbacks,
                )?
                .into_bytes(),
            });
        }
        let existing = request.existing.get(STATE_FILE).map(Vec::as_slice);
        if let Some(bytes) = seeded_state(existing, request.cwd.as_deref()) {
            files.push(HomeFile {
                executable: false,
                rel: STATE_FILE.to_string(),
                bytes,
            });
        }
        Ok(Prepared {
            files,
            copy_in: copy_in(COPY_IN_ALLOWLIST, &request.offered),
            seeds: Vec::new(),
            context_path: format!("{}/{CONTEXT_PROMPT_FILE}", request.home),
            left_out,
            workspace_files,
        })
    }

    fn merges(&self) -> &'static [&'static str] {
        // The home's settings are read back only where her plugins are given, and only the plugin keys are taken from them: the rest,
        // permissions first, is written afresh at every launch, so an agent's loosening of its own settings does not survive.
        match self.person_plugins {
            Some(_) => &[STATE_FILE, USER_SETTINGS_FILE],
            None => &[STATE_FILE],
        }
    }

    fn carry(&self, brings: &engine_ports::Brings) -> engine_ports::Carried {
        crate::carry::carry(brings)
    }

    fn carries_deny_tools(&self) -> bool {
        true
    }

    fn project_runs(&self, files: &std::collections::BTreeMap<String, String>) -> Vec<String> {
        crate::projects::project_runs(files)
    }

    fn without_project_settings(&self) -> Option<engine_ports::ProjectSwitch> {
        Some(crate::carry::project_switch())
    }

    fn workspace_patterns(&self, session_home: SessionHome) -> Vec<String> {
        match session_home {
            SessionHome::Session => Vec::new(),
            SessionHome::Host => vec![
                ".claude/commands/".to_string(),
                ".claude/skills/".to_string(),
            ],
        }
    }

    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        let mut command = TurnCommand::new(program(request));
        command.args = ["-p", "--output-format", "stream-json", "--verbose"]
            .map(String::from)
            .to_vec();
        command.args.push("--append-system-prompt-file".to_string());
        command.args.push(request.context_path.clone());
        push_mcp_config(&mut command.args, request);
        // The turn's hooks: the session dir's settings, as the terminal's.
        push_settings(&mut command.args, request);
        // Its asks wait on the user through ctxloom's prompt (D7), where
        // ctxloom's server rides the launch.
        if request.approval_prompt {
            push_approval_prompt(&mut command.args);
        }
        push_model_and_effort(&mut command.args, request)?;
        if let Some(native_id) = &request.resume {
            command.args.push("--resume".to_string());
            command.args.push(native_id.clone());
        }
        command.env = environment(self, false, request)?;
        command.stdin = request.prompt.clone().into_bytes();
        command.cwd = request.cwd.clone();
        Ok(command)
    }

    /// A variable of the curated allowlist or the credential's child
    /// variables, the primary-only token excluded; or one a settings entry
    /// reads (`${env:NAME}`), the primary-only token included: the config
    /// names it.
    fn child_may_have(&self, settings: &engine_ports::EngineSettings, name: &str) -> bool {
        let policy = settings.credentials(self.credentials());
        passes(name, false, ENV_ALLOWLIST, &policy.child_env)
            || settings.referenced_names().iter().any(|n| n == name)
    }

    fn credentials(&self) -> Credentials {
        Credentials {
            child_env: CHILD_CREDENTIAL_ENV,
            primary_env: PRIMARY_CREDENTIAL_ENV,
            user_dir: LOGIN_DIR,
            user_dir_variable: None,
            login_file: Some(LOGIN_FILE),
            home_dir: "",
            sign_in: SIGN_IN,
            login_optional: false,
            // macOS keeps claude's login in a keychain item per config dir
            // (a file link is ignored); Windows grants a symlink only to a
            // privileged user. Neither is shared by a link, nor copied.
            no_link_on: &["macos", "windows"],
            copy_on: &[],
        }
    }

    fn finish_turn(&self, output: &TurnOutput) -> TurnOutcome {
        stream::read_turn(output)
    }

    fn advise(&self, planned: &engine_ports::Planned) -> Vec<engine_ports::Advice> {
        crate::advice::advise(planned)
    }

    fn feed(&self) -> &dyn agent_feed_port::AgentFeed {
        self
    }

    /// The human's terminal run: no print mode, no stream, the context in
    /// the system prompt, and the prompt (when she gave one) as the
    /// conversation's opening. The command is given her terminal.
    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError> {
        let mut command = TurnCommand::new(program(request));
        command.args.push("--append-system-prompt-file".to_string());
        command.args.push(request.context_path.clone());
        push_mcp_config(&mut command.args, request);
        push_settings(&mut command.args, request);
        push_model_and_effort(&mut command.args, request)?;
        if let Some(native_id) = &request.resume {
            command.args.push("--resume".to_string());
            command.args.push(native_id.clone());
        }
        if !request.prompt.trim().is_empty() {
            command.args.push(request.prompt.clone());
        }
        command.env = environment(self, true, request)?;
        command.cwd = request.cwd.clone();
        Ok(command)
    }
}

/// The agent's permissions document, parsed; none, none.
fn document(request: &PrepareRequest) -> Result<Option<Json>, EngineError> {
    request
        .permissions
        .as_deref()
        .map(|text| {
            Json::parse(text).map_err(|ext_err_txt| EngineError::BadPermissions {
                engine: NAME.to_string(),
                ext_err_txt,
            })
        })
        .transpose()
}

/// The session home's user-scope `settings.json` (claude's config dir is the
/// session home): the user's own settings (`base`, owner ruling 169: her
/// attribution, model, env, plugins, hooks, statusline and the rest, her
/// acceptance of the bypass-permissions warning among them, which ruling 166
/// carried alone) with `permissions` replaced WHOLE by the agent's document
/// exactly as it was handed (owner rulings 135, 137: claude's own words,
/// never checked; the mode is its `defaultMode`, and no `--permission-mode`
/// is passed), and with no document, none of hers left either. Written whole
/// at every launch (T21), so an edit of hers reaches the next launch and the
/// session's own does not outlive it. ctxloom's hooks and statusline are not
/// here but in [`HOOKS_FILE`], the `--settings` file, which outranks user
/// scope. It is a file of its own, apart from the hooks (owner ruling 145):
/// claude refuses a settings file whole for one invalid value ("These
/// settings files did not load, so nothing in them is in effect, including
/// hooks and permission rules", probed on 2.1.322), so a bad value here (hers
/// or the agent's) disables this file alone and the hooks still load.
///
/// User scope is claude's lowest file scope: the project's own
/// `.claude/settings.json` (and `.local`) override a single value of it, and
/// the lists of every scope merge (claude's settings docs, "Settings
/// precedence", "Lists merge instead of overriding"). It is also the scope
/// whose `defaultMode` may be `auto` or `bypassPermissions` (those "don't take
/// effect from project or local settings"). A profile's `deny_tools` and
/// ctxloom's allowance of its own tools are laid into the document here
/// ([`laid`]).
fn user_settings(
    request: &PrepareRequest,
    base: Json,
    plugins: Vec<(&'static str, Json)>,
    callbacks: bool,
) -> Result<String, EngineError> {
    let mut doc = base;
    for (key, value) in plugins {
        doc.set(key, value);
    }
    match laid(request, callbacks)? {
        Some(permissions) => {
            doc.set("permissions", permissions);
        }
        None => {
            doc.remove("permissions");
        }
    }
    Ok(format!("{}\n", doc.pretty()))
}

/// The tools of ctxloom's own MCP server, as claude names them: allowed by
/// ctxloom itself (OD-4, owner 2026-11-13, amended 2026-11-14: a stated
/// exception to rulings 133-139's "verbatim"), so a session can call its
/// daemon whatever its agent's document says. The allowance is laid INTO the
/// agent's document, as `deny_tools` is, where the document lives (the
/// session home's `settings.json`, or the hooks file under `host`).
pub const OUR_TOOLS: &str = "mcp__ctxloom__*";

/// The agent's permissions document as the launch writes it: the selection's
/// `deny_tools` laid into its `deny`, and, where ctxloom's server is offered
/// (any launch with context; none without, OD-38), [`OUR_TOOLS`] into its
/// `allow`. None only for no document, no deny list and no server.
fn laid(request: &PrepareRequest, callbacks: bool) -> Result<Option<Json>, EngineError> {
    let surfaces = &request.surfaces.0;
    let permissions = with_deny(document(request)?, &surfaces.deny_tools);
    if surfaces.no_context || !callbacks {
        return Ok(permissions);
    }
    Ok(Some(with_ours(permissions)))
}

/// `permissions` (the agent's document, its deny list laid over it) with
/// [`OUR_TOOLS`] in its `allow` once, after the document's own.
fn with_ours(permissions: Option<Json>) -> Json {
    let mut permissions = match permissions {
        Some(doc @ Json::Object(_)) => doc,
        _ => Json::Object(Vec::new()),
    };
    let mut allow = match permissions.get("allow") {
        Some(Json::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let ours = Json::text(OUR_TOOLS);
    if !allow.contains(&ours) {
        allow.push(ours);
    }
    permissions.set("allow", Json::Array(allow));
    permissions
}

/// The agent's permissions document with the selection's `deny_tools` laid
/// over it (owner ruling 2026-11-12: they ride the launch): each tool in its
/// `deny` once, after the document's own; with no document, the deny list
/// alone; with neither, none.
pub(crate) fn with_deny(document: Option<Json>, deny: &[String]) -> Option<Json> {
    let deny: Vec<&String> = deny.iter().filter(|t| !t.is_empty()).collect();
    if deny.is_empty() {
        return document;
    }
    let mut permissions = match document {
        Some(doc @ Json::Object(_)) => doc,
        _ => Json::Object(Vec::new()),
    };
    let mut list = match permissions.get("deny") {
        Some(Json::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    for tool in deny {
        let tool = Json::text(tool.as_str());
        if !list.contains(&tool) {
            list.push(tool);
        }
    }
    permissions.set("deny", Json::Array(list));
    Some(permissions)
}

/// The servers the launch carries, as claude's MCP config (`--mcp-config`):
/// `{"mcpServers": {...}}`, and ctxloom's own (slice 3 step 3, T20):
/// `program`'s `mcp serve`, with no identity in the entry (the engine's
/// environment carries the session's name, `CTXLOOM_SESSION`). A carried
/// server named `ctxloom` is shadowed by it (OD-6; the plan names it). A
/// launch with no context (OD-38) lists no server at all, ctxloom's own
/// included.
fn mcp_config(
    surfaces: &surface_ports::Inputs,
    program: &str,
    interactive: bool,
    callbacks: bool,
) -> String {
    if surfaces.no_context {
        let doc = Json::object([("mcpServers", Json::Object(Vec::new()))]);
        return format!("{}\n", doc.pretty());
    }
    let mut servers = surfaces
        .mcp
        .iter()
        .filter(|server| server.name != surface_ports::CTXLOOM_SERVER)
        .map(|server| (server.name.clone(), crate::mcp_entry(server)))
        .collect::<Vec<_>>();
    if !callbacks {
        let doc = Json::object([("mcpServers", Json::Object(servers))]);
        return format!("{}\n", doc.pretty());
    }
    // One delivery owner per session: a terminal session's server posts its
    // wake; a hosted child's is constructed without the poster.
    let args = match interactive {
        true => surface_ports::ctxloom_server_args(),
        false => surface_ports::hosted_server_args(),
    };
    servers.push((
        surface_ports::CTXLOOM_SERVER.to_string(),
        Json::object([
            ("command", Json::text(program)),
            ("args", Json::strings(args)),
        ]),
    ));
    let doc = Json::object([("mcpServers", Json::Object(servers))]);
    format!("{}\n", doc.pretty())
}

/// The commands and skills the launch carries, as the files a project's
/// `.claude/commands/` and `.claude/skills/` hold: the session home's
/// `commands/` and `skills/` take them without the `.claude/`. A skill rides
/// whole, its sidecar-declared scripts executable (step 3).
fn items(surfaces: &surface_ports::Inputs) -> Vec<HomeFile> {
    let mut planned = surface_ports::Planned::default();
    crate::commands::plan(&surfaces.commands, &mut planned);
    crate::skills::plan(&surfaces.skills, &mut planned);
    planned
        .claims
        .into_iter()
        .filter_map(|claim| match claim {
            surface_ports::Claim::Whole {
                path,
                bytes,
                executable,
            } => Some(HomeFile {
                executable,
                rel: path,
                bytes,
            }),
            _ => None,
        })
        .collect()
}

/// What the session home's settings start from (owner ruling 169): the
/// user's own when they are a JSON object; none of hers, `{}`; one that is
/// not an object (or could not be read), `{}` and the file named as left out.
fn user_base(user: Option<&engine_ports::UserSettings>) -> (Json, Option<LeftOut>) {
    let Some(user) = user else {
        return (Json::Object(Vec::new()), None);
    };
    let parsed = user
        .bytes
        .as_deref()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|text| Json::parse(text).ok());
    match parsed {
        Some(doc @ Json::Object(_)) => (doc, None),
        _ => (
            Json::Object(Vec::new()),
            Some(LeftOut {
                engine: NAME.to_string(),
                path: user.path.clone(),
            }),
        ),
    }
}

/// ctxloom's hooks file, which the command names with `--settings`: the
/// hooks (the terminal's events or a child's turn's) and the statusline, and
/// in the session home no permissions. Under `session_home: host` the config
/// dir is the user's own `~/.claude`, whose `settings.json` ctxloom never
/// writes, so the agent's permissions, as the launch lays them ([`laid`]),
/// are this file's `permissions` there (the one key, so it never overwrites
/// the hooks), with the cost ruling 145 avoids in the session home: one
/// invalid value in them disables the hooks too.
fn hooks_settings(
    request: &PrepareRequest,
    program: &str,
    callbacks: bool,
) -> Result<String, EngineError> {
    let hooks = match callbacks {
        true => crate::hooks::home_settings(request.interactive, program),
        false => "{}".to_owned(),
    };
    let mut settings = Json::parse(&hooks).map_err(|ext_err_txt| EngineError::BadPermissions {
        engine: NAME.to_string(),
        ext_err_txt,
    })?;
    // What the run's selection carries rides here (owner ruling
    // 2026-11-12): the authored hooks and ctxloom's own callbacks beside the
    // capture events, and the statusline.
    let surfaces = &request.surfaces.0;
    let authored: std::collections::BTreeMap<String, Vec<surface_ports::Hook>>;
    let carried = match callbacks {
        true => &surfaces.hooks,
        false => {
            authored = surfaces
                .hooks
                .iter()
                .map(|(event, list)| {
                    let own = list.iter().filter(|h| !h.is_callback()).cloned().collect();
                    (event.clone(), own)
                })
                .collect();
            &authored
        }
    };
    let ops =
        crate::hooks::launch_ops(carried, program, request.interactive).map_err(|ext_err_txt| {
            EngineError::CannotCarry {
                engine: NAME.to_string(),
                ext_err_txt,
            }
        })?;
    for op in ops {
        crate::hooks::lay(&mut settings, op);
    }
    if surfaces.statusline && callbacks {
        settings.set("statusLine", crate::statusline_setting(program));
    }
    if request.session_home == SessionHome::Host {
        if let Some(permissions) = laid(request, callbacks)? {
            settings.set("permissions", permissions);
        }
    }
    Ok(format!("{}\n", settings.pretty()))
}

/// claude's state file with the onboarding marked done and `cwd` trusted
/// (owner ruling 113: the keys claude 2.1.322 reads; a release that changes
/// them shows its onboarding again, visible and harmless), merged into what
/// the home holds (`existing`; none, a fresh file). A file that is not a JSON
/// object is claude's to deal with: none, the file is left as it is.
fn seeded_state(existing: Option<&[u8]>, cwd: Option<&str>) -> Option<Vec<u8>> {
    let mut state = match existing {
        None => Json::Object(Vec::new()),
        Some(bytes) => match std::str::from_utf8(bytes).ok().map(Json::parse) {
            Some(Ok(doc @ Json::Object(_))) => doc,
            _ => return None,
        },
    };
    state.set("hasCompletedOnboarding", Json::Bool(true));
    if let Some(dir) = cwd {
        let project = object_at(object_at(&mut state, "projects"), dir);
        project.set("hasTrustDialogAccepted", Json::Bool(true));
    }
    Some(format!("{}\n", state.pretty()).into_bytes())
}

/// The object member `key` of `parent` (an object), made an empty object
/// when it is missing or is not one.
fn object_at<'a>(parent: &'a mut Json, key: &str) -> &'a mut Json {
    if !matches!(parent.get(key), Some(Json::Object(_))) {
        parent.set(key, Json::Object(Vec::new()));
    }
    // Present and an object: set just above when it was not.
    parent.get_mut(key).expect("the member was just set")
}

/// `--settings <session home>/ctxloom-hooks.json`. claude reads one
/// `--settings` file (the last wins) and adds its hooks to the config
/// directory's own, so the ctxloom-owned file `prepare` wrote in the session
/// dir serves both home modes and both kinds of run; nothing is written into
/// the user's own directory. (In a container this path must be the in-container one: a
/// follow-up.)
pub(crate) fn push_settings(args: &mut Vec<String>, request: &TurnRequest) {
    args.push("--settings".to_string());
    args.push(format!("{}/{HOOKS_FILE}", request.home));
}

/// `--mcp-config <session home>/ctxloom-mcp.json`: the servers the launch
/// carries (`source: dynamic`, connected, probed on 2.1.322; one named as a
/// project `.mcp.json` server replaces it). It takes many files, so it is
/// always followed by another option, never by the prompt.
pub(crate) fn push_mcp_config(args: &mut Vec<String>, request: &TurnRequest) {
    args.push("--mcp-config".to_string());
    args.push(format!("{}/{MCP_CONFIG_FILE}", request.home));
}

/// `--permission-prompt-tool mcp__ctxloom__approval_prompt`: an ask of the
/// engine's permissions is put to ctxloom's [`APPROVAL_PROMPT_TOOL`], which
/// waits on the user's answer (a child's and a one-shot's; probe P0).
pub(crate) fn push_approval_prompt(args: &mut Vec<String>) {
    args.push("--permission-prompt-tool".to_string());
    args.push(APPROVAL_PROMPT_TOOL.to_string());
}

/// The effort levels `claude --effort` takes (`claude --help`, 2.1.321).
pub const EFFORT_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// `--model <model>` and `--effort <level>` when the agent names them; none
/// named is no flag (the engine's own default). A level claude does not take
/// is refused here, before it is launched.
pub(crate) fn push_model_and_effort(
    args: &mut Vec<String>,
    request: &TurnRequest,
) -> Result<(), EngineError> {
    if !request.model.is_empty() {
        args.push("--model".to_string());
        args.push(request.model.clone());
    }
    if !request.effort.is_empty() {
        if !EFFORT_LEVELS.contains(&request.effort.as_str()) {
            return Err(EngineError::UnknownEffort {
                engine: NAME.to_string(),
                level: request.effort.clone(),
                known: EFFORT_LEVELS.join(", "),
            });
        }
        args.push("--effort".to_string());
        args.push(request.effort.clone());
    }
    Ok(())
}

/// The program: the engine block's `command`, else `claude` on the `PATH`.
pub(crate) fn program(request: &TurnRequest) -> &str {
    match request.settings.command.as_str() {
        "" => PROGRAM,
        configured => configured,
    }
}

/// The variable that is the primary's alone: never a child's.
const PRIMARY_ONLY: &str = "ANTHROPIC_AUTH_TOKEN";

/// Whether the caller's variable `name` may be handed to this command.
fn grantable(name: &str, interactive: bool) -> bool {
    interactive || name != PRIMARY_ONLY
}

/// Whether the caller's variable `name` passes to a command: grantable, and
/// on `curated` or the credential's variables. The engine block's `env`
/// entries are not here: they are templates the launch applies over the
/// command, which is where a pass-through, a rename and a literal alike are set.
fn passes(name: &str, interactive: bool, curated: &[&str], credential: &[String]) -> bool {
    grantable(name, interactive)
        && (curated.contains(&name) || credential.iter().any(|n| n == name))
}

/// The command's whole environment: `caller`'s variables on the curated
/// allowlist, on the engine block's `env` and on the configured credential
/// source: a bounded, enumerable set (the container runtime reads it), never
/// the whole environment, and
/// `CLAUDE_CONFIG_DIR` set to the session's home, or to the user's own
/// directory when the engine block says `session_home: host`, and `HOME` the
/// caller's own (the resolved home under `host`). A
/// child is never given the primary's token.
pub(crate) fn environment(
    engine: &Claude,
    interactive: bool,
    request: &TurnRequest,
) -> Result<BTreeMap<String, String>, EngineError> {
    let settings = &request.settings;
    let policy = settings.credentials(engine.credentials());
    let credential = if interactive {
        &policy.primary_env
    } else {
        &policy.child_env
    };
    let curated = if interactive {
        INTERACTIVE_ENV_ALLOWLIST
    } else {
        ENV_ALLOWLIST
    };
    let passes = |name: &str| passes(name, interactive, curated, credential);
    let mut env: BTreeMap<String, String> = request
        .env
        .iter()
        .filter(|(name, _)| passes(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    // HOME is the caller's own (owner ruling 2026-12-08): claude's state is
    // isolated by CLAUDE_CONFIG_DIR alone, so nothing else of the engine's is
    // relocated, and on Windows the profile variables pass on as they are
    // (the allowlist holds them). Under `session_home: host` her home is the
    // one the composition root resolved, and claude's directory is her own.
    let (home, config_dir) = match settings.session_home {
        SessionHome::Session => (
            request
                .env
                .get("HOME")
                .filter(|home| !home.is_empty())
                .cloned(),
            request.home.clone(),
        ),
        SessionHome::Host => {
            let home = request
                .user_home
                .as_ref()
                .filter(|home| !home.is_empty())
                .ok_or_else(|| EngineError::NoHostHome {
                    engine: NAME.to_string(),
                })?;
            (Some(home.clone()), format!("{home}/{}", LOGIN_DIR))
        }
    };
    if let Some(home) = home {
        env.insert("HOME".to_string(), home);
    }
    env.insert("CLAUDE_CONFIG_DIR".to_string(), config_dir);
    // Her plugins, in place and read-only: the program's own seed, so a worker has them without installing anything.
    if let Some(plugins) = &engine.person_plugins {
        env.insert(
            PLUGIN_SEED_VARIABLE.to_string(),
            plugins.plugins_dir.clone(),
        );
    }
    // A child's asks wait on ctxloom's approval prompt tool (step 8): one
    // that may wait past claude's own MCP call limit is given a limit past
    // it (Q12). Set here, so it is owned: no env entry replaces it (ruling
    // 78b). The terminal session asks at its own terminal, and is given none.
    if !interactive {
        if let Some(limit) = mcp_tool_timeout(settings.approval_timeout) {
            env.insert(MCP_TOOL_TIMEOUT.to_string(), limit);
        }
        if let Some(limit) = mcp_tool_idle_timeout(settings.approval_timeout) {
            env.insert(MCP_TOOL_IDLE_TIMEOUT.to_string(), limit);
        }
    }
    Ok(env)
}

#[cfg(test)]
#[path = "drive.test.rs"]
mod tests;
