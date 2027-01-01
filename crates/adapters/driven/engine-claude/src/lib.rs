//! Claude Code's two halves. The drive half (`drive`, step 1b-i) is a child
//! agent's turn-as-command: what one `claude -p` turn is handed and how its
//! stream is read; and (`child`, `conversation`, D15) a long-lived child, one
//! streaming `claude -p` process for many turns, behind `engine_ports::ChildEngine`. The surface half (S9; Go's `internal/engines/claude`
//! `definition.go`, `surfaces.go`, `commandfiles.go`, `hookcodec.go`) is
//! below.
//!
//! At a directory's root claude reads `CLAUDE.md` (context), `.mcp.json`
//! (MCP servers), `.claude/settings.json` (settings and hooks),
//! `.claude/commands/` and `.claude/skills/`. This crate says what ctxloom
//! puts in each as claims; it touches no file.
//!
//! plan supersedes Go (8.4): ctxloom registers no MCP server of its own at
//! rest (its entry is the companion's dynamic declaration, injected into a
//! session), so `.mcp.json` carries only the servers the profiles' bundles
//! ship, and no file is conjured for none.

mod advice;
mod carry;
mod child;
mod codec;
mod commands;
mod conversation;
mod conversations;
mod drive;
mod held;
mod hooks;
mod messaging;
mod model;
mod plugins;
mod program;
mod projects;
mod prompts;
mod question;
mod relocate;
mod running;
mod skills;
mod stream;
mod terminal;
mod turn_words;

use surface_ports::{
    Claim, EngineSurfaces, HookCodec, Inputs, Json, JsonOp, Kind, McpServer, Planned, SurfaceError,
    SurfaceStore, Wiring,
};

#[cfg(any(test, feature = "test-support"))]
pub use advice::diagnostic_samples;
pub use advice::{ClaudeNotice, EN_US};
pub use child::transcripts_of;
pub use codec::Codec;
pub use drive::{
    mcp_tool_idle_timeout, mcp_tool_timeout, APPROVAL_PROMPT_TOOL, CHILD_CREDENTIAL_ENV,
    CONTEXT_PROMPT_FILE, COPY_IN_ALLOWLIST, ENV_ALLOWLIST, HOOKS_FILE, INTERACTIVE_ENV_ALLOWLIST,
    MCP_CONFIG_FILE, MCP_TOOL_IDLE_TIMEOUT, MCP_TOOL_TIMEOUT, MCP_TOOL_TIMEOUT_FLOOR,
    MCP_TOOL_TIMEOUT_MARGIN,
};
pub use engine_ports::TurnWord;
pub use held::{
    conversation_holds, go_on_variables, guidance_held, last_turn_open, system_prompt_of,
    transcript_file, MAX_ANSWER, MAX_LINE, RESUME_CUT_TURN, RETRY_WATCHDOG,
};
pub use messaging::{TerminalWake, SOCKET_VARIABLE, TOKEN_VARIABLE};
pub use program::ClaudeCode;
pub use prompts::{mode, prompts_off, ASKING_MODES, NO_PROMPT_MODES, UNSUPPORTED_MODES};
pub use question::question_args;
pub use relocate::{
    relocated_folder, relocated_state, transcripts_folder, Relocation, RELOCATED_FILES,
    TRANSCRIPTS_DIR,
};
pub use running::{Processes, PROCESS_FILES};
pub use terminal::{context_lost, guidance_hook, hook_answer_with, terminal_observation};
pub use turn_words::{child_word, interrupt_line, message_line, terminal_word};

/// The engine's name.
pub const NAME: &str = "claude-code";
/// The layer of an image that installs claude-code on a base: pinned by the checksum of the file that is fetched.
pub const CONTAINERFILE: &str = include_str!("../assets/claude-code.Containerfile");
/// The context file claude reads.
pub const CONTEXT_FILE: &str = "CLAUDE.md";
/// The MCP registry claude reads.
pub const MCP_FILE: &str = ".mcp.json";
/// The settings file claude reads, hooks included.
pub const SETTINGS_FILE: &str = ".claude/settings.json";
/// The statusline command ctxloom installs for the binary `program` (its
/// file name, owner ruling 163): bare, so it resolves on `PATH` wherever the
/// file is read.
pub fn statusline(program: &str) -> String {
    format!("{program} hook {NAME} execute statusline")
}

/// How often claude re-runs the statusline while its TUI is idle (seconds).
///
/// Claude Code's docs (https://code.claude.com/docs/en/statusline) say the
/// command runs on events only (a new assistant message, `/compact`, a
/// permission-mode change, ...) and that "the event-driven triggers can go
/// quiet when the main session is idle ... To keep time-based or
/// externally-sourced segments current during idle periods, set
/// `refreshInterval` to also re-run the command on a fixed timer"
/// ("The minimum is `1`."). The waiting-asks count is externally sourced, so
/// without a timer an ask that arrives while the human waits shows late or
/// never. Each run asks the daemon (`ListApprovals`, 2 s timeout) once per
/// open session: 5 s keeps runs from overlapping their own calls and is well
/// inside an ask's deadline.
pub const STATUSLINE_REFRESH_SECONDS: u32 = 5;

