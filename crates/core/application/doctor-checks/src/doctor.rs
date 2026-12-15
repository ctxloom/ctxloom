//! The use case: read the files the checks need through the ports and run
//! the checks.

use std::path::Path;
use std::sync::Arc;

use auth_application::Auth;
use ctxloom_ports::{
    ConfigFiles, Executables, ForeignWorktrees, GitIdentity, Scope, Source, UserFiles,
};
use library_application::{AgentLosses, AgentUnresolved};
use run_ports::HeldFacts;
use serde::Serialize;

use crate::checks::{self, Check, Status};
use crate::dead_letters::DeadLetterFinding;
use crate::hooks;

/// The report: every check, in order.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Report {
    pub checks: Vec<Check>,
}

impl Report {
    /// Whether any row failed: the one finding that makes doctor exit 48 (refused).
    pub fn failed(&self) -> bool {
        self.checks.iter().any(|c| c.status == Status::Fail)
    }
}

/// The doctor, over the ports it reads.
pub struct Doctor {
    config: Arc<dyn ConfigFiles>,
    files: Arc<dyn UserFiles>,
    executables: Arc<dyn Executables>,
    identity: Arc<dyn GitIdentity>,
    auth: Auth,
    /// The user's own `HOME`, where her engine files are (never ctxloom's
    /// home, which `CTXLOOM_DATA_DIR` may put elsewhere); none when unset, and
    /// then none of her files is read.
    user_home: Option<String>,
    version: String,
    /// The running binary's file name (owner ruling 163): a hook or server
    /// entry running it is ctxloom's, as one running `ctxloom` is.
    program: String,
    /// What each agent's engine cannot carry of its profiles, asked when the
    /// report is made; none asked, none.
    losses: Option<Box<dyn Fn() -> Vec<AgentLosses>>>,
    /// The agents whose run would be refused as planned, asked when the
    /// report is made; none asked, none.
    unresolved: Option<Box<dyn Fn() -> Vec<AgentUnresolved>>>,
    /// The project's worktrees ctxloom did not create; none wired, no row.
    worktrees: Option<Arc<dyn ForeignWorktrees>>,
    /// The items whose distilled form is stale (T30, S51), asked when the
    /// report is made; none wired, no row.
    stale: Option<Box<dyn Fn() -> Vec<String>>>,
    /// The enabled registered companions, each asked for its loadout through
    /// the library's one probe, when the report is made; none wired, no row.
    companions: Option<CompanionsAsked>,
    /// This home's holds (s4-Q14, H4), judged by this ctxloom's stamp at an
    /// instant; none wired, no row.
    holds: Option<Holds>,
    /// What the supervisor's broker (a nats-server beside ctxloom) is,
    /// asked when the report is made; none wired, no row.
    broker: Option<Box<dyn Fn() -> checks::BrokerFindings>>,
    /// What version the engine's binary is, asked when the report is made;
    /// none wired, no row.
    engine_version: Option<Box<dyn Fn() -> checks::EngineVersionFindings>>,
    /// The dead letters the kernel kept, surveyed when the report is made;
    /// none wired, no row.
    dead_letters: Option<DeadLettersAsked>,
}

/// Surveys the dead letters the store keeps, or says why it cannot.
pub type DeadLettersAsked = Box<dyn Fn() -> Result<Vec<DeadLetterFinding>, String>>;

/// The holds doctor reports: the port, this ctxloom's stamp, and now
/// (seconds since the epoch).
struct Holds {
    held: Arc<dyn HeldFacts>,
    own: String,
    now: i64,
}

/// Asks the enabled registered companions for their loadouts: what
/// answered, and what was noticed of the rest.
pub type CompanionsAsked =
    Box<dyn Fn() -> library_application::Outcome<Vec<library_application::CompanionInit>>>;

impl Doctor {
    pub fn new(
        config: Arc<dyn ConfigFiles>,
        files: Arc<dyn UserFiles>,
        executables: Arc<dyn Executables>,
        identity: Arc<dyn GitIdentity>,
        auth: Auth,
        user_home: Option<&str>,
        version: &str,
    ) -> Doctor {
        Doctor {
            config,
            files,
            executables,
            identity,
            auth,
            user_home: user_home.map(str::to_string),
            version: version.to_string(),
            program: "ctxloom".to_string(),
            losses: None,
            unresolved: None,
            worktrees: None,
            stale: None,
            companions: None,
            holds: None,
            broker: None,
            engine_version: None,
            dead_letters: None,
        }
    }

    /// This doctor, reporting what `held` holds, judged by this ctxloom's
    /// stamp `own` (the one a command flushes as) at `now`, seconds since
    /// the epoch (s4-Q14, H4).
    pub fn reporting_holds(self, held: Arc<dyn HeldFacts>, own: &str, now: i64) -> Doctor {
        Doctor {
            holds: Some(Holds {
                held,
                own: own.to_string(),
                now,
            }),
            ..self
        }
    }

