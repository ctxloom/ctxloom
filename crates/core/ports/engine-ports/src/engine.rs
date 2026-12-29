//! The engine port: what an agent engine contributes to running a child.
//!
//! Pure. An engine says what to put in a session home ([`Engine::prepare`]),
//! the command of ONE turn ([`Engine::drive_turn`]) and what a finished
//! turn's output means ([`Engine::finish_turn`]); a driven adapter
//! (`engine-claude`, `engine-mock`) implements it, `host-launcher` runs the
//! command, and nothing here touches a file or a process.
//!
//! A turn is one command and a later turn a new one that resumes the engine's
//! own session (`TurnRequest::resume`); there is no engine process between
//! turns.
//! `drive_interactive` is the human's terminal run: its command is given her
//! terminal ([`crate::RunnerLauncher::launch_terminal`]).

use std::collections::BTreeMap;
use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

use crate::launcher::{TurnCommand, TurnOutput};
use agent_feed_port::{AgentFeed, NoFeed};

/// The variable that names ctxloom's home (the directory ctxloom keeps
/// `.ctxloom` under) in an engine's environment (the terminal session's and a
/// one-shot child's). The engine's own
/// children, hook processes among them, run without `HOME`, so they find
/// ctxloom's home through this one explicit variable.
pub const DATA_DIR_VARIABLE: &str = "CTXLOOM_DATA_DIR";

/// The variable that names the live project's root in an engine's
/// environment (the terminal session's and a one-shot child's), set by the
/// launch to the project the run is of. An engine placed in a checkout of
/// its own works outside the project, so its hook processes, and the
/// agent's own `ctxloom` calls, find the project through this one variable
/// rather than from their working directory (the checkout holds the
/// project's tracked `.ctxloom`, never its id, sessions or cache).
pub const ROOT_VARIABLE: &str = "CTXLOOM_ROOT";

/// The test-support variable naming a test's LIFELINE: a lock file the test
/// process holds for its life (the harness's `tests::lifeline`). A daemon
/// given it that can take that lock has outlived its test (one killed by
/// nextest's timeout drops nothing, so nothing else stops it): it ends what
/// it hosts and exits. A test-support build alone reads it; a plain build
/// ignores it. It is in the engines' allowlists because a hook an engine runs
/// after the daemon that hosted it is gone starts a daemon of its own, which
/// only the lifeline of the test that began it ends.
pub const LIFELINE_VARIABLE: &str = "CTXLOOM_TEST_LIFELINE";

/// A file to write under a session home.
#[derive(Clone, PartialEq, Eq)]
pub struct HomeFile {
    /// Slash-separated, relative to the home.
    pub rel: String,
    pub bytes: Vec<u8>,
    /// Whether it is written executable: a skill's file its sidecar declares
    /// (`skills/<n>/.meta.yaml`'s `executable:`, the ONLY word on a file's
    /// executability), so a script a skill ships runs where the launch put
    /// it, as an install writes it.
    pub executable: bool,
}

impl fmt::Debug for HomeFile {
    /// The path and the size alone: a home file can carry the user's own
    /// engine settings, whose `env` may hold a secret (owner ruling 169).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HomeFile")
            .field("rel", &self.rel)
            .field("bytes", &format!("<{} bytes>", self.bytes.len()))
            .field("executable", &self.executable)
            .finish()
    }
}

/// The user's own engine settings file, as the composition root found it
/// (owner ruling 169): where it is, and its bytes when it read; none, a file
/// that is there and could not be read. A file that is not there is no
/// `UserSettings` at all. Its `Debug` names the path alone: the file's `env`
/// may hold a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct UserSettings {
    pub path: String,
    pub bytes: Option<Vec<u8>>,
}

impl fmt::Debug for UserSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = match &self.bytes {
            Some(bytes) => format!("<{} bytes>", bytes.len()),
            None => "<unread>".to_string(),
        };
        f.debug_struct("UserSettings")
            .field("path", &self.path)
            .field("bytes", &bytes)
            .finish()
    }
}

