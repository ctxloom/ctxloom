//! The credential report (S12), and the rules the doctor's credentials check
//! shares with it.
//!
//! ctxloom never collects, stores or mints a credential: a run reads the
//! engine's token from the environment it is launched in. This reports, per
//! engine, whether that credential is exported, and never its value: the only
//! thing the [`ExportedVars`] port can say of a variable is whether it is
//! exported, so a value cannot reach any output from here.

mod note;

use std::fmt;
use std::sync::Arc;

use coded_diagnostic::{Arg, Diagnostic};
pub use ctxloom_ports::ExportedVars;
use env_template::{Ctx, Entry, Lookup};
pub use library::config::declared::{Declared, DeclaredEngine};
use library::config::engines;
use library::config::evaluated::{self, Evaluated};
use serde::Serialize;

#[cfg(any(test, feature = "test-support"))]
pub use note::diagnostic_samples;
use note::Note;
pub use note::EN_US;

/// The mode every row of a credential from the environment is in.
const TOKEN: &str = "token";

/// The mode of a source that is a credentials file alone (owner ruling 53).
const FILE: &str = "file";

/// Who a file alone serves: the human's own primary session.
const PRIMARY: &str = "primary";

// How the human supplies claude's token (`Note::ClaudeRemedy`): minted with
// claude's own flow and kept in their environment or secret manager.
// Anthropic does not allow a third party to collect, store or intermediate
// Claude.ai credentials, so no ctxloom command takes one.

/// One row of `doctor --check credentials`: whether an engine's credential is exported, the
/// variable it is read from when it is (never its value), and the fix when it
/// is not.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Row {
    pub engine: String,
    pub mode: String,
    /// Whether the credential is exported: a variable row's alone. A file
    /// row has none (owner ruling 65): nothing here looks at a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub present: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vars: Vec<String>,
    /// The variable the credential was found in (a name, never a value).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub via: String,
    /// What the row means, when a line of its own says it: a file alone's
    /// is `runs-file-only-credential`'s message (owner ruling 81).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remedy: String,
    /// Who the credential serves when it is not every run: `primary` for a
    /// source that is a file alone (owner ruling 53), which the human's own
    /// interactive session may use and no child agent can.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub usable_by: String,
}

/// Whether one configured engine could authenticate a run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Verdict {
    pub engine: String,
    pub mode: &'static str,
    /// The variables any one of which authenticates the engine.
    pub vars: Vec<String>,
    /// False only where a required credential is not exported.
    pub ready: bool,
    /// What the verdict means, when it says more than its mode: a file
    /// alone's is `runs-file-only-credential`'s message (ruling 81).
    pub message: String,
    pub remedy: String,
    /// The source is a file alone: the primary session may run on it, a
    /// child agent cannot (owner ruling 53).
    pub primary_only: bool,
    /// Ready on no credential at all: the source's variables are optional
    /// (opencode's built-in keys, rulings 69 and 79) and none is exported.
    pub keyless: bool,
    /// Not ready, and only a CHILD would be refused for it (owner ruling
    /// 2026-11-19): the primary session can still sign in, with the
    /// engine's own login (the built-in source, `token` too) or the file
    /// the source names. `message` and `remedy` then say what a child needs.
    pub primary_signs_in: bool,
}

/// The catalog of the runs messages [`FileOnly`] is said in.
pub use runs::EN_US as RUNS_EN_US;

/// A warning that an engine in use authenticates no child: its source is a
/// file alone. Said as the refusal a child's run of it meets
/// (`runs-file-only-credential`), so the words and the fix are one.
#[derive(Clone, PartialEq, Debug)]
pub struct FileOnly(runs::RunRejection);

impl FileOnly {
    fn new(engine: &str, variables: Vec<String>) -> FileOnly {
        FileOnly(runs::RunRejection::FileOnlyCredential {
            engine: engine.to_string(),
            variables: variables.join(", "),
        })
    }
}

impl fmt::Display for FileOnly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Diagnostic for FileOnly {
    fn code(&self) -> &str {
        self.0.code()
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        self.0.args()
    }
}

/// An engine's credential source and whether a run is refused without it.
struct Need {
    engine: String,
    vars: Vec<String>,
    /// The entries a run resolves into the child's environment
    /// (`engines.<engine>.auth.<type>.env`, the engine's `env`): a variable
    /// among `vars` with an entry is given what its template yields.
    entries: Vec<Entry>,
    required: bool,
    builtin: bool,
    /// The file of a source that is a file alone, which serves the primary
    /// session only; `vars` is then empty.
    file: Option<String>,
    /// What the primary session signs in with when no variable is set:
    /// none for a source of variables alone.
    login: Option<Login>,
}