    /// This doctor, surveying the dead letters through `ask`.
    pub fn reporting_dead_letters(self, ask: DeadLettersAsked) -> Doctor {
        Doctor {
            dead_letters: Some(ask),
            ..self
        }
    }

    /// This doctor, asking `ask` what version the engine's binary is.
    pub fn reporting_engine_version(
        self,
        ask: Box<dyn Fn() -> checks::EngineVersionFindings>,
    ) -> Doctor {
        Doctor {
            engine_version: Some(ask),
            ..self
        }
    }

    /// This doctor, asking `broker` what the supervisor's nats-server is.
    pub fn reporting_broker(self, broker: Box<dyn Fn() -> checks::BrokerFindings>) -> Doctor {
        Doctor {
            broker: Some(broker),
            ..self
        }
    }

    /// This doctor, asking the registered companions for their loadouts
    /// (each enabled one is run: only a registered name ever is).
    pub fn reporting_companions(self, companions: CompanionsAsked) -> Doctor {
        Doctor {
            companions: Some(companions),
            ..self
        }
    }

    /// This doctor, reporting the project's worktrees ctxloom did not create
    /// as `worktrees` lists them (j001300).
    pub fn reporting_worktrees(self, worktrees: Arc<dyn ForeignWorktrees>) -> Doctor {
        Doctor {
            worktrees: Some(worktrees),
            ..self
        }
    }

    /// This doctor, asking `losses` what each agent's engine cannot carry of
    /// its profiles (the library's capability-loss report).
    pub fn reporting_losses(self, losses: Box<dyn Fn() -> Vec<AgentLosses>>) -> Doctor {
        Doctor {
            losses: Some(losses),
            ..self
        }
    }

    /// This doctor, asking `unresolved` which agents' runs would be refused
    /// as planned (the library's, for `agents-resolve`).
    pub fn reporting_unresolved(self, unresolved: Box<dyn Fn() -> Vec<AgentUnresolved>>) -> Doctor {
        Doctor {
            unresolved: Some(unresolved),
            ..self
        }
    }

    /// This doctor, asking `stale` which items' distilled forms no longer
    /// match their sources (S51), for a row of its own.
    pub fn reporting_stale_distilled(self, stale: Box<dyn Fn() -> Vec<String>>) -> Doctor {
        Doctor {
            stale: Some(stale),
            ..self
        }
    }

    /// This doctor, reading an entry that runs `program` (the running
    /// binary's file name, as the composition root resolved it) as
    /// ctxloom's, besides one that runs `ctxloom`.
    pub fn calling(self, program: &str) -> Doctor {
        Doctor {
            program: program.to_string(),
            ..self
        }
    }

    /// The project's root: the directory holding its `.ctxloom`; none when
    /// there is no project.
    fn root(&self) -> Option<String> {
        match self.config.source() {
            Source::Project => Path::new(&self.config.app_dir())
                .parent()
                .map(|p| p.display().to_string()),
            Source::Home => None,
        }
    }

    /// The text of the file at `path`; none where it is absent or unreadable.
    fn text(&self, path: &str) -> Option<String> {
        match self.files.exists(path) {
            Ok(true) => String::from_utf8(self.files.read_file(path).ok()?).ok(),
            _ => None,
        }
    }

    /// The settings files the engine reads, as `(shown path, text)` where
    /// they are there.
    fn present(&self, candidates: &[(String, String)]) -> Vec<(String, String)> {
        candidates
            .iter()
            .filter_map(|(shown, path)| Some((shown.clone(), self.text(path)?)))
            .collect()
    }

    /// `(shown, path)` of the engine's settings files: the project's, then
    /// the user's.
    fn settings_paths(&self) -> Vec<(String, String)> {
        let mut paths = Vec::new();
        if let Some(root) = self.root() {
            for name in [".claude/settings.json", ".claude/settings.local.json"] {
                paths.push((name.to_string(), format!("{root}/{name}")));
            }
        }
        if let Some(home) = &self.user_home {
            paths.push((
                "~/.claude/settings.json".to_string(),
                format!("{home}/.claude/settings.json"),
            ));
        }
        paths
    }