/// A user's settings file a prepare left out of the session home because it
/// is not a JSON object (or could not be read): by the engine and the file's
/// path, never its content (owner ruling 169). The run says it as a notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub engine: String,
    pub path: String,
}

/// What a launch carries for its engine besides the context (owner ruling
/// 2026-11-12: everything rides the launch, from the run agent's selection,
/// in every directory): ctxloom's own callbacks and the authored hooks, the
/// statusline, `deny_tools`, the MCP servers, the commands and the skills,
/// in the engines' surface terms (`surface_ports::Inputs`; its context is
/// empty). Its `Debug` names what it carries and withholds every value: a
/// server's environment and headers may hold a credential.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LaunchSurfaces(pub surface_ports::Inputs);

impl fmt::Debug for LaunchSurfaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inputs = &self.0;
        let names = |items: Vec<&str>| items.join(",");
        f.debug_struct("LaunchSurfaces")
            .field(
                "hooks",
                &inputs
                    .hooks
                    .iter()
                    .map(|(event, hooks)| format!("{event}:{}", hooks.len()))
                    .collect::<Vec<_>>(),
            )
            .field("statusline", &inputs.statusline)
            .field("deny_tools", &inputs.deny_tools)
            .field(
                "mcp",
                &names(inputs.mcp.iter().map(|m| m.name.as_str()).collect()),
            )
            .field(
                "commands",
                &names(inputs.commands.iter().map(|c| c.name.as_str()).collect()),
            )
            .field(
                "skills",
                &names(inputs.skills.iter().map(|s| s.name.as_str()).collect()),
            )
            .finish()
    }
}

/// What [`Engine::prepare`] is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrepareRequest {
    /// The session home's absolute path.
    pub home: String,
    /// The assembled context the engine is handed.
    pub context: String,
    /// The names found in the user's own engine configuration directory: the
    /// only ones an engine may copy in are those on its allowlist.
    pub offered: Vec<String>,
    /// The home is the human's terminal session's, not a child's turn: the
    /// engine installs its hooks in it.
    pub interactive: bool,
    /// The directory the engine runs in (the project's), which an engine may
    /// mark trusted in its own state (owner ruling 113); none, none is.
    pub cwd: Option<String>,
    /// What the home holds now of the files [`Engine::merges`] names, by
    /// their path relative to it; a file not there is absent. The engine
    /// merges into these instead of replacing them.
    pub existing: BTreeMap<String, Vec<u8>>,
    /// The agent's permissions document for this engine, JSON text in the
    /// order it was written (owner rulings 135, 137: the engine's own
    /// document, copied verbatim and never checked by ctxloom); none, no
    /// document, and the engine writes none. The engine puts it where it
    /// reads its permissions (claude: the `permissions` of its config dir's
    /// user settings, a file apart from its hooks, owner ruling 145; opencode:
    /// the `permission` of its config), and never over a key of its own.
    pub permissions: Option<String>,
    /// Whose engine configuration directory the run gets (`session_home`):
    /// under `host` it is the user's own, which an engine never writes.
    pub session_home: crate::settings::SessionHome,
    /// What the launch carries besides the context: the engine puts each
    /// where it reads it for this run (claude: its hooks file, its
    /// settings, its MCP config, its commands and skills).
    pub surfaces: LaunchSurfaces,
}

/// What [`Engine::prepare`] answers: the session home's surfaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    /// Files to write under the home.
    pub files: Vec<HomeFile>,
    /// Names to copy from the user's engine configuration into the home: the
    /// allowlist met with what was offered.
    pub copy_in: Vec<String>,
    /// Files to write under the home only when it has none there yet: a seed
    /// of the user's own state, written once (the launcher's, as the
    /// `.gitconfig`'s); one already there, which the engine of an earlier run
    /// may have rewritten, is left as it is.
    pub seeds: Vec<HomeFile>,
    /// The context file's absolute path.
    pub context_path: String,
    /// The user's own settings the engine would have started the home's
    /// settings from and left out (owner ruling 169): the run says each.
    pub left_out: Vec<LeftOut>,
    /// Files the launch carries that the engine reads only from the
    /// directory it works in (claude's commands and skills under
    /// `session_home: host`, owner ruling 2026-11-12, Q3), relative to it:
    /// written into a checkout of the session's own alone (hidden from git
    /// by [`Engine::workspace_patterns`]) and taken out at its release;
    /// never into the live project.
    pub workspace_files: Vec<HomeFile>,
}