/// The `statusLine` settings object ctxloom installs for the binary
/// `program`: the command and its idle refresh. Both settings writers use it.
pub fn statusline_setting(program: &str) -> Json {
    Json::object([
        ("type", Json::text("command")),
        ("command", Json::text(statusline(program))),
        (
            "refreshInterval",
            Json::Number(STATUSLINE_REFRESH_SECONDS.to_string()),
        ),
    ])
}

/// The person's own plugins of Claude Code, which every worker's home is given (AGENT-PLUGIN-001): where her installed plugins and
/// marketplaces are, and her own settings file, of which only `enabledPlugins` and `extraKnownMarketplaces` are ever read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonPlugins {
    /// Her plugins folder (`<her config dir>/plugins`), which the program reads in place and never writes (its own seed).
    pub plugins_dir: String,
    /// Her `settings.json`, as found; none, there is none. Its other keys (hooks, environment) are not read.
    pub settings: Option<Vec<u8>>,
}

/// Claude Code.
pub struct Claude {
    codec: Codec,
    /// The program every callback ctxloom installs runs: the running binary's
    /// file name (owner ruling 163), told by the composition root.
    program: String,
    /// The user's own claude `settings.json`, as the composition root found
    /// it: the session home's settings start from it (owner ruling 169).
    user_settings: Option<engine_ports::UserSettings>,
    /// A prompt that a hook of the agent blocked is the end of its turn, as a refusal that says why (measured, Claude Code, Haiku: a
    /// `result` that is no error, with no echo before it). Off: such a `result` ends nothing, as today's program has it.
    refuses_blocked_prompts: bool,
    /// Her plugins, when every home is to have them.
    person_plugins: Option<PersonPlugins>,
    /// ctxloom's own callbacks, its server and its allowance of that server's tools are written into the home. Off for an agent in a
    /// container, where ctxloom's program is not: the author's hooks and servers are written all the same.
    callbacks: bool,
}

impl Default for Claude {
    fn default() -> Claude {
        Claude {
            codec: Codec,
            program: surface_ports::CALLBACK_PROGRAM.to_string(),
            user_settings: None,
            refuses_blocked_prompts: false,
            person_plugins: None,
            callbacks: true,
        }
    }
}

impl Claude {
    /// Claude, its callbacks calling [`surface_ports::CALLBACK_PROGRAM`].
    pub fn new() -> Claude {
        Claude::default()
    }

    /// Claude, its callbacks calling `program`: the running binary's file
    /// name, as the composition root resolved it.
    pub fn calling(program: &str) -> Claude {
        Claude {
            program: program.to_string(),
            ..Claude::default()
        }
    }

    /// Claude, whose homes name none of ctxloom's own program: no callback (the capture events, the statusline), no server of its own and
    /// no allowance of its tools. What an author's hook or server says stays.
    pub fn without_callbacks(self) -> Claude {
        Claude {
            callbacks: false,
            ..self
        }
    }

    /// Claude, whose child ends the turn of a message that a hook blocked, as failed, with what the hook said: a child is not left
    /// working for ever on a message that was never taken.
    pub fn refusing_blocked_prompts(self) -> Claude {
        Claude {
            refuses_blocked_prompts: true,
            ..self
        }
    }

    /// Claude, whose every home has the plugins that the person set up for herself: her plugins folder is the program's seed (read in
    /// place, never written), her `enabledPlugins` and `extraKnownMarketplaces` are laid into the home's settings, and what is answered
    /// about a plugin in a home is kept at the next launch. Her other settings stay hers.
    pub fn with_person_plugins(self, plugins: PersonPlugins) -> Claude {
        Claude {
            person_plugins: Some(plugins),
            ..self
        }
    }

    /// Claude, told the user's own claude `settings.json` (from claude's
    /// config dir as claude finds it; none, there is none): a session home's
    /// user-scope settings are hers with ctxloom's values laid over them
    /// (owner ruling 169).
    pub fn over_user_settings(self, user: Option<engine_ports::UserSettings>) -> Claude {
        Claude {
            user_settings: user,
            ..self
        }
    }
}

impl EngineSurfaces for Claude {
    fn name(&self) -> &str {
        NAME
    }

    fn carries(&self, _kind: Kind) -> bool {
        true
    }

    fn context_rides_launch(&self) -> bool {
        true
    }

    /// Everything rides claude's launch (owner ruling 2026-11-12): the
    /// hooks, statusline, deny list, servers, commands and skills of the run
    /// agent's selection, in its session home, in every directory.
    fn rides_launch(&self, _kind: Kind) -> bool {
        true
    }