    /// The report; with `deps_only`, the machine-capability probes alone
    /// (true or false whether anything is configured).
    pub fn report(&self, deps_only: bool) -> Report {
        let git = self.executables.find("git").is_some();
        let deps = checks::deps(git, git && self.identity.is_known());
        if deps_only {
            return Report { checks: vec![deps] };
        }
        let config = self
            .config
            .layer(Scope::Project)
            .ok()
            .flatten()
            .map(|layer| layer.text);
        let layers = self.layer_texts();
        let settings = self.present(&self.settings_paths());
        let mut stale = Vec::new();
        for (file, text) in &settings {
            stale.extend(
                hooks::stale(text, &self.program)
                    .into_iter()
                    .map(|s| (file.clone(), s)),
            );
        }
        let root = self.root();
        let gitignore = root
            .as_ref()
            .and_then(|root| self.text(&format!("{root}/.gitignore")));
        // Only a project has private state for git to see.
        let unignored = match &root {
            Some(root) => library::write::scaffold::unignored_private_state(
                gitignore.as_deref(),
                self.text(&format!("{root}/.ctxloom/.gitignore")).as_deref(),
            ),
            None => Vec::new(),
        };
        let refused = self.refusal();
        let mut report = Report {
            checks: vec![
                checks::setup_marker(
                    root.is_some(),
                    config.as_deref(),
                    refused.as_ref().map(|(m, f)| (m.as_str(), f.as_str())),
                ),
                deps,
                checks::agents(
                    config.as_deref(),
                    &self
                        .unresolved
                        .as_ref()
                        .map(|ask| ask())
                        .unwrap_or_default(),
                ),
                checks::credentials(&layers, &self.auth),
                checks::version(&self.version),
                checks::hooks(&settings, &self.program),
                checks::gitignore(gitignore.as_deref(), &unignored),
                checks::stale_hooks(&stale),
                checks::not_carried(&self.losses.as_ref().map(|ask| ask()).unwrap_or_default()),
                checks::ingestion(),
            ],
        };
        // The stale distilled forms' row, where it is asked, before the
        // stated limit (and the foreign worktrees' row).
        if let Some(stale) = &self.stale {
            let at = report.checks.len() - 1;
            report.checks.insert(at, checks::stale_distilled(&stale()));
        }
        if let Some(ask) = &self.companions {
            let at = report.checks.len() - 1;
            report.checks.insert(at, checks::companions(&ask()));
        }
        if let Some(ask) = &self.broker {
            let at = report.checks.len() - 1;
            report.checks.insert(at, checks::broker(&ask()));
        }
        if let Some(ask) = &self.engine_version {
            let at = report.checks.len() - 1;
            report.checks.insert(at, checks::engine_version(&ask()));
        }
        if let Some(holds) = &self.holds {
            let at = report.checks.len() - 1;
            report.checks.insert(
                at,
                crate::held::held_facts(&holds.held.survey(), &holds.own, holds.now),
            );
        }
        if let Some(ask) = &self.dead_letters {
            let at = report.checks.len() - 1;
            report
                .checks
                .insert(at, crate::dead_letters::dead_letters(&ask()));
        }
        if let Some(worktrees) = &self.worktrees {
            let listing = match &root {
                Some(root) => worktrees.foreign(root),
                None => ctxloom_ports::ForeignListing::NotARepository,
            };
            let at = report.checks.len() - 1;
            report
                .checks
                .insert(at, checks::foreign_worktrees(root.as_deref(), &listing));
        }
        report
    }

    /// What every run would refuse the config with, read as a run reads it
    /// (`library_application::load_config`): its en-US message and fix. A
    /// config that does not parse is the setup marker's own finding, a
    /// warning (the diagnosis goes on past it), so it is none here.
    fn refusal(&self) -> Option<(String, String)> {
        use coded_diagnostic::Diagnostic;
        let error = match library_application::load_config(
            self.config.as_ref(),
            &[],
            &client_args::Flags::default(),
            self.auth.declared(),
            &mut Vec::new(),
        ) {
            Ok(_) | Err(library_application::AppError::ConfigUnparsable { .. }) => return None,
            Err(error) => error,
        };
        let catalog = library_application::EN_US.1;
        let message = English(catalog, &error).to_string();
        let fix = English(
            catalog,
            &coded_diagnostic::Report::new(format!("{}-fix", error.code())),
        )
        .to_string();
        // A code with no fix in the catalog renders as the code itself.
        let fix = if fix.starts_with(error.code()) {
            String::new()
        } else {
            fix
        };
        Some((message, fix))
    }

    /// The config files' texts, lowest layer first; none where they cannot
    /// be read.
    pub fn layer_texts(&self) -> Vec<String> {
        self.config
            .layers()
            .map(|layers| layers.into_iter().map(|layer| layer.text).collect())
            .unwrap_or_default()
    }
}

/// A diagnostic in the en-US catalog `.0`.
struct English<'a>(&'a str, &'a dyn coded_diagnostic::Diagnostic);

impl std::fmt::Display for English<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::catalog::render(self.0, self.1, f)
    }
}