/// What a primary session signs in with beside the environment.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Login {
    /// The engine's own login, which the built-in source shares with it.
    Engine,
    /// The file the source names beside its variables.
    File,
}

/// The use case, over the environment it is launched in.
pub struct Auth {
    env: Arc<dyn ExportedVars + Send + Sync>,
    declared: Declared,
}

impl Auth {
    /// The use case over `env`, for the engines the adapters `declared`.
    pub fn new(env: Arc<dyn ExportedVars + Send + Sync>, declared: Declared) -> Auth {
        Auth { env, declared }
    }

    /// What the engine adapters declare.
    pub fn declared(&self) -> &Declared {
        &self.declared
    }

    /// The engines the agents of `layers` are bound to, each once, in agent-name order.
    pub fn engines_in_use(&self, layers: &[String]) -> Vec<String> {
        engines::engines_in_use(&self.config(layers))
    }

    fn config(&self, layers: &[String]) -> Evaluated {
        evaluated::from_texts(layers, &self.declared)
    }

    /// Per engine whose effective `auth` (the config's `engines.<engine>.auth`,
    /// else the engine's built-in source) reads the environment: present with
    /// the variable found, or missing with the fix. A credential that is
    /// optional (opencode's built-in provider keys, rulings 69 and 79) and
    /// not exported is a row too, not present and with no fix: its message
    /// says none is needed (the run is keyless), as doctor and `engine show`
    /// say. A login shared in place (`login`) and `none`
    /// have no row. A source that is a file alone has a `file` row, `via` its
    /// path, usable by the primary session and by no child (ruling 53), with
    /// no `present` (ruling 65: nothing here looks at a file). Engines in
    /// name order. `layers` are the config files' texts, lowest first.
    pub fn status(&self, layers: &[String]) -> Vec<Row> {
        let config = self.config(layers);
        needs(
            &config,
            &self
                .declared
                .names()
                .into_iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
        .into_iter()
        .map(|need| {
            if let Some(file) = &need.file {
                return Row {
                    engine: need.engine.clone(),
                    mode: FILE.to_string(),
                    present: None,
                    vars: Vec::new(),
                    via: file.clone(),
                    message: file_only_message(&need.engine),
                    remedy: remedy(&need),
                    usable_by: PRIMARY.to_string(),
                };
            }
            let found = self.held(&need);
            if found.is_none() && !need.required {
                return Row {
                    engine: need.engine.clone(),
                    mode: TOKEN.to_string(),
                    present: Some(false),
                    vars: Vec::new(),
                    via: String::new(),
                    message: keyless_message(&need),
                    remedy: String::new(),
                    usable_by: String::new(),
                };
            }
            Row {
                engine: need.engine.clone(),
                mode: TOKEN.to_string(),
                present: Some(found.is_some()),
                vars: found.iter().cloned().collect(),
                remedy: if found.is_some() {
                    String::new()
                } else {
                    remedy(&need)
                },
                via: found.unwrap_or_default(),
                message: String::new(),
                usable_by: String::new(),
            }
        })
        .collect()
    }

    /// The spelling of the first of `vars` that is set non-empty, as the
    /// launch judges it (`run_application::credential::holds`): the name, else
    /// its carrier (`CTXLOOM_CHILD_<name>`, which a child's launch applies as the
    /// name; a session carries its token so, claude withholding its own).
    /// A name, never a value.
    ///
    /// A variable the config gives an entry is judged as a run resolves it
    /// (`env_template::Template::resolve` over [`Configured`]): an entry that
    /// does not resolve removes the variable from the child's environment
    /// whatever the starter exports under its name, and one that does gives
    /// it with nothing exported at all (`${file:}`, `${env:OTHER}`).
    fn held(&self, need: &Need) -> Option<String> {
        let world = Configured(&*self.env);
        run_ports::credential_set(&need.vars, |name| {
            match need.entries.iter().find(|entry| entry.variable == name) {
                Some(entry) => entry.template.resolve(&world).is_ok(),
                None => self.env.is_exported(name),
            }
        })
    }

    /// Whether the credential the delegated agents authenticate with is
    /// exported, by the effective `engines.<engine>.auth` of each engine the
    /// agents use (`layers` as for [`Auth::status`]). Never its value.
    pub fn agent_token_exported(&self, layers: &[String]) -> bool {
        let config = self.config(layers);
        needs(&config, &engines::engines_in_use(&config))
            .iter()
            .filter(|need| need.required && need.file.is_none())
            .all(|need| self.held(&need).is_some())
    }

    /// The engines the delegated agents use whose effective `auth` is a file
    /// alone (owner ruling 64): no child of theirs can authenticate, which
    /// init warns of, in the words a child's run is refused with
    /// (`runs-file-only-credential` and its fix). `layers` as for
    /// [`Auth::status`].
    pub fn file_only(&self, layers: &[String]) -> Vec<FileOnly> {
        let config = self.config(layers);
        needs(&config, &engines::engines_in_use(&config))
            .into_iter()
            .filter(|need| need.file.is_some())
            .map(|need| file_only(&need.engine))
            .collect()
    }

    /// For each of `engines` whose effective `auth` reads the environment
    /// (each once), whether it could authenticate a run. `login` and `none`
    /// read nothing from the environment. `layers` as for [`Auth::status`].
    pub fn needed(&self, engines: &[String], layers: &[String]) -> Vec<Verdict> {
        let config = self.config(layers);
        needs(&config, engines)
            .into_iter()
            .map(|need| {
                let exported = self.held(&need).is_some();
                let keyless = need.file.is_none() && !need.required && !exported;
                let ready = need.file.is_some() || !need.required || exported;
                let signs_in = (!ready).then_some(need.login).flatten();
                Verdict {
                    ready,
                    mode: if need.file.is_some() { FILE } else { TOKEN },
                    message: if need.file.is_some() {
                        file_only_message(&need.engine)
                    } else if keyless {
                        keyless_message(&need)
                    } else if let Some(login) = signs_in {
                        children_only_message(&need, login)
                    } else {
                        String::new()
                    },
                    remedy: if signs_in.is_some() {
                        child_remedy(&need)
                    } else {
                        remedy(&need)
                    },
                    primary_only: need.file.is_some(),
                    keyless,
                    primary_signs_in: signs_in.is_some(),
                    vars: need.vars,
                    engine: need.engine,
                }
            })
            .collect()
    }
}

/// What a run's templates are resolved over, as far as init can know it with no
/// value in hand: an exported variable counts as set, a `${file:}` as a file a
/// run reads (its absence refuses the run, by path, rather than silently
/// leaving the child without), and what ctxloom provides as provided. The
/// project's `.env` counts as unread: it is held back until the project is
/// trusted, so a credential only it carries is not promised.
struct Configured<'a>(&'a (dyn ExportedVars + Send + Sync));

