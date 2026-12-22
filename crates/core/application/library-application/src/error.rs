//! Why a library command did not complete, and what it noticed on the way.
//! Every message is in `locales/en-US/messages.ftl`; a library or adapter
//! error passes through as itself.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use exit_code::{Exit, ExitClass};
use library::{BundleError, ProfileError, RefError};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// A command that did not complete.
#[derive(Debug)]
pub enum AppError {
    /// An adapter's error, as itself: something broke (I/O, a store).
    Cause(Box<dyn Diagnostic>),
    /// A refusal of the read model or of a write, as itself: the request or
    /// the content forbids it (ruling 152: a decline, exit 48).
    Declined(Box<dyn Diagnostic>),
    /// A config layer that is not YAML.
    ConfigUnparsable {
        path: String,
        cause: Box<coded_diagnostic::Report>,
    },
    /// A config layer written by a newer format than this build reads.
    ConfigNewer {
        path: String,
        found: u64,
        current: u64,
    },
    /// A config layer older than the oldest this build migrates (unstamped is 0).
    ConfigOlder {
        path: String,
        found: u64,
        oldest: u64,
    },
    /// A config layer whose `schema_version` is not an integer.
    ConfigVersionUnreadable { path: String },
    /// A config with a key the schema does not know: each violation.
    ConfigUnknownKey { violations: String },
    /// A config that breaks the schema otherwise: each violation.
    ConfigBreaksSchema { violations: String },
    /// An `infrastructure` function naming an agent the config does not declare.
    InfrastructureAgentUnknown { function: String, agent: String },
    /// A function that runs the agent `infrastructure` names for it, asked
    /// where the config names none: the function is OFF.
    InfrastructureOff { function: String },
    /// `config show <section>` of a section there is not.
    UnknownSection { section: String, available: String },
    /// A bundle that is there and cannot be read.
    BundleUnreadable {
        ask: String,
        cause: Box<BundleError>,
    },
    /// A project with no bundles directory.
    NoBundlesDir,
    /// A `bundle show` path that is not `<kind>/<name>`.
    ViewPath { cause: Box<RefError> },
    /// An item a `bundle show` path names that the bundle lacks.
    ViewMissing { kind: String, name: String },
    /// A kind a bundle cannot show.
    NotViewable { dir: String, path: String },
    /// An item not in its bundle: what is.
    ItemMissing {
        kind: String,
        name: String,
        available: String,
    },
    /// An operational prompt (owner ruling 128) the project's own bundle of
    /// the built-in one's name lacks: it overrides the built-in one whole.
    OperationalPromptMissing {
        bundle: String,
        prompt: String,
        dir: String,
    },
    /// A reference that is not `bundle#<kind>/name`.
    BadReference { expected: String, got: String },
    /// A reference of the wrong kind for the command.
    WrongKind {
        ask: String,
        got: String,
        want: String,
        expected: String,
    },
    /// An explicit `--format` the command does not honour.
    UnsupportedFormat { command: String, format: String },
    /// A skill a bundle does not ship.
    SkillNotFound { name: String, bundle: String },
    /// A skill no bundle ships.
    SkillNameNotFound { name: String },
    /// A `--bundle` that names no bundle.
    NoBundleNamed { name: String, known: String },
    /// A search with neither a query nor a tag.
    SearchNothing,
    /// A search `--kind` nobody recognizes.
    SearchType { value: String },
    /// `search --remote`, until the remotes arrive.
    SearchRemote,
    /// An agent nobody defined.
    AgentNotFound { name: String },
    /// A launch naming an agent nobody defined; `known` lists the agents the
    /// project defines.
    LaunchNoAgent { name: String, known: String },
    /// A launch with no project, so no default agent to bind.
    LaunchNoProject,
    /// A launch with agents but no default among them.
    LaunchNoDefault,
    /// A launch with no agent configured at all.
    LaunchNoAgents,
    /// An MCP server nobody ships.
    McpNotFound { name: String },
    /// An engine ctxloom does not drive.
    UnknownEngine { engine: String, known: String },
    /// An engine's `auth` the schema refuses (the text it holds is never
    /// repeated).
    EngineAuth { engine: String, why: String },
    /// A profile that cannot be composed.
    Compose {
        profile: String,
        cause: Box<ProfileError>,
    },
    /// A selection that loaded no fragment.
    NoFragments { detail: String },
    /// `--agent` with a flag it excludes.
    AgentExclusive { other: String },
    /// `--no-context` beside a flag that selects context (OD-38).
    NoContextExclusive { other: String },
    /// A saved command that cannot be loaded.
    SavedCommand { name: String },
    /// A `--workspace` that is neither none nor worktree.
    Workspace { value: String },
    /// A run that is not a dry run.
    RunNeedsDryRun,
    /// Fatal findings, after the plan was shown.
    StartupAborted { count: u64, findings: String },
    /// A distiller that gave no answer (step 5): nothing was written.
    DistillFailed {
        reference: String,
        cause: coded_diagnostic::Report,
    },
    /// The item's source is no longer the one its distiller was sent (step
    /// 10b: its digest moved while the model was asked): its answer is
    /// stale, and nothing was written.
    DistillSourceMoved { reference: String },
    /// A write of a distill's answer was asked for a run that recorded none: nothing
    /// was written.
    DistillUnanswered { run: String },
}

impl AppError {
    /// A refusal of another crate (the read model's, a write's), as itself:
    /// a decline. An adapter's error is [`AppError::Cause`].
    pub fn cause(error: impl Diagnostic + 'static) -> AppError {
        AppError::Declined(Box::new(error))
    }

    /// Fatal findings, after the plan was shown: the run is refused.
    pub fn aborted(findings: &[crate::views::FindingRow]) -> AppError {
        let lines: String = findings
            .iter()
            .map(|f| {
                let fix = if f.remedy.is_empty() {
                    String::new()
                } else {
                    format!("\n    fix: {}", f.remedy)
                };
                format!("\n  - [{}] {}{fix}", f.kind, f.text)
            })
            .collect();
        AppError::StartupAborted {
            count: findings.len() as u64,
            findings: lines,
        }
    }
}