/// One turn to drive.
#[derive(Clone, PartialEq, Eq)]
pub struct TurnRequest {
    pub prompt: String,
    /// The session home's absolute path.
    pub home: String,
    /// The context file [`Engine::prepare`] named.
    pub context_path: String,
    /// The engine's own session id from an earlier turn: this turn resumes it.
    pub resume: Option<String>,
    /// The caller's environment: the engine passes on only what it allows.
    pub env: BTreeMap<String, String>,
    /// The user's own home, as the composition root resolved it once (the
    /// platform's home variable: `HOME`, `USERPROFILE` on Windows); none
    /// when unset. What `session_home: host` gives the engine.
    pub user_home: Option<String>,
    pub cwd: Option<String>,
    /// The model to run; empty names none, and the engine passes no flag.
    pub model: String,
    /// The effort level to run at; empty names none, and the engine passes no
    /// flag.
    pub effort: String,
    /// How the config says the engine is run (program, home, credential
    /// source, environment passthrough).
    pub settings: crate::settings::EngineSettings,
    /// ctxloom's MCP server rides the launch, so its approval prompt
    /// (`approval_prompt`) can answer the engine's permission asks (step 8,
    /// D7). A launch with no context carries no server at all (OD-38), and
    /// so no prompt: an engine names none it would not find.
    pub approval_prompt: bool,
}

impl fmt::Debug for TurnRequest {
    /// The environment's names alone: a request is logged, no value of it is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TurnRequest")
            .field("prompt", &self.prompt)
            .field("home", &self.home)
            .field("context_path", &self.context_path)
            .field("resume", &self.resume)
            .field("env", &crate::hook::RedactedEnv(&self.env))
            .field("user_home", &self.user_home)
            .field("cwd", &self.cwd)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("settings", &self.settings)
            .field("approval_prompt", &self.approval_prompt)
            .finish()
    }
}

/// Why a turn failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureClass {
    RateLimited,
    CredentialRefused,
    EngineError,
    Interrupted,
}

impl FailureClass {
    /// The class's name, as the plan spells it.
    pub fn name(self) -> &'static str {
        match self {
            FailureClass::RateLimited => "rate_limited",
            FailureClass::CredentialRefused => "credential_refused",
            FailureClass::EngineError => "engine_error",
            FailureClass::Interrupted => "interrupted",
        }
    }
}

/// What a finished turn meant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnOutcome {
    Answered {
        answer: String,
        /// The engine's own session id, if its output named one.
        native_id: Option<String>,
    },
    Failed {
        class: FailureClass,
        detail: String,
        native_id: Option<String>,
    },
    /// The turn ended because it was asked to stop (a child's interrupt or
    /// urgent): claude's `aborted_*`, opencode's `cancelled`. Not a failure
    /// of the engine; whether anyone asked is the run's record to judge.
    /// `output` is what the engine said while the turn was cut, in full.
    /// With `exited`, the engine's process ended before it answered the stop:
    /// `output` is then its exit's words.
    Cut {
        native_id: Option<String>,
        output: String,
        exited: bool,
    },
}