impl Lookup for Configured<'_> {
    fn env(&self, name: &str) -> Option<String> {
        self.0.is_exported(name).then(|| PRESENT.to_string())
    }

    fn dotenv(&self, _: &str) -> Option<String> {
        None
    }

    fn file(&self, _: &str) -> Option<String> {
        Some(PRESENT.to_string())
    }

    fn ctxloom(&self, _: Ctx) -> Option<String> {
        Some(PRESENT.to_string())
    }
}

/// A stand-in for a value: only whether one is there is ever asked.
const PRESENT: &str = "present";

/// The engines among `wanted` (each once, in name order) whose source is
/// variables, with what it takes to satisfy each.
fn needs(config: &Evaluated, wanted: &[String]) -> Vec<Need> {
    let mut names: Vec<&String> = wanted.iter().collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter_map(|engine| {
            // A source the schema refuses is the loader's to report.
            let settings = engines::engine_settings(config, engine).ok()?;
            let source = settings.auth;
            // A file is only the human's own primary session's credential: a
            // source with no variable has nothing to look for in the
            // environment a child is given.
            let builtin = source.is_default();
            let engines::AuthSource::Credential { env, file } = source.value else {
                return None;
            };
            // The built-in source, said or spelled `token`, shares the
            // engine's own login with the primary; a configured one shares
            // only the file it names.
            let login = if builtin || says_default_type(config, engine, settings.auth_use.as_ref())
            {
                Some(Login::Engine)
            } else {
                file.as_ref().map(|_| Login::File)
            };
            // A file alone serves the primary session and no child (ruling
            // 53): its row says so.
            if env.is_empty() {
                return file.map(|file| Need {
                    engine: engine.clone(),
                    required: true,
                    vars: Vec::new(),
                    entries: Vec::new(),
                    builtin,
                    file: Some(file),
                    login: None,
                });
            }
            Some(Need {
                engine: engine.clone(),
                required: !builtin || engines::AuthSource::required(engine),
                vars: env,
                entries: settings.env_entries,
                builtin,
                file: None,
                login,
            })
        })
        .collect()
}