impl ExitClass for AppError {
    /// How a command this ends exits (rulings 149, 152, 153): failed (32)
    /// when an adapter broke, fatal findings (49) for the run plan's, and
    /// refused (48) for every other: each declines the request against the
    /// line, the config or the content (a name nobody has, an unreadable
    /// config or bundle, a reference that is no reference).
    fn exit(&self) -> Exit {
        match self {
            AppError::Cause(_) | AppError::DistillFailed { .. } => Exit::FAILED,
            AppError::StartupAborted { .. } => Exit::FATAL_FINDINGS,
            _ => Exit::REFUSED,
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for AppError {}

/// A `${file:PATH}` in the config names a secret file that is not there: an
/// error of the plan's own (carried as an [`AppError::Cause`]), by path and
/// never a byte of any file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretFileMissing {
    pub path: String,
}

impl fmt::Display for SecretFileMissing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for SecretFileMissing {}

impl Diagnostic for SecretFileMissing {
    fn code(&self) -> &str {
        code!("secret-file-missing")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("path", self.path.as_str().into())]
    }
}

impl From<library::ConfigError> for AppError {
    fn from(error: library::ConfigError) -> AppError {
        AppError::cause(error)
    }
}

impl Diagnostic for AppError {
    fn code(&self) -> &str {
        match self {
            AppError::Cause(cause) | AppError::Declined(cause) => cause.code(),
            AppError::ConfigUnparsable { .. } => code!("config-unparsable"),
            AppError::ConfigNewer { .. } => code!("config-newer"),
            AppError::ConfigOlder { .. } => code!("config-older"),
            AppError::ConfigVersionUnreadable { .. } => code!("config-version-unreadable"),
            AppError::ConfigUnknownKey { .. } => code!("config-unknown-key"),
            AppError::ConfigBreaksSchema { .. } => code!("config-breaks-schema"),
            AppError::InfrastructureAgentUnknown { .. } => code!("infrastructure-agent-unknown"),
            AppError::InfrastructureOff { .. } => code!("infrastructure-off"),
            AppError::UnknownSection { .. } => code!("unknown-section"),
            AppError::BundleUnreadable { .. } => code!("bundle-unreadable"),
            AppError::NoBundlesDir => code!("no-bundles-dir"),
            AppError::ViewPath { .. } => code!("view-path"),
            AppError::ViewMissing { .. } => code!("view-missing"),
            AppError::NotViewable { .. } => code!("not-viewable"),
            AppError::ItemMissing { .. } => code!("item-missing"),
            AppError::OperationalPromptMissing { .. } => code!("operational-prompt-missing"),
            AppError::BadReference { .. } => code!("bad-reference"),
            AppError::WrongKind { .. } => code!("wrong-kind"),
            AppError::UnsupportedFormat { .. } => code!("unsupported-format"),
            AppError::SkillNotFound { .. } => code!("skill-not-found"),
            AppError::SkillNameNotFound { .. } => code!("skill-name-not-found"),
            AppError::NoBundleNamed { .. } => code!("no-bundle-named"),
            AppError::SearchNothing => code!("search-nothing"),
            AppError::SearchType { .. } => code!("search-type"),
            AppError::SearchRemote => code!("search-remote"),
            AppError::AgentNotFound { .. } => code!("agent-not-found"),
            AppError::LaunchNoAgent { .. } => code!("launch-no-agent"),
            AppError::LaunchNoProject => code!("launch-no-project"),
            AppError::LaunchNoDefault => code!("launch-no-default"),
            AppError::LaunchNoAgents => code!("launch-no-agents"),
            AppError::McpNotFound { .. } => code!("mcp-not-found"),
            AppError::UnknownEngine { .. } => code!("unknown-engine"),
            AppError::EngineAuth { .. } => code!("engine-auth"),
            AppError::Compose { .. } => code!("compose"),
            AppError::NoFragments { .. } => code!("no-fragments"),
            AppError::AgentExclusive { .. } => code!("agent-exclusive"),
            AppError::NoContextExclusive { .. } => code!("no-context-exclusive"),
            AppError::DistillFailed { .. } => code!("distill-failed"),
            AppError::DistillSourceMoved { .. } => code!("distill-source-moved"),
            AppError::DistillUnanswered { .. } => code!("distill-unanswered"),
            AppError::SavedCommand { .. } => code!("saved-command"),
            AppError::Workspace { .. } => code!("workspace"),
            AppError::RunNeedsDryRun => code!("run-needs-dry-run"),
            AppError::StartupAborted { .. } => code!("startup-aborted"),
        }
    }

    // A table of one arm per error: its length is its variant count.
    #[allow(clippy::too_many_lines)]
    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            AppError::Cause(cause) | AppError::Declined(cause) => cause.args(),
            AppError::ConfigUnparsable { path, cause } => vec![
                ("path", path.as_str().into()),
                ("cause", Arg::Nested(cause.clone())),
            ],
            AppError::ConfigNewer { .. }
            | AppError::ConfigOlder { .. }
            | AppError::ConfigVersionUnreadable { .. } => version_args(self),
            AppError::ConfigUnknownKey { violations }
            | AppError::ConfigBreaksSchema { violations } => {
                vec![("violations", violations.as_str().into())]
            }
            AppError::InfrastructureAgentUnknown { function, agent } => vec![
                ("function", function.as_str().into()),
                ("agent", agent.as_str().into()),
            ],
            AppError::InfrastructureOff { function } => {
                vec![("function", function.as_str().into())]
            }
            AppError::UnknownSection { section, available } => vec![
                ("section", section.as_str().into()),
                ("available", available.as_str().into()),
            ],
            AppError::BundleUnreadable { ask, cause } => vec![
                ("ask", ask.as_str().into()),
                ("cause", Arg::Nested(cause.clone())),
            ],
            AppError::ViewPath { cause } => {
                vec![("cause", Arg::Nested(cause.clone()))]
            }
            AppError::ViewMissing { kind, name } => vec![
                ("kind", kind.as_str().into()),
                ("name", name.as_str().into()),
            ],
            AppError::NotViewable { dir, path } => {
                vec![("dir", dir.as_str().into()), ("path", path.as_str().into())]
            }
            AppError::ItemMissing {
                kind,
                name,
                available,
            } => vec![
                ("kind", kind.as_str().into()),
                ("name", name.as_str().into()),
                ("available", available.as_str().into()),
            ],
            AppError::OperationalPromptMissing {
                bundle,
                prompt,
                dir,
            } => vec![
                ("bundle", bundle.as_str().into()),
                ("prompt", prompt.as_str().into()),
                ("dir", dir.as_str().into()),
            ],
            AppError::BadReference { expected, got } => vec![
                ("expected", expected.as_str().into()),
                ("got", got.as_str().into()),
            ],
            AppError::WrongKind {
                ask,
                got,
                want,
                expected,
            } => vec![
                ("ask", ask.as_str().into()),
                ("got", got.as_str().into()),
                ("want", want.as_str().into()),
                ("expected", expected.as_str().into()),
            ],
            AppError::UnsupportedFormat { command, format } => vec![
                ("command", command.as_str().into()),
                ("format", format.as_str().into()),
            ],
            AppError::SkillNotFound { name, bundle } => vec![
                ("name", name.as_str().into()),
                ("bundle", bundle.as_str().into()),
            ],
            AppError::SkillNameNotFound { name } => vec![("name", name.as_str().into())],
            AppError::NoBundleNamed { name, known } => vec![
                ("name", name.as_str().into()),
                ("known", known.as_str().into()),
            ],
            AppError::SearchType { value } => vec![("value", value.as_str().into())],
            AppError::AgentNotFound { name } | AppError::McpNotFound { name } => {
                vec![("name", name.as_str().into())]
            }
            AppError::LaunchNoAgent { name, known } => vec![
                ("name", name.as_str().into()),
                ("known", known.as_str().into()),
            ],
            AppError::UnknownEngine { engine, known } => vec![
                ("engine", engine.as_str().into()),
                ("known", known.as_str().into()),
            ],
            AppError::EngineAuth { engine, why } => vec![
                ("engine", engine.as_str().into()),
                ("why", why.as_str().into()),
            ],
            AppError::Compose { profile, cause } => vec![
                ("profile", profile.as_str().into()),
                ("cause", Arg::Nested(cause.clone())),
            ],
            AppError::NoFragments { detail } => vec![("detail", detail.as_str().into())],
            AppError::AgentExclusive { other } => vec![("other", other.as_str().into())],
            AppError::NoContextExclusive { other } => vec![("other", other.as_str().into())],
            AppError::DistillFailed { reference, cause } => vec![
                ("reference", reference.as_str().into()),
                ("cause", Arg::Nested(Box::new(cause.clone()))),
            ],
            AppError::DistillSourceMoved { reference } => {
                vec![("reference", reference.as_str().into())]
            }
            AppError::DistillUnanswered { run } => vec![("run", run.as_str().into())],
            AppError::SavedCommand { name } => vec![("name", name.as_str().into())],
            AppError::Workspace { value } => vec![("value", value.as_str().into())],
            AppError::StartupAborted { count, findings } => vec![
                ("count", (*count).into()),
                ("findings", findings.as_str().into()),
            ],
            AppError::NoBundlesDir
            | AppError::LaunchNoProject
            | AppError::LaunchNoDefault
            | AppError::LaunchNoAgents
            | AppError::SearchNothing
            | AppError::SearchRemote
            | AppError::RunNeedsDryRun => Vec::new(),
        }
    }
}