/// How an engine is handed a credential (owner ruling 2026-11-08, item 8).
/// What the engine does not authenticate with is left empty, which is the
/// default: an engine that needs none (the mock) asks for none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Credentials {
    /// The environment variables any one of which authenticates a CHILD
    /// agent's run. A child is given nothing else: no shared file.
    pub child_env: &'static [&'static str],
    /// The environment variables any one of which authenticates the human's
    /// PRIMARY session; with one set, it shares no login file.
    pub primary_env: &'static [&'static str],
    /// The user's own directory for this engine, relative to their home
    /// (claude: `.claude`; opencode: `.local/share/opencode`, its data
    /// directory), where its login file is.
    pub user_dir: &'static str,
    /// A variable that, set to an absolute path, moves the user's directory
    /// to `<its value>/<the second name>` (opencode: `XDG_DATA_HOME`,
    /// `opencode`); none, or unset, is [`Credentials::user_dir`].
    pub user_dir_variable: Option<(&'static str, &'static str)>,
    /// The name of the login file, in the user's directory and in the session
    /// home's [`Credentials::home_dir`] alike, that the primary may share by a
    /// link. Never read.
    pub login_file: Option<&'static str>,
    /// Where under the session home the engine looks for its login file:
    /// empty is the home itself (claude's config dir), opencode's is its
    /// relocated data directory (`xdg/data/opencode`).
    pub home_dir: &'static str,
    /// What the human is told to do when her primary session is handed no
    /// login (none there, a platform that cannot link, a link that failed):
    /// the engine's own way to sign in, in its own words.
    pub sign_in: &'static str,
    /// The engine runs without any login (opencode's free models): a login
    /// missing from its default place is nothing to say.
    pub login_optional: bool,
    /// The operating systems (`std::env::consts::OS` names) where the login
    /// is never shared by a link, and the human is told how to sign in
    /// instead (owner ruling 80: claude's macOS keychain item, a Windows
    /// symlink's privilege).
    pub no_link_on: &'static [&'static str],
    /// The operating systems where a link that cannot be made is replaced by
    /// a COPY of the login (owner ruling 80: opencode on Windows). The cost:
    /// a token the session refreshes is written to the copy, and the
    /// rotation can sign the human's own login out.
    pub copy_on: &'static [&'static str],
}

impl Credentials {
    /// An engine that is handed no credential: what [`Default`] gives, as a
    /// constant, for the struct update of another constant.
    pub const NONE: Credentials = Credentials {
        child_env: &[],
        primary_env: &[],
        user_dir: "",
        user_dir_variable: None,
        login_file: None,
        home_dir: "",
        sign_in: "",
        login_optional: false,
        no_link_on: &[],
        copy_on: &[],
    };

    /// The environment variables the engine's auth setting governs: every one that
    /// authenticates a child or the primary, whichever the setting leaves in force.
    pub fn governed_env(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = self.child_env.to_vec();
        for name in self.primary_env {
            if !names.contains(name) {
                names.push(name);
            }
        }
        names
    }
}

/// What the plan resolved for a run on an engine, which the engine may
/// advise on ([`Engine::advise`]): the agent (empty with none), the model and
/// the effort (empty: none set) and the permissions document (JSON text as
/// written; none, no document). At the launch of the human's terminal
/// session the run asks again, of how it is signed in: the OS it runs on
/// (`std::env::consts::OS`, as the composition root gives it; empty at the
/// plan, which knows none), that it is the terminal session, and whether one
/// of the engine's primary credential variables is set (by name: no value
/// is ever here).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Planned {
    pub agent: String,
    pub model: String,
    pub effort: String,
    pub permissions: Option<String>,
    pub os: String,
    pub interactive: bool,
    pub credential_set: bool,
    /// The program the engine's block configures to run (`command`; empty:
    /// the engine's own default), so an advice about the binary judges the
    /// one that will launch.
    pub command: String,
}

/// An engine's word on a plan (owner ruling 168): a diagnostic of the
/// engine's own crate (its code, args and en-US message, and a `-fix` when
/// there is one), said as a notice. Never a refusal: the run goes on.
pub type Advice = Box<dyn coded_diagnostic::Diagnostic + Send + Sync>;

/// A server an engine will not carry ([`Engine::withhold`]): its name, the variable of the
/// environment that decided it (never a value), and the engine's own word on it, said as a notice.
pub struct ServerWithheld {
    pub server: String,
    pub variable: String,
    pub advice: Advice,
}

/// An agent engine's contribution to running a child.
pub trait Engine: Send + Sync {
    /// The engine's name.
    fn name(&self) -> &str;