/// Whether the credential type in force is the engine's declared default (the
/// old `auth: token`), which shares the engine's own login with the primary.
fn says_default_type(
    config: &Evaluated,
    engine: &str,
    selected: Option<&engines::Sourced<String>>,
) -> bool {
    selected.is_some_and(|kind| {
        config
            .declared()
            .engine(engine)
            .and_then(|declared| declared.default_auth())
            == Some(kind.value.as_str())
    })
}

/// What a missing variable means when the primary signs in without it: a
/// child's run is refused, in the refusal's words (`runs-no-credential`,
/// ruling 81), and the primary is not.
// DRAFT text (owner ruling 2026-11-19): the clause after the refusal.
fn children_only_message(need: &Need, login: Login) -> String {
    let refused = runs::RunRejection::NoCredential {
        engine: need.engine.clone(),
        variables: need.vars.join(", "),
    };
    let refused = InRunsWords(&refused).to_string();
    let engine = need.engine.clone();
    note::said(&match login {
        Login::Engine => Note::PrimarySignsInEngine { refused, engine },
        Login::File => Note::PrimarySignsInFile { refused, engine },
    })
}

/// What a child needs when the primary signs in without it: one of the
/// source's variables, or another named in `engines.<engine>.auth.<type>.env`.
// DRAFT text (owner ruling 2026-11-19).
fn child_remedy(need: &Need) -> String {
    let claude =
        need.engine == "claude-code" && need.vars.iter().any(|v| v == "CLAUDE_CODE_OAUTH_TOKEN");
    let engine = need.engine.clone();
    note::said(&match (need.vars.as_slice(), claude) {
        ([only], false) => Note::ChildRemedyOne {
            variable: only.clone(),
            engine,
        },
        ([only], true) => Note::ChildRemedyOneClaude {
            variable: only.clone(),
            engine,
        },
        (many, false) => Note::ChildRemedyMany {
            variables: many.join(", "),
            engine,
        },
        (many, true) => Note::ChildRemedyManyClaude {
            variables: many.join(", "),
            engine,
        },
    })
}

/// `d` in the runs catalog's en-US words: the wording a child's run is
/// refused with, so doctor, `doctor --check credentials` and init say what the run says
/// (owner ruling 81).
struct InRunsWords<'a>(&'a dyn Diagnostic);

impl fmt::Display for InRunsWords<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::catalog::render(RUNS_EN_US.1, self.0, f)
    }
}

/// The fix of a diagnostic: its `<code>-fix` message, with its args.
#[derive(Debug)]
struct FixOf<'a>(&'a FileOnly, String);

impl fmt::Display for FixOf<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for FixOf<'_> {
    fn code(&self) -> &str {
        &self.1
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        self.0.args()
    }
}

/// `runs-file-only-credential` of `engine`, naming the variables its adapter accepts.
fn file_only(engine: &str) -> FileOnly {
    FileOnly::new(engine, engines::accepted_variables(engine))
}

/// What a source that is a file alone means, in the refusal's words.
fn file_only_message(engine: &str) -> String {
    InRunsWords(&file_only(engine)).to_string()
}

/// What is said of an engine whose variables are optional and none is
/// exported: it needs none, and runs keyless (rulings 69, 79).
fn keyless_message(need: &Need) -> String {
    note::said(&Note::Keyless {
        variables: need.vars.join(", "),
        engine: need.engine.clone(),
    })
}

/// What to do about a credential that is not exported.
fn remedy(need: &Need) -> String {
    if need.file.is_some() {
        // The refusal's own fix (ruling 81).
        let warned = file_only(&need.engine);
        let fix = FixOf(&warned, format!("{}-fix", warned.code()));
        return InRunsWords(&fix).to_string();
    }
    if need.engine == "claude-code" && need.builtin {
        return note::said(&Note::ClaudeRemedy);
    }
    note::said(&Note::Export {
        variables: need.vars.join(" or "),
    })
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