    fn plan(&self, kind: Kind, inputs: &Inputs) -> Result<Planned, SurfaceError> {
        let mut planned = Planned::default();
        match kind {
            Kind::Context => planned.claims.push(Claim::Section {
                path: inputs
                    .context_file
                    .clone()
                    .unwrap_or_else(|| CONTEXT_FILE.to_string()),
                text: inputs.context.clone(),
            }),
            Kind::Mcp => {
                let ops: Vec<JsonOp> = inputs
                    .mcp
                    .iter()
                    .map(|server| JsonOp::Set {
                        path: vec!["mcpServers".to_string(), server.name.clone()],
                        value: mcp_entry(server),
                    })
                    .collect();
                if !ops.is_empty() {
                    planned.claims.push(Claim::Json {
                        path: MCP_FILE.to_string(),
                        ops,
                    });
                }
            }
            Kind::Settings => {
                let mut ops = Vec::new();
                if inputs.statusline {
                    ops.push(JsonOp::SetCommand {
                        path: vec!["statusLine".to_string()],
                        value: statusline_setting(&self.program),
                    });
                }
                let mut seen: Vec<&str> = Vec::new();
                for tool in inputs.deny_tools.iter().filter(|t| !t.is_empty()) {
                    if !seen.contains(&tool.as_str()) {
                        seen.push(tool);
                        ops.push(JsonOp::Push {
                            path: vec!["permissions".to_string(), "deny".to_string()],
                            value: Json::text(tool.as_str()),
                        });
                    }
                }
                if !ops.is_empty() {
                    planned.claims.push(Claim::Json {
                        path: SETTINGS_FILE.to_string(),
                        ops,
                    });
                }
            }
            Kind::Hooks => {
                let ops = hooks::ops(&inputs.hooks, &self.program)?;
                if !ops.is_empty() {
                    planned.claims.push(Claim::Json {
                        path: SETTINGS_FILE.to_string(),
                        ops,
                    });
                }
            }
            Kind::Commands => commands::plan(&inputs.commands, &mut planned),
            Kind::Skills => skills::plan(&inputs.skills, &mut planned),
        }
        Ok(planned)
    }

    fn wiring(&self, store: &dyn SurfaceStore, target: &str) -> Result<Wiring, SurfaceError> {
        let settings = store.read(target, SETTINGS_FILE)?;
        let doc = settings
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|t| Json::parse(t).ok());
        let mcp = store
            .read(target, MCP_FILE)?
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|t| Json::parse(t).ok());
        Ok(Wiring {
            settings_exists: settings.is_some(),
            hooks_present: doc
                .as_ref()
                .is_some_and(|doc| hooks::has_callback(doc, &self.program)),
            statusline: doc
                .as_ref()
                .and_then(|d| d.get("statusLine"))
                .and_then(|s| s.get("command"))
                .and_then(Json::as_str)
                == Some(statusline(&self.program).as_str()),
            mcp_present: mcp
                .as_ref()
                .and_then(|d| d.get("mcpServers"))
                .is_some_and(|servers| servers.get("ctxloom").is_some()),
        })
    }

    fn codec(&self) -> &dyn HookCodec {
        &self.codec
    }
}

/// One server as `.mcp.json` spells it: a command to spawn, or a URL to
/// reach.
pub(crate) fn mcp_entry(server: &McpServer) -> Json {
    let spelled = |text: &str| engine_ports::native_references(text, OPENER, &native_variable);
    let map = |m: &std::collections::BTreeMap<String, String>| {
        Json::Object(
            m.iter()
                .map(|(k, v)| (k.clone(), Json::text(spelled(v))))
                .collect(),
        )
    };
    if !server.url.is_empty() {
        let mut members = vec![
            ("type", Json::text("http")),
            ("url", Json::text(spelled(&server.url))),
        ];
        if !server.headers.is_empty() {
            members.push(("headers", map(&server.headers)));
        }
        return Json::object(members);
    }
    let mut members = vec![("command", Json::text(server.command.as_str()))];
    if !server.args.is_empty() {
        let args: Vec<String> = server.args.iter().map(|arg| spelled(arg)).collect();
        members.push(("args", Json::strings(&args)));
    }
    if !server.env.is_empty() {
        members.push(("env", map(&server.env)));
    }
    Json::object(members)
}

/// Where claude's own expansion begins: text in a server's value that holds it is expanded by
/// claude whatever ctxloom meant.
const OPENER: &str = "${";

/// How claude spells a read of the caller's variable in a server's `command`'s
/// args, `env`, `url` and `headers` (its MCP config expands `${VAR}` and
/// `${VAR:-default}` itself when it starts the server). It has no way to
/// write a default that holds a `}` (the expansion ends at the first one) or a
/// second `:-` (it keeps the text before it): such a reference is left as
/// written.
pub(crate) fn native_variable(name: &str, default: Option<&str>) -> Option<String> {
    match default {
        None => Some(format!("${{{name}}}")),
        Some(default) if default.contains('}') || default.contains(":-") => None,
        Some(default) => Some(format!("${{{name}:-{default}}}")),
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