    /// The variant sets the engine declares for the config: its name as the
    /// key under `engines` and the credential types its `auth.use` may name,
    /// the default first. An engine that declares none offers `none` alone.
    fn declared(&self) -> declared_engines::DeclaredEngine {
        declared_engines::DeclaredEngine::new(self.name(), &["none"])
    }

    /// The session home's surfaces.
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError>;

    /// The command of ONE turn.
    fn drive_turn(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError>;

    /// What a turn's finished command meant.
    fn finish_turn(&self, output: &TurnOutput) -> TurnOutcome;

    /// How this engine is handed a credential.
    // `Default::default()` is the same value as `Credentials::default()`:
    // the mutant is equivalent.
    #[cfg_attr(test, mutants::skip)]
    fn credentials(&self) -> Credentials {
        Credentials::default()
    }

    /// Whether a CHILD's command under `settings` may be given the launching
    /// caller's variable `name` (what a launching client sends the daemon,
    /// D-N45): by default the credential's child variables and the variables
    /// the settings' entries read; an engine adds the curated variables its
    /// children are given.
    fn child_may_have(&self, settings: &crate::settings::EngineSettings, name: &str) -> bool {
        settings
            .credentials(self.credentials())
            .child_env
            .iter()
            .any(|n| n == name)
            || settings.referenced_names().iter().any(|n| n == name)
    }

    /// What the engine has to say of what the plan resolved for it (owner
    /// ruling 168): zero or more notices, said on `run --dry-run` and at the
    /// launch, never a refusal. An engine with nothing to say says nothing.
    // `vec![]` is the same value as `Vec::new()`: the mutant is equivalent.
    #[cfg_attr(test, mutants::skip)]
    fn advise(&self, _planned: &Planned) -> Vec<Advice> {
        Vec::new()
    }

    /// The MCP servers of `servers` this engine will not carry given the caller's `env`, each with
    /// the variable that decided it and the engine's own notice. Asked at plan time, before the
    /// grant is made: the run drops what is named, and the grant says which and why by name. An
    /// engine that carries every server names none.
    // `vec![]` is the same value as `Vec::new()`: the mutant is equivalent.
    #[cfg_attr(test, mutants::skip)]
    fn withhold(
        &self,
        _servers: &[surface_ports::McpServer],
        _env: &BTreeMap<String, String>,
    ) -> Vec<ServerWithheld> {
        Vec::new()
    }

    /// What this engine is given of the commands, skills, servers and hooks that `brings` lists, and the answer for each item: given, or
    /// not given and why. Pure: nothing is written; what is given rides the launch ([`PrepareRequest::surfaces`]) and `prepare` writes
    /// it into the worker's own home. By default an engine gives everything.
    fn carry(&self, brings: &crate::Brings) -> crate::Carried {
        crate::Carried::all(brings)
    }

    /// Whether this program carries a role's `deny_tools` into its own settings, so that the agent cannot use them. A program that does
    /// not is given none of them, and a role that has some counts as having a guard that the program cannot carry. By default none does:
    /// an adapter says it does, once it does.
    fn carries_deny_tools(&self) -> bool {
        false
    }

    /// How this program is started without a project's own settings (AGENT-TRUST-001), or none when it has no such switch: a program
    /// without one is named and refused in a project that is not trusted, never started with the project's files in force.
    fn without_project_settings(&self) -> Option<crate::ProjectSwitch> {
        None
    }

    /// What the project's own files that [`Engine::without_project_settings`] names would have this program run, one thing to a line,
    /// from their contents (`files`: the path relative to the project and the text, for each that exists). A file that cannot be read
    /// is named as such. By default none.
    fn project_runs(&self, _files: &std::collections::BTreeMap<String, String>) -> Vec<String> {
        Vec::new()
    }

    /// The command of the human's terminal run.
    fn drive_interactive(&self, request: &TurnRequest) -> Result<TurnCommand, EngineError>;

    /// What this engine's LLM is fed through where ctxloom feeds it itself:
    /// the context of a live session's hook (step 10c U13, G6/G7, owner: one
    /// polymorphic interface, every engine; protos.md §3). An engine that
    /// cannot carry a context at a hook leaves the session owed for its
    /// next; by default none can (opencode's TUI and the ACP profiles are
    /// slice 10d's).
    fn feed(&self) -> &dyn AgentFeed {
        &NoFeed
    }

    /// Whether the human's interactive session on this engine binds a native
    /// session that `run --session` can resume. An engine that binds none
    /// from its hooks says no, and its ended session is not told to be
    /// resumable.
    // `false` is the default itself: the mutant is equivalent.
    #[cfg_attr(test, mutants::skip)]
    fn resumes_interactive(&self) -> bool {
        false
    }

    /// The home files (relative to it) the engine merges its own keys into
    /// rather than writes whole, because the engine itself keeps state in
    /// them (claude's `.claude.json`, owner ruling 113): the launcher reads
    /// each before [`Engine::prepare`] and hands it in
    /// [`PrepareRequest::existing`].
    // Equivalent: `Vec::leak(Vec::new())` is the same empty slice as `&[]`.
    #[cfg_attr(test, mutants::skip)]
    fn merges(&self) -> &'static [&'static str] {
        &[]
    }