/// The args of a refusal of a config layer's generation.
fn version_args(error: &AppError) -> Vec<(&str, Arg)> {
    match error {
        AppError::ConfigNewer {
            path,
            found,
            current,
        } => vec![
            ("path", path.as_str().into()),
            ("found", (*found).into()),
            ("current", (*current).into()),
        ],
        AppError::ConfigOlder {
            path,
            found,
            oldest,
        } => vec![
            ("path", path.as_str().into()),
            ("found", (*found).into()),
            ("oldest", (*oldest).into()),
        ],
        AppError::ConfigVersionUnreadable { path } => vec![("path", path.as_str().into())],
        _ => Vec::new(),
    }
}

/// Something a command noticed and did not stop for: said on the error
/// stream as a warning, with what to do about it.
#[derive(Debug)]
pub enum Notice {
    /// A finding, in its own words.
    Finding { text: String, remedy: String },
    /// What an engine says of a run's plan (owner ruling 168), in the
    /// engine's own words: its code, args and catalog.
    Engine(run_ports::Advice),
    /// A bundle that was skipped, and why.
    BundleSkipped {
        manifest: String,
        dir: String,
        cause: BundleError,
    },
    /// A config file with no keys.
    ConfigKeyless { path: String },
    /// A `CTXLOOM_ROOT` that names no directory.
    RootIgnored { root: String },
    /// The dependencies installed from remotes could not be read.
    RemotesUnreadable { cause: coded_diagnostic::Report },
    /// A registered, enabled companion whose program is not on the `PATH`
    /// where the agent runs: what it would bring is left out, and nothing
    /// fails (j000800).
    CompanionNotOnPath { name: String, program: String },
    /// What init says before the companions it knows of whose programs are
    /// not installed: they are optional, and offered for the user's benefit.
    CompanionHintsIntro,
    /// A companion init knows of whose program is not installed: what it is
    /// (the catalog says, by `name`) and the command that installs it.
    CompanionNotInstalled { name: String, install: String },
    /// A registered companion that could not be asked for its loadout.
    LoadoutProbeFailed { name: String, detail: String },
    /// A registered companion whose loadout does not parse.
    LoadoutUnparseable { name: String, cause: BundleError },
    /// A key of a companion's loadout this ctxloom does not know: skipped,
    /// the rest of the loadout used. One notice a key.
    LoadoutUnknownKey {
        name: String,
        key: String,
        site: String,
        line: u64,
        suggestion: String,
    },
    /// A hook of a profile that does not read as a hook: left out of what
    /// the profile shows, and said here with where it stands (`at`, as
    /// `hooks.unified.pre_tool[1]`) and why.
    ProfileHookUnread {
        profile: String,
        at: String,
        detail: String,
    },
    /// An agent's runtime that replaces another layer's: never silent.
    /// `replaced_key` is the key that would have stood.
    RuntimeOverride {
        runtime: String,
        replaced_key: String,
        replaced: String,
        change: library::config::engines::Change,
    },
    /// An agent that names no engine had settings written into the default
    /// engine's block (owner ruling 68): `block` is `engines.<engine>`.
    DefaultEngineBlock { agent: String, block: String },
    /// The user's own settings of `engine` at `path` are not a JSON object
    /// (or could not be read), so a session home started without them
    /// (owner ruling 169): by path, never their content.
    UserSettingsLeftOut { engine: String, path: String },
    /// An edit or create verb needed an editor and none could be launched
    /// (the caller is not at a terminal): no editor was run. `verb` is the
    /// command, `instead` how to give the content without one; `template`
    /// is true for a create, which then stored its template as it is.
    NoEditor {
        verb: String,
        instead: String,
        template: bool,
    },
    /// A launch on `session_home: host` (the agent's, else the engine
    /// block's): the engine runs on
    /// the user's own home, with no session home of its own: it reads and
    /// changes her own memory, MCP servers and history (j002200, step 6a: a
    /// session home is a relocation, not confinement).
    /// `place` is the config place that said `host`: `engines.<engine>`,
    /// or the agent's own `agents.<agent>` (owner ruling of 2026-11-13).
    SessionHomeHost { engine: String, place: String },
    /// A server the launch carries is named `ctxloom`, the name every
    /// session's engine registers ctxloom's own MCP server under: shadowed
    /// by it (OD-6, owner 2026-11-13).
    McpServerShadowed { name: String },
    /// The project's own `ctxloom` bundle replaces the operational prompt
    /// `prompt` (`setup-interview`, `distill`), and the user has not trusted
    /// the project, so the built-in one was used (step 8 U2, D4).
    PromptUntrusted { prompt: String },
    /// A project-only setting (ruling 46's keys) the project's own config
    /// `file` says, held back because the user has not trusted the project
    /// (step 10a U7, D7): the read answers as if it were not set. Its fix
    /// names `home_file`, where the user may set it herself.
    UntrustedSetting {
        path: String,
        file: String,
        home_file: String,
    },
    /// A run's checkout was left in place at its end (work in it, or one
    /// that would not go): by path and branch, and why.
    CheckoutLeft {
        path: String,
        branch: String,
        reason: String,
    },
    /// A distilled form that no longer matches its source, or records no
    /// digest of it (T30, S51): its original was used in its place.
    /// `kind` is `fragment` or `command`.
    StaleDistilled { kind: String, reference: String },
    /// How many distilled forms a command's read found stale, said in one
    /// line in place of one each (`ctxloom doctor` lists them in full).
    StaleDistilledCount { count: String },
    /// An interactive session's TUI is over and the session can be resumed:
    /// its harp names it for `ctxloom run --session <harp>`.
    SessionEnded { harp: String },
    /// A literal value looks like a secret: an `env` entry of a config (the
    /// home's or a project's), or an `env` or `headers` value of an MCP server.
    /// Said, never refused or rewritten. By path and file, never the value.
    EnvSecretLiteral { path: String, file: String },
    /// A secrets overlay others can read: read all the same, and said. By path and mode, never a
    /// value.
    OverlayNotPrivate { path: String, mode: String },
    /// A server's secrets overlay that could not be read: its references are left as written, and
    /// said, never taken for "no overlay". By bundle, server and the failure's code.
    OverlayUnreadable {
        bundle: String,
        server: String,
        cause: String,
    },
    /// A project's config set an `env` entry for a variable the engine's auth
    /// setting governs: it is ignored, and only the home config may set it.
    /// By path, name and files, never a value.
    GovernedEnvInProject {
        path: String,
        variable: String,
        file: String,
        home_file: String,
    },
    /// A server reads a variable the engine's credential policy governs
    /// (`${env:NAME}`): the server is not carried, for a server's reference
    /// does not widen the policy. By server and name, never a value.
    EnvServerWithheld { variable: String, server: String },
    /// An `env` entry of the project's own config reads a secret file
    /// (`${file:PATH}`) and the user has not trusted the project: the entry
    /// is held back with the rest of the project's `env` and the file is
    /// never opened. By entry path and config file, never the file's path
    /// or contents.
    FileSourceUntrusted { path: String, file: String },
    /// An `env` entry's reference is unset, so the entry is left out and the
    /// engine's `variable` removed (owner ruling 2026-11-27, fail closed).
    /// `reference` is the name that is unset, never a value.
    EnvUnset { variable: String, reference: String },
    /// An `env` entry's variable is one ctxloom sets for the engine itself
    /// (HOME, PATH, a tool home, a config directory): not replaced.
    EnvNotPassed { variable: String },
    /// The project's `.env` is read only once the project is trusted, and a
    /// template of this launch would have read it.
    UntrustedDotenv,
    /// A skill a bundle ships that does not load: left out; why (the
    /// loader's own words).
    SkillWithheld { name: String, why: String },
    /// Lines of the project's `.env` that could not be read: skipped (their
    /// line numbers).
    DotenvLinesSkipped { lines: String },
    /// An `agents.<name>` entry that binds neither an engine nor a profile:
    /// ignored.
    AgentUnbound { agent: String, path: String },
    /// A config override that could not be resolved (the resolver's words).
    ConfigOverrideProblem { cause: coded_diagnostic::Report },
    /// What to know before relying on a home-only key just set (the key's
    /// own advice).
    ConfigAdvice { key: String, advice: String },
    /// Local matches of a search hidden by its cap.
    LocalMatchesHidden { hidden: u64, limit: u64 },
    /// A remote that could not be searched: the search goes on.
    RemoteSearchWarning { cause: coded_diagnostic::Report },
    /// A search of the remotes that failed as a whole.
    RemoteSearchFailed { cause: coded_diagnostic::Report },
    /// Missing dependencies installed at the start of a run.
    DependenciesInstalled { count: u64 },
    /// Missing dependencies that could not be installed at the start of a
    /// run: it goes on with what is installed.
    DependenciesNotInstalled { cause: coded_diagnostic::Report },
    /// No signal can be heard by a one-shot: a signal ends ctxloom without
    /// asking the daemon to stop the engine.
    SignalsDeaf { cause: String },
    /// No signal can be heard by a session: a signal ends ctxloom without
    /// stopping the engine.
    SignalsDeafSession { cause: String },
    /// A session whose engine was stopped by `ctxloom daemon stop`.
    StoppedByDaemon,
    /// A message sent to a terminal session whose delivery its engine cannot
    /// confirm (the request left and its end is not known): counted as sent,
    /// never sent again (at most once). `detail` is the engine's own notice.
    FeedUnconfirmed { detail: String },
    /// A publisher-authored body shown with control characters escaped.
    BodyEscaped { reference: String, count: u64 },
    /// A publisher-authored body shown with runs of blank lines collapsed.
    BodyCollapsed { reference: String, count: u64 },
    /// A publisher-authored body shown cut to its limit.
    BodyTruncated {
        reference: String,
        shown: u64,
        from: u64,
    },
    /// A distilled form shown that no longer matches its source.
    DistilledStale { kind: String, reference: String },
    /// `agent default` set to an agent nobody defined yet.
    AgentNotDefinedYet { agent: String },
    /// A stop that was not sent to the daemon; why.
    StopNotSent {
        signal: String,
        cause: coded_diagnostic::Report,
    },
    /// A stop that could not be delivered to the daemon; why.
    StopNotDelivered {
        signal: String,
        cause: coded_diagnostic::Report,
    },
    /// A terminal session's frontend whose daemon now serving does not accept
    /// what the frontend offers (a daemon of another build, reconnected to):
    /// no stop reaches the session's engine through it, and the frontend
    /// tries again until one that accepts serves.
    FollowRefused { cause: coded_diagnostic::Report },
    /// A terminal session's frontend whose daemon now serving does not know
    /// what it watches (a run, the asks of a project), after the frontend
    /// asked again for as long as a new daemon takes to learn of it: it no
    /// longer follows, and no stop reaches the session's engine through it.
    FollowNotFound { cause: coded_diagnostic::Report },
    /// The daemon ended the run of the session `harp` while its engine still
    /// runs on this terminal: the engine is left running.
    RunEndedUnderTerminal { harp: String },
}

impl Notice {
    /// A finding of the read model, as a notice.
    pub fn finding(finding: &library::findings::Finding) -> Notice {
        Notice::Finding {
            text: finding.text.clone(),
            remedy: finding.remedy.clone(),
        }
    }

    /// The notices a command says: every stale distilled form together is
    /// one [`Notice::StaleDistilledCount`], placed after the others, never a
    /// line each (`ctxloom doctor` lists them in full). Every command that
    /// says a library's notices goes through this.
    pub fn collapse_stale(notices: Vec<Notice>) -> Vec<Notice> {
        // By code, not by variant: a notice the daemon told arrives as its
        // code and args (`Notice::Engine`), not as this enum's own variant.
        let stale_code = Notice::StaleDistilled {
            kind: String::new(),
            reference: String::new(),
        }
        .code()
        .to_string();
        let (stale, mut said): (Vec<_>, Vec<_>) =
            notices.into_iter().partition(|n| n.code() == stale_code);
        if !stale.is_empty() {
            said.push(Notice::StaleDistilledCount {
                count: stale.len().to_string(),
            });
        }
        said
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Notice {
    fn code(&self) -> &str {
        match self {
            Notice::Finding { .. } => code!("notice-finding"),
            Notice::Engine(advice) => advice.code(),
            Notice::BundleSkipped { .. } => code!("notice-bundle-skipped"),
            Notice::ConfigKeyless { .. } => code!("notice-config-keyless"),
            Notice::RootIgnored { .. } => code!("notice-root-ignored"),
            Notice::RemotesUnreadable { .. } => code!("notice-remotes-unreadable"),
            Notice::CompanionNotOnPath { .. } => code!("companion-not-on-path"),
            Notice::CompanionHintsIntro => code!("companion-hints-intro"),
            Notice::CompanionNotInstalled { .. } => code!("companion-not-installed"),
            Notice::LoadoutProbeFailed { .. } => code!("loadout-probe-failed"),
            Notice::LoadoutUnparseable { .. } => code!("loadout-unparseable"),
            Notice::LoadoutUnknownKey { .. } => code!("loadout-unknown-key"),
            Notice::ProfileHookUnread { .. } => code!("profile-hook-unread"),
            Notice::DefaultEngineBlock { .. } => code!("notice-default-engine-block"),
            Notice::UserSettingsLeftOut { .. } => code!("notice-user-settings-left-out"),
            Notice::NoEditor { template, .. } => {
                if *template {
                    code!("notice-no-editor-template")
                } else {
                    code!("notice-no-editor")
                }
            }
            Notice::SessionHomeHost { .. } => code!("notice-session-home-host"),
            Notice::McpServerShadowed { .. } => code!("notice-mcp-server-shadowed"),
            Notice::PromptUntrusted { .. } => code!("notice-prompt-untrusted"),
            Notice::UntrustedSetting { .. } => code!("notice-untrusted-setting"),
            Notice::CheckoutLeft { .. } => code!("notice-checkout-left"),
            Notice::StaleDistilled { .. } => code!("stale-distilled"),
            Notice::StaleDistilledCount { .. } => code!("stale-distilled-count"),
            Notice::SessionEnded { .. } => code!("notice-session-ended"),
            Notice::EnvSecretLiteral { .. } => code!("notice-env-secret-literal"),
            Notice::OverlayNotPrivate { .. } => code!("notice-overlay-not-private"),
            Notice::OverlayUnreadable { .. } => code!("notice-overlay-unreadable"),
            Notice::EnvServerWithheld { .. } => code!("notice-env-server-withheld"),
            Notice::GovernedEnvInProject { .. } => code!("notice-governed-env-in-project"),
            Notice::FileSourceUntrusted { .. } => code!("notice-file-source-untrusted"),
            Notice::EnvUnset { .. } => code!("notice-env-unset"),
            Notice::EnvNotPassed { .. } => code!("notice-env-not-passed"),
            Notice::UntrustedDotenv => code!("notice-untrusted-dotenv"),
            Notice::SkillWithheld { .. } => code!("notice-skill-withheld"),
            Notice::DotenvLinesSkipped { .. } => code!("notice-dotenv-lines-skipped"),
            Notice::AgentUnbound { .. } => code!("notice-agent-unbound"),
            Notice::ConfigOverrideProblem { .. } => code!("notice-config-override-problem"),
            Notice::ConfigAdvice { .. } => code!("notice-config-advice"),
            Notice::LocalMatchesHidden { .. } => code!("notice-local-matches-hidden"),
            Notice::RemoteSearchWarning { .. } => code!("notice-remote-search-warning"),
            Notice::RemoteSearchFailed { .. } => code!("notice-remote-search-failed"),
            Notice::DependenciesInstalled { .. } => code!("notice-dependencies-installed"),
            Notice::DependenciesNotInstalled { .. } => code!("notice-dependencies-not-installed"),
            Notice::SignalsDeaf { .. } => code!("notice-signals-deaf"),
            Notice::SignalsDeafSession { .. } => code!("notice-signals-deaf-session"),
            Notice::StoppedByDaemon => code!("notice-stopped-by-daemon"),
            Notice::FeedUnconfirmed { .. } => code!("notice-feed-unconfirmed"),
            Notice::AgentNotDefinedYet { .. } => code!("notice-agent-not-defined-yet"),
            Notice::BodyEscaped { .. } => code!("notice-body-escaped"),
            Notice::BodyCollapsed { .. } => code!("notice-body-collapsed"),
            Notice::BodyTruncated { .. } => code!("notice-body-truncated"),
            Notice::DistilledStale { .. } => code!("notice-distilled-stale"),
            Notice::StopNotSent { .. } => code!("notice-stop-not-sent"),
            Notice::StopNotDelivered { .. } => code!("notice-stop-not-delivered"),
            Notice::FollowRefused { .. } => code!("notice-follow-refused"),
            Notice::FollowNotFound { .. } => code!("notice-follow-not-found"),
            Notice::RunEndedUnderTerminal { .. } => code!("notice-run-ended-under-terminal"),
            Notice::RuntimeOverride { change, .. } => match change {
                library::config::engines::Change::Weakens => code!("notice-runtime-weakens"),
                library::config::engines::Change::Strengthens => {
                    code!("notice-runtime-strengthens")
                }
            },
        }
    }

    #[allow(clippy::too_many_lines)]
    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Notice::Finding { text, remedy } => vec![
                ("text", text.as_str().into()),
                ("remedy", remedy.as_str().into()),
            ],
            Notice::Engine(advice) => advice.args(),
            Notice::BundleSkipped {
                manifest,
                dir,
                cause,
            } => vec![
                ("manifest", manifest.as_str().into()),
                ("dir", dir.as_str().into()),
                ("cause", Arg::Nested(Box::new(cause.clone()))),
            ],
            Notice::ConfigKeyless { path } => {
                vec![("path", path.as_str().into())]
            }
            Notice::RootIgnored { root } => vec![("root", root.as_str().into())],
            Notice::RemotesUnreadable { cause } => {
                vec![("cause", Arg::Nested(Box::new(cause.clone())))]
            }
            Notice::CompanionNotOnPath { name, program } => vec![
                ("name", name.as_str().into()),
                ("program", program.as_str().into()),
            ],
            Notice::CompanionHintsIntro => Vec::new(),
            Notice::CompanionNotInstalled { name, install } => vec![
                ("name", name.as_str().into()),
                ("install", install.as_str().into()),
            ],
            Notice::LoadoutProbeFailed { name, detail } => vec![
                ("name", name.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            Notice::LoadoutUnknownKey {
                name,
                key,
                site,
                line,
                suggestion,
            } => unknown_key_args(name, key, (site, *line), suggestion),
            Notice::ProfileHookUnread {
                profile,
                at,
                detail,
            } => vec![
                ("profile", profile.as_str().into()),
                ("at", at.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            Notice::LoadoutUnparseable { name, cause } => vec![
                ("name", name.as_str().into()),
                ("cause", Arg::Nested(Box::new(cause.clone()))),
            ],
            Notice::RuntimeOverride {
                runtime,
                replaced_key,
                replaced,
                ..
            } => vec![
                ("runtime", runtime.as_str().into()),
                ("key", replaced_key.as_str().into()),
                ("replaced", replaced.as_str().into()),
            ],
            Notice::DefaultEngineBlock { agent, block } => vec![
                ("agent", agent.as_str().into()),
                ("block", block.as_str().into()),
            ],
            Notice::UserSettingsLeftOut { engine, path } => vec![
                ("engine", engine.as_str().into()),
                ("path", path.as_str().into()),
            ],
            Notice::NoEditor { verb, instead, .. } => vec![
                ("verb", verb.as_str().into()),
                ("instead", instead.as_str().into()),
            ],
            Notice::SessionHomeHost { engine, place } => vec![
                ("engine", engine.as_str().into()),
                ("place", place.as_str().into()),
            ],
            Notice::McpServerShadowed { name } => vec![("name", name.as_str().into())],
            Notice::PromptUntrusted { prompt } => vec![("prompt", prompt.as_str().into())],
            Notice::UntrustedSetting {
                path,
                file,
                home_file,
            } => vec![
                ("path", path.as_str().into()),
                ("file", file.as_str().into()),
                ("home_file", home_file.as_str().into()),
            ],
            Notice::CheckoutLeft {
                path,
                branch,
                reason,
            } => vec![
                ("path", path.as_str().into()),
                ("branch", branch.as_str().into()),
                ("reason", reason.as_str().into()),
            ],
            Notice::StaleDistilled { kind, reference } => vec![
                ("kind", kind.as_str().into()),
                ("reference", reference.as_str().into()),
            ],
            Notice::StaleDistilledCount { count } => vec![("count", count.as_str().into())],
            Notice::SessionEnded { harp } => vec![("harp", harp.as_str().into())],
            Notice::FileSourceUntrusted { path, file } => vec![
                ("path", path.as_str().into()),
                ("file", file.as_str().into()),
            ],
            Notice::OverlayNotPrivate { path, mode } => vec![
                ("path", path.as_str().into()),
                ("mode", mode.as_str().into()),
            ],
            Notice::OverlayUnreadable {
                bundle,
                server,
                cause,
            } => vec![
                ("bundle", bundle.as_str().into()),
                ("server", server.as_str().into()),
                ("cause", cause.as_str().into()),
            ],
            Notice::GovernedEnvInProject {
                path,
                variable,
                file,
                home_file,
            } => vec![
                ("path", path.as_str().into()),
                ("variable", variable.as_str().into()),
                ("file", file.as_str().into()),
                ("home_file", home_file.as_str().into()),
            ],
            Notice::EnvServerWithheld { variable, server } => vec![
                ("variable", variable.as_str().into()),
                ("server", server.as_str().into()),
            ],
            Notice::EnvSecretLiteral { path, file } => vec![
                ("path", path.as_str().into()),
                ("file", file.as_str().into()),
            ],
            Notice::EnvUnset {
                variable,
                reference,
            } => vec![
                ("variable", variable.as_str().into()),
                ("reference", reference.as_str().into()),
            ],
            Notice::EnvNotPassed { variable } => vec![("variable", variable.as_str().into())],
            Notice::UntrustedDotenv | Notice::StoppedByDaemon => Vec::new(),
            Notice::FeedUnconfirmed { detail } => vec![("detail", detail.as_str().into())],
            Notice::SkillWithheld { name, why } => {
                vec![("name", name.as_str().into()), ("why", why.as_str().into())]
            }
            Notice::DotenvLinesSkipped { lines } => vec![("lines", lines.as_str().into())],
            Notice::AgentUnbound { agent, path } => vec![
                ("agent", agent.as_str().into()),
                ("path", path.as_str().into()),
            ],
            Notice::ConfigOverrideProblem { cause } => {
                vec![("cause", Arg::Nested(Box::new(cause.clone())))]
            }
            Notice::ConfigAdvice { key, advice } => vec![
                ("key", key.as_str().into()),
                ("advice", advice.as_str().into()),
            ],
            Notice::LocalMatchesHidden { hidden, limit } => {
                vec![("hidden", (*hidden).into()), ("limit", (*limit).into())]
            }
            Notice::RemoteSearchWarning { cause }
            | Notice::RemoteSearchFailed { cause }
            | Notice::DependenciesNotInstalled { cause } => {
                vec![("cause", Arg::nested(cause))]
            }
            Notice::DependenciesInstalled { count } => vec![("count", (*count).into())],
            Notice::SignalsDeaf { cause } | Notice::SignalsDeafSession { cause } => {
                vec![("cause", cause.as_str().into())]
            }
            Notice::AgentNotDefinedYet { agent } => vec![("agent", agent.as_str().into())],
            Notice::BodyEscaped { reference, count }
            | Notice::BodyCollapsed { reference, count } => {
                vec![
                    ("reference", reference.as_str().into()),
                    ("count", (*count).into()),
                ]
            }
            Notice::BodyTruncated {
                reference,
                shown,
                from,
            } => vec![
                ("reference", reference.as_str().into()),
                ("shown", (*shown).into()),
                ("from", (*from).into()),
            ],
            Notice::DistilledStale { kind, reference } => vec![
                ("kind", kind.as_str().into()),
                ("reference", reference.as_str().into()),
            ],
            Notice::StopNotSent { signal, cause } | Notice::StopNotDelivered { signal, cause } => {
                vec![
                    ("signal", signal.as_str().into()),
                    ("cause", Arg::nested(cause)),
                ]
            }
            Notice::FollowRefused { cause } | Notice::FollowNotFound { cause } => {
                vec![("cause", Arg::nested(cause))]
            }
            Notice::RunEndedUnderTerminal { harp } => vec![("harp", harp.as_str().into())],
        }
    }
}

/// One value of every error and notice here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let mut all = error_samples();
    all.extend(crate::write::error::samples());
    all.extend(version_samples());
    all.extend(notice_samples());
    all
}

#[cfg(any(test, feature = "test-support"))]
fn version_samples() -> Vec<Box<dyn Diagnostic>> {
    let path = || "/p/config.yaml".to_string();
    vec![
        Box::new(AppError::ConfigNewer {
            path: path(),
            found: 9,
            current: 8,
        }),
        Box::new(AppError::ConfigOlder {
            path: path(),
            found: 6,
            oldest: 7,
        }),
        Box::new(AppError::ConfigVersionUnreadable { path: path() }),
    ]
}

// A table of one sample per error: its length is its variant count.
#[allow(clippy::too_many_lines)]
#[cfg(any(test, feature = "test-support"))]
fn error_samples() -> Vec<Box<dyn Diagnostic>> {
    let s = |text: &str| text.to_string();
    let yaml = angzarr_yaml::parse("a: [b\n").expect_err("an unterminated flow sequence");
    let bundle = BundleError::NoManifest { bundle: s("demo") };
    vec![
        Box::new(AppError::ConfigUnparsable {
            path: s("/p/.ctxloom/config.yaml"),
            cause: Box::new(coded_diagnostic::Report::of(&yaml)),
        }),
        Box::new(AppError::ConfigUnknownKey {
            violations: s("\n  - [config] unknown key"),
        }),
        Box::new(AppError::ConfigBreaksSchema {
            violations: s("\n  - [config] value"),
        }),
        Box::new(AppError::InfrastructureAgentUnknown {
            function: s("titling"),
            agent: s("ghost"),
        }),
        Box::new(SecretFileMissing {
            path: s("/run/secrets/token"),
        }),
        Box::new(AppError::InfrastructureOff {
            function: s("distilling"),
        }),
        Box::new(AppError::UnknownSection {
            section: s("nonsense"),
            available: s("editor, agents"),
        }),
        Box::new(AppError::BundleUnreadable {
            ask: s("demo"),
            cause: Box::new(bundle.clone()),
        }),
        Box::new(AppError::NoBundlesDir),
        Box::new(AppError::ViewPath {
            cause: Box::new(RefError::Selector {
                selector: s("fragments"),
            }),
        }),
        Box::new(AppError::ViewMissing {
            kind: s("fragment"),
            name: s("nope"),
        }),
        Box::new(AppError::NotViewable {
            dir: s("hooks"),
            path: s("hooks/a"),
        }),
        Box::new(AppError::ItemMissing {
            kind: s("fragment"),
            name: s("nope"),
            available: s("example"),
        }),
        Box::new(AppError::OperationalPromptMissing {
            bundle: s("ctxloom"),
            prompt: s("distill"),
            dir: s("/p/.ctxloom/content/bundles/v2/ctxloom"),
        }),
        Box::new(AppError::BadReference {
            expected: s("bundle#fragments/name"),
            got: s("x"),
        }),
        Box::new(AppError::WrongKind {
            ask: s("a#commands/b"),
            got: s("commands"),
            want: s("fragments"),
            expected: s("bundle#fragments/name"),
        }),
        Box::new(AppError::UnsupportedFormat {
            command: s("bundle fragment show"),
            format: s("json"),
        }),
        Box::new(AppError::SkillNotFound {
            name: s("x"),
            bundle: s("demo"),
        }),
        Box::new(AppError::SkillNameNotFound { name: s("x") }),
        Box::new(AppError::NoBundleNamed {
            name: s("x"),
            known: s("demo"),
        }),
        Box::new(AppError::SearchNothing),
        Box::new(AppError::SearchType { value: s("widget") }),
        Box::new(AppError::SearchRemote),
        Box::new(AppError::AgentNotFound { name: s("x") }),
        Box::new(AppError::LaunchNoAgent {
            name: s("x"),
            known: s("y"),
        }),
        Box::new(AppError::LaunchNoProject),
        Box::new(AppError::LaunchNoDefault),
        Box::new(AppError::LaunchNoAgents),
        Box::new(AppError::McpNotFound { name: s("x") }),
        Box::new(AppError::UnknownEngine {
            engine: s("gpt-9"),
            known: s("claude-code, opencode"),
        }),
        Box::new(AppError::EngineAuth {
            engine: s("claude-code"),
            why: s("needs env or file"),
        }),
        Box::new(AppError::Compose {
            profile: s("dev"),
            cause: Box::new(ProfileError::Circular { name: s("dev") }),
        }),
        Box::new(AppError::NoFragments { detail: s("none") }),
        Box::new(AppError::DistillFailed {
            reference: s("demo#fragments/rules"),
            cause: coded_diagnostic::Report::of(&BundleError::NoManifest { bundle: s("demo") }),
        }),
        Box::new(AppError::DistillSourceMoved {
            reference: s("demo#fragments/rules"),
        }),
        Box::new(AppError::DistillUnanswered {
            run: s("0195f0a4-7b1e-7000-8000-000000000001"),
        }),
        Box::new(AppError::NoContextExclusive {
            other: s("--profile"),
        }),
        Box::new(AppError::AgentExclusive {
            other: s("profile"),
        }),
        Box::new(AppError::SavedCommand { name: s("review") }),
        Box::new(AppError::Workspace {
            value: s("elsewhere"),
        }),
        Box::new(AppError::RunNeedsDryRun),
        Box::new(AppError::StartupAborted {
            count: 1,
            findings: s("\n  - [ref] x"),
        }),
    ]
}

#[cfg(any(test, feature = "test-support"))]
fn runtime_override(change: library::config::engines::Change) -> Notice {
    Notice::RuntimeOverride {
        runtime: "host".to_string(),
        replaced_key: "engines.claude-code.runtime".to_string(),
        replaced: "container-rootless".to_string(),
        change,
    }
}

/// One value of every notice.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::too_many_lines)]
fn notice_samples() -> Vec<Box<dyn Diagnostic>> {
    let s = |text: &str| text.to_string();
    let bundle = BundleError::NoManifest { bundle: s("demo") };
    vec![
        Box::new(Notice::Finding {
            text: s("a thing"),
            remedy: s("do a thing"),
        }),
        Box::new(Notice::BundleSkipped {
            manifest: s("/p/bundle.yaml"),
            dir: s("/p"),
            cause: bundle,
        }),
        Box::new(Notice::ConfigKeyless {
            path: s("/p/config.yaml"),
        }),
        Box::new(Notice::RootIgnored {
            root: s("/nowhere"),
        }),
        Box::new(Notice::RemotesUnreadable {
            cause: coded_diagnostic::Report::of(&BundleError::NoManifest { bundle: s("demo") }),
        }),
        Box::new(Notice::CompanionNotOnPath {
            name: s("reprise"),
            program: s("reprise"),
        }),
        Box::new(Notice::CompanionHintsIntro),
        Box::new(Notice::CompanionNotInstalled {
            name: s("ltk"),
            install: s("cargo install ltk"),
        }),
        Box::new(Notice::DefaultEngineBlock {
            agent: s("p"),
            block: s("engines.claude-code"),
        }),
        Box::new(Notice::UserSettingsLeftOut {
            engine: s("claude-code"),
            path: s("/home/u/.claude/settings.json"),
        }),
        Box::new(Notice::NoEditor {
            verb: s("bundle fragment edit"),
            instead: s("give the content with --body"),
            template: false,
        }),
        Box::new(Notice::NoEditor {
            verb: s("bundle fragment create"),
            instead: s("give the content with --body"),
            template: true,
        }),
        Box::new(Notice::SessionHomeHost {
            engine: s("claude-code"),
            place: s("engines.claude-code"),
        }),
        Box::new(Notice::McpServerShadowed { name: s("ctxloom") }),
        Box::new(Notice::PromptUntrusted {
            prompt: s("setup-interview"),
        }),
        Box::new(Notice::UntrustedSetting {
            path: s("engines.claude-code.command"),
            file: s("/p/.ctxloom/config.yaml"),
            home_file: s("/h/.ctxloom/config.yaml"),
        }),
        Box::new(Notice::CheckoutLeft {
            path: s("/h/.ctxloom/worktrees/calm-otter/amber-swift-owl/reviewer"),
            branch: s("ctxloom/amber-swift-owl/reviewer"),
            reason: s("it has uncommitted changes; left in place to preserve WIP"),
        }),
        Box::new(Notice::SessionEnded {
            harp: s("amber-quiet-heron"),
        }),
        Box::new(Notice::FileSourceUntrusted {
            path: s("engines.claude-code.env.CLAUDE_CODE_OAUTH_TOKEN"),
            file: s("/p/.ctxloom/config.yaml"),
        }),
        Box::new(Notice::OverlayNotPrivate {
            path: "/h/.ctxloom/library/secrets/demo/docs.yaml".to_string(),
            mode: "644".to_string(),
        }),
        Box::new(Notice::OverlayUnreadable {
            bundle: "demo".to_string(),
            server: "docs".to_string(),
            cause: "content-fs-read-file".to_string(),
        }),
        Box::new(Notice::GovernedEnvInProject {
            path: s("engines.claude-code.env.CLAUDE_CODE_OAUTH_TOKEN"),
            variable: s("CLAUDE_CODE_OAUTH_TOKEN"),
            file: s("/p/.ctxloom/config.yaml"),
            home_file: s("/h/.ctxloom/config.yaml"),
        }),
        Box::new(Notice::EnvServerWithheld {
            variable: s("ANTHROPIC_AUTH_TOKEN"),
            server: s("docs"),
        }),
        Box::new(Notice::EnvSecretLiteral {
            path: s("engines.opencode.env.OPENCODE_API_KEY"),
            file: s("/h/.ctxloom/config.yaml"),
        }),
        Box::new(Notice::EnvUnset {
            variable: s("OPENCODE_API_KEY"),
            reference: s("MY_KEY"),
        }),
        Box::new(Notice::EnvNotPassed {
            variable: s("HOME"),
        }),
        Box::new(Notice::UntrustedDotenv),
        Box::new(Notice::StaleDistilled {
            kind: s("fragment"),
            reference: s("demo#fragments/rules"),
        }),
        Box::new(Notice::StaleDistilledCount { count: s("3") }),
        Box::new(Notice::SkillWithheld {
            name: s("review"),
            why: s("SKILL.md is required"),
        }),
        Box::new(Notice::DotenvLinesSkipped { lines: s("2, 5") }),
        Box::new(Notice::AgentUnbound {
            agent: s("dev"),
            path: s("/p/.ctxloom/config.yaml"),
        }),
        Box::new(Notice::ConfigOverrideProblem {
            cause: coded_diagnostic::Report::of(&library::ConfigError::NotAMapping),
        }),
        Box::new(Notice::ConfigAdvice {
            key: s("trust.home"),
            advice: s("set it in your home config"),
        }),
        Box::new(Notice::LocalMatchesHidden {
            hidden: 3,
            limit: 20,
        }),
        Box::new(Notice::RemoteSearchWarning {
            cause: coded_diagnostic::Report::of(&Notice::UntrustedDotenv),
        }),
        Box::new(Notice::RemoteSearchFailed {
            cause: coded_diagnostic::Report::of(&Notice::UntrustedDotenv),
        }),
        Box::new(Notice::DependenciesInstalled { count: 2 }),
        Box::new(Notice::DependenciesNotInstalled {
            cause: coded_diagnostic::Report::of(&Notice::UntrustedDotenv),
        }),
        Box::new(Notice::SignalsDeaf {
            cause: s("no signals here"),
        }),
        Box::new(Notice::SignalsDeafSession {
            cause: s("no signals here"),
        }),
        Box::new(Notice::StoppedByDaemon),
        Box::new(Notice::FeedUnconfirmed {
            detail:
                "engine-opencode-feed-unconfirmed url=http://127.0.0.1:4096 detail=connection reset"
                    .to_string(),
        }),
        Box::new(Notice::AgentNotDefinedYet { agent: s("dev") }),
        Box::new(Notice::BodyEscaped {
            reference: s("demo#fragments/a"),
            count: 2,
        }),
        Box::new(Notice::BodyCollapsed {
            reference: s("demo#fragments/a"),
            count: 3,
        }),
        Box::new(Notice::BodyTruncated {
            reference: s("demo#fragments/a"),
            shown: 262_144,
            from: 300_000,
        }),
        Box::new(Notice::DistilledStale {
            kind: s("fragment"),
            reference: s("demo#fragments/a"),
        }),
        Box::new(Notice::StopNotSent {
            signal: s("SIGINT"),
            cause: coded_diagnostic::Report::of(&Notice::UntrustedDotenv),
        }),
        Box::new(Notice::StopNotDelivered {
            signal: s("SIGINT"),
            cause: coded_diagnostic::Report::of(&Notice::UntrustedDotenv),
        }),
        Box::new(Notice::RunEndedUnderTerminal {
            harp: s("amber-quiet-heron"),
        }),
        Box::new(Notice::FollowRefused {
            cause: coded_diagnostic::Report::of(&Notice::UntrustedDotenv),
        }),
        Box::new(Notice::FollowNotFound {
            cause: coded_diagnostic::Report::of(&Notice::UntrustedDotenv),
        }),
        Box::new(runtime_override(library::config::engines::Change::Weakens)),
        Box::new(runtime_override(
            library::config::engines::Change::Strengthens,
        )),
        Box::new(Notice::LoadoutProbeFailed {
            name: s("reprise"),
            detail: s("exit status: 3"),
        }),
        Box::new(Notice::LoadoutUnknownKey {
            name: s("reprise"),
            key: s("toling"),
            site: s("init"),
            line: 4,
            suggestion: s("tooling"),
        }),
        Box::new(Notice::ProfileHookUnread {
            profile: s("dev"),
            at: s("hooks.unified.pre_tool[1]"),
            detail: s("tool \"nope\" is not a tool class"),
        }),
        Box::new(Notice::LoadoutUnparseable {
            name: s("reprise"),
            cause: BundleError::LoadoutEmpty { bytes: 0 },
        }),
    ]
}

/// The args of [`Notice::LoadoutUnknownKey`].
fn unknown_key_args<'a>(
    name: &'a str,
    key: &'a str,
    (site, line): (&'a str, u64),
    suggestion: &'a str,
) -> Vec<(&'static str, Arg)> {
    vec![
        ("name", name.into()),
        ("key", key.into()),
        ("site", site.into()),
        ("line", line.into()),
        ("suggestion", suggestion.into()),
        ("near", Arg::Uint(u64::from(!suggestion.is_empty()))),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