    /// The paths [`Prepared::workspace_files`] are written under, as git
    /// exclude patterns, for a run whose engine home is `session_home`: the
    /// checkout hides them from git (its shared `info/exclude`; the accepted
    /// cost, owner ruling 2026-11-12 Q3: they hide matching untracked files
    /// in the main tree too).
    // `vec![]` is `Vec::new()`: the mutant is the default itself.
    #[cfg_attr(test, mutants::skip)]
    fn workspace_patterns(&self, session_home: crate::settings::SessionHome) -> Vec<String> {
        let _ = session_home;
        Vec::new()
    }
}

/// The names on `allowed` that `offered` holds, sorted, once each. A name that is not exactly on the
/// allowlist is never copied in.
pub fn copy_in(allowed: &[&str], offered: &[String]) -> Vec<String> {
    let mut names: Vec<String> = offered
        .iter()
        .filter(|name| allowed.contains(&name.as_str()))
        .cloned()
        .collect();
    names.sort();
    names.dedup();
    names
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// The engine has not built this operation.
    NotYet { engine: String, operation: String },
    /// An effort level the engine does not take.
    UnknownEffort {
        engine: String,
        level: String,
        known: String,
    },
    /// `session_home: host` is configured but the caller's environment names
    /// no home to use.
    NoHostHome { engine: String },
    /// The permissions document handed to the engine is not JSON
    /// ([`PrepareRequest::permissions`] is ctxloom's own rendering, so this is
    /// a bug of the caller, said rather than written).
    BadPermissions { engine: String, ext_err_txt: String },
    /// Something the launch carries the engine has no way to carry (a hook
    /// narrowed to a tool class it has no tool for, say): refused before
    /// anything is launched, never dropped unsaid.
    CannotCarry { engine: String, ext_err_txt: String },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for EngineError {
    fn code(&self) -> &str {
        match self {
            EngineError::NotYet { .. } => run_ports_code!("engine-not-yet"),
            EngineError::UnknownEffort { .. } => run_ports_code!("engine-unknown-effort"),
            EngineError::NoHostHome { .. } => run_ports_code!("engine-no-host-home"),
            EngineError::BadPermissions { .. } => run_ports_code!("engine-bad-permissions"),
            EngineError::CannotCarry { .. } => run_ports_code!("engine-cannot-carry"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            EngineError::NotYet { engine, operation } => vec![
                ("engine", engine.as_str().into()),
                ("operation", operation.as_str().into()),
            ],
            EngineError::UnknownEffort {
                engine,
                level,
                known,
            } => vec![
                ("engine", engine.as_str().into()),
                ("level", level.as_str().into()),
                ("known", known.as_str().into()),
            ],
            EngineError::NoHostHome { engine } => vec![("engine", engine.as_str().into())],
            EngineError::BadPermissions {
                engine,
                ext_err_txt,
            }
            | EngineError::CannotCarry {
                engine,
                ext_err_txt,
            } => vec![
                ("engine", engine.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}

#[cfg(test)]
#[path = "engine.test.rs"]
mod tests;
