//! THE one launch (T10): [`launch_of`] makes every engine process ctxloom
//! starts into a [`Launch`], in one order, for every kind alike (a one-shot's
//! turn, the terminal session, a hosted child):
//!
//! 1. the launch is set up ([`set_up_launch`]: its workspace, its session
//!    home, `CTXLOOM_ROOT`);
//! 2. the engine builds its command: the terminal's
//!    ([`Engine::drive_interactive`]), a turn's ([`Engine::drive_turn`]; a
//!    one-shot, owner ruling s4-Q8), or a child's ([`ChildEngine::command`]);
//! 3. the engine's environment templates (`engines.<e>.env`, owner ruling
//!    2026-11-27) are applied over it, never over a name ctxloom set (ruling
//!    78b);
//! 4. its program is found on its own `PATH` (PATHEXT's on Windows);
//! 5. a batch file's arguments are checked (std will not hand cmd.exe a line
//!    break);
//! 6. the complete command is measured against the platform's command line.
//!
//! A step that refuses ends the launch there: nothing after it is done, and
//! nothing is started. The launch's caller starts what it answers, exactly
//! as it is: the launcher a turn or the terminal (`RunnerLauncher::start`),
//! the daemon a child (`ChildEngine::start`).

use std::collections::BTreeMap;
use std::fmt;

use coded_diagnostic::{Diagnostic, Report};
use isolation_ports::Workspaces;
use run_ports::{
    ChildEngine, ChildPermissions, ChildSpec, Engine, EngineSettings, Ignored, Launch, LaunchAt,
    LaunchKind, LeftOut, ProgramNotFound, SessionRecords, Stdio, TurnCommand, TurnRequest,
};

use crate::home::{set_up_launch, LaunchSetUp, LaunchSetup};
use crate::workspace::Placement;
use crate::LaunchError;

/// What a launch is made from: which run it starts and how, its setup, and
/// what its engine's command is built with.
#[derive(Clone, PartialEq, Eq)]
pub struct LaunchRequest {
    pub at: LaunchAt,
    pub kind: LaunchKind,
    pub setup: LaunchSetup,
    /// A one-shot's prompt (on its turn's stdin), or the terminal's opening
    /// one (on its command line); a child's is none (it is sent messages).
    pub prompt: String,
    /// The engine's own session the launch resumes; none, it starts one.
    pub resume: Option<String>,
    /// A child's new conversation's native id (D17a); never with `resume`.
    pub session_id: Option<String>,
    /// The user's own home, as the composition root resolved it once.
    pub user_home: Option<String>,
    /// The model; empty names none.
    pub model: String,
    /// The effort level; empty names none.
    pub effort: String,
    /// How the config says the engine is run.
    pub settings: EngineSettings,
    /// The project's `.env` as the plan found it, for the templates that read it.
    pub dotenv: run_ports::ProjectDotenv,
    /// How a child's permission requests are answered.
    pub child_permissions: ChildPermissions,
    /// The session's lock its starter takes; empty names none.
    pub session_lock: String,
}

impl fmt::Debug for LaunchRequest {
    /// The environment's names alone (the setup's own `Debug`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchRequest")
            .field("at", &self.at)
            .field("kind", &self.kind)
            .field("setup", &self.setup)
            .field("prompt", &self.prompt)
            .field("resume", &self.resume)
            .field("session_id", &self.session_id)
            .field("user_home", &self.user_home)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("settings", &self.settings)
            .field("dotenv", &self.dotenv)
            .field("child_permissions", &self.child_permissions)
            .field("session_lock", &self.session_lock)
            .finish()
    }
}

/// The engine a launch is made for: its `Engine` (the home it prepares, a
/// turn's and the terminal's command) and, for a child, its child half.
#[derive(Clone, Copy)]
pub struct LaunchEngines<'a> {
    pub engine: &'a dyn Engine,
    pub child: Option<&'a dyn ChildEngine>,
}

/// Where a launch's program is looked for (`RunnerLauncher::find_program`):
/// the file it is spawned as, or why it is on no directory of its `PATH`.
pub type FindProgram<'a> = &'a dyn Fn(&TurnCommand) -> Result<String, ProgramNotFound>;

/// A launch made: the launch, where its engine was placed (the checkout its
/// run releases), and, for a child, the spec its engine converses by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchMade {
    pub launch: Launch,
    pub placed: Option<Placement>,
    pub child: Option<ChildSpec>,
}

/// Why a launch's making started nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotLaunched {
    /// Its words: a home that could not be written, a command the engine
    /// would not build.
    Failed(Report),
    /// The program is on no directory of the command's PATH.
    ProgramNotFound(ProgramNotFound),
    /// A batch file's argument std will not pass.
    BatchArguments(run_ports::BatchArguments),
    /// The command is too long for the platform.
    TooLong(run_ports::CommandTooLong),
}

impl NotLaunched {
    /// The refusal as the diagnostic it is, for the end that records its
    /// code and args.
    pub fn cause(&self) -> &dyn Diagnostic {
        match self {
            NotLaunched::Failed(report) => report,
            NotLaunched::ProgramNotFound(missing) => missing,
            NotLaunched::BatchArguments(refusal) => refusal,
            NotLaunched::TooLong(refusal) => refusal,
        }
    }
}

impl fmt::Display for NotLaunched {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotLaunched::Failed(report) => report.fmt(f),
            NotLaunched::ProgramNotFound(missing) => missing.fmt(f),
            NotLaunched::BatchArguments(refusal) => refusal.fmt(f),
            NotLaunched::TooLong(refusal) => refusal.fmt(f),
        }
    }
}

/// A launch that started nothing: why, and what its steps before the
/// refusal said (the placement its run still releases, the settings left
/// out, the env entries ignored).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unprepared {
    pub why: NotLaunched,
    pub placed: Option<Placement>,
    pub left_out: Vec<LeftOut>,
    pub ignored: Vec<Ignored>,
}

impl Unprepared {
    fn at_setup(detail: Report) -> Box<Unprepared> {
        Box::new(Unprepared {
            why: NotLaunched::Failed(detail),
            placed: None,
            left_out: Vec::new(),
            ignored: Vec::new(),
        })
    }
}

/// Make `request` into its launch on `engines`, in the one order (the
/// module's): set up, the engine's command, the env entries, the program found
/// by `find`, the batch check and the length check for `os` (an empty `os`
/// measures nothing). Its error is why nothing can start.
pub fn launch_of(
    engines: LaunchEngines<'_>,
    find: FindProgram<'_>,
    records: &mut dyn SessionRecords,
    workspaces: Option<&dyn Workspaces>,
    request: &LaunchRequest,
    os: &str,
) -> Result<LaunchMade, Box<Unprepared>> {
    // 1. Set up: the one session-setup path (owner, 2026-11-12).
    let mut set_up = set_up_launch(engines.engine, records, workspaces, &request.setup)
        .map_err(Unprepared::at_setup)?;
    give_tool_homes(&mut set_up, request);
    let refused = |ignored: Vec<Ignored>, why| {
        Box::new(Unprepared {
            why,
            placed: set_up.placed.clone(),
            left_out: set_up.home.left_out.clone(),
            ignored,
        })
    };
    // 2. The engine's command, as the kind is driven.
    let (mut command, stdio, child) = match drive(engines, request, &set_up) {
        Ok(driven) => driven,
        Err(detail) => return Err(refused(Vec::new(), NotLaunched::Failed(detail))),
    };
    // 3. The engine's environment, from its templates (and 3b, the credentials
    // a session carried).
    let ignored = environment_of(engines, request, &set_up, &mut command.env);
    // 4. The program is found on the command's own PATH, by the names the
    // host looks it up by (PATHEXT's on Windows, which std's spawn does not
    // try), and the file found is what is spawned.
    command.program = match find(&command) {
        Ok(program) => program,
        Err(missing) => return Err(refused(ignored, NotLaunched::ProgramNotFound(missing))),
    };
    // 5. A batch file (an npm `claude.cmd`) is run through cmd.exe, which std
    // will not hand an argument of more than one line.
    if let Err(refusal) = run_ports::check_batch_arguments(os, &command) {
        return Err(refused(ignored, NotLaunched::BatchArguments(refusal)));
    }
    // 6. The command is complete: measured against the platform's command
    // line (the terminal's opening prompt is on it).
    if let Err(refusal) = run_ports::check_command_line(os, &command) {
        return Err(refused(ignored, NotLaunched::TooLong(refusal)));
    }
    let left_out = set_up.home.left_out.clone();
    let secret_files = secret_files_of(request, &ignored);
    let launch = Launch {
        at: request.at.clone(),
        secret_files,
        host_ports: request.settings.host_ports.clone(),
        session_home: set_up.home.home.clone(),
        session_lock: request.session_lock.clone(),
        ignored,
        left_out,
        ..Launch::new(request.kind, engines.engine.name(), stdio, command)
    };
    Ok(LaunchMade {
        launch,
        placed: set_up.placed,
        child,
    })
}

/// Steps 3 and 3b: the command's environment `env`, as the engine built it,
/// made the launch's: its templates applied over it (never over a name ctxloom
/// set), and the credentials a session carried given. What it said of it, by names.
fn environment_of(
    engines: LaunchEngines<'_>,
    request: &LaunchRequest,
    set_up: &LaunchSetUp,
    env: &mut BTreeMap<String, String>,
) -> Vec<Ignored> {
    // 3. The engine's environment templates are applied over what the
    // engine chose, never over a name ctxloom set for it (ruling 78b): the
    // adapter's computed names, derived from the command, and the run's own.
    let caller = &request.setup.env;
    let owned = run_ports::owned_names(caller, env, &set_up.owned);
    // A name the run owns is never taken from the project's file, the
    // `CTXLOOM_*` names included (a reference to one is unset).
    let dotenv: Option<BTreeMap<String, String>> = request.dotenv.entries().map(|file| {
        file.iter()
            .filter(|(name, _)| !owned.contains(*name) && !name.starts_with("CTXLOOM_"))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    });
    let session_home = (request.settings.session_home != run_ports::SessionHome::Host)
        .then_some(set_up.home.home.as_str());
    let world = env_template::World {
        caller,
        dotenv: dotenv.as_ref(),
        user_home: request.user_home.as_deref(),
        project_root: set_up.env.get(run_ports::ROOT_VARIABLE).map(String::as_str),
        session_home,
    };
    let said = run_ports::apply_env(
        &request.settings.env,
        &world,
        request.dotenv.view(),
        env,
        &owned,
    );
    // 3b. A child's launch is given the credential its terminal session
    // carried to it (`CTXLOOM_CHILD_<NAME>`, the run's own spelling, set only
    // for the engine's child-credential names): the MCP server claude starts
    // for the session, which holds no token of claude's own, handed it on, so
    // a child it launches is judged and given the credential. The human's
    // terminal session, on the other hand, offers the variables it holds to
    // what it starts. Never the primary-only token.
    let policy = request.settings.credentials(engines.engine.credentials());
    if request.kind == LaunchKind::Terminal {
        let names: Vec<&str> = policy.child_env.iter().map(String::as_str).collect();
        for (carrier, value) in run_ports::carriers_for(caller, &names) {
            env.entry(carrier).or_insert(value);
        }
    } else {
        env.retain(|name, _| !name.starts_with(run_ports::CARRIER_PREFIX));
        for (name, value) in run_ports::carried(caller, &policy.child_env) {
            if !owned.contains(&name) {
                env.entry(name).or_insert(value);
            }
        }
    }
    said
}

/// The variables whose whole value is a secret file, with their files on the
/// host (`~/` the user's home): the entries that resolved (not left out
/// unset, not a name the run owns) from a template that is one `${file:PATH}`.
/// A container mounts each file where the variable's name says; the value is
/// still in the command's environment for a host launch.
fn secret_files_of(request: &LaunchRequest, ignored: &[Ignored]) -> Vec<run_ports::SecretFile> {
    request
        .settings
        .env
        .iter()
        .filter_map(|entry| {
            let path = entry.template.sole_file()?;
            let left_out = ignored.iter().any(|said| match said {
                Ignored::Owned { variable } | Ignored::Unset { variable, .. } => {
                    *variable == entry.variable
                }
                Ignored::UntrustedDotenv | Ignored::DataDirSetAside { .. } => false,
            });
            let host = match path.strip_prefix("~/") {
                Some(rest) => format!(
                    "{}/{rest}",
                    request.user_home.as_deref()?.trim_end_matches('/')
                ),
                None => path.to_string(),
            };
            (!left_out).then(|| run_ports::SecretFile {
                variable: entry.variable.clone(),
                path: host,
            })
        })
        .collect()
}

/// The engine's HOME is its session home (owner ruling 112), so a tool that
/// finds its data through HOME (rustup, cargo, npm) would start from nothing
/// in every session. The launch names their real locations to the engine
/// (`run_ports::tool_homes`: the user's own variable, else the tool's default
/// under her home) and owns the names, so no environment entry replaces them. Under
/// `session_home: host` the engine's HOME is hers and nothing is added.
fn give_tool_homes(set_up: &mut LaunchSetUp, request: &LaunchRequest) {
    if request.setup.home.session_home == run_ports::SessionHome::Host {
        return;
    }
    let homes = run_ports::tool_homes(&request.setup.env, request.user_home.as_deref());
    for (name, value) in homes {
        set_up.owned.push(name.clone());
        set_up.env.insert(name, value);
    }
}

/// Step 2: the engine's command for `request`'s kind, the protocol it
/// speaks, and a child's spec; or why the engine would not build it.
fn drive(
    engines: LaunchEngines<'_>,
    request: &LaunchRequest,
    set_up: &LaunchSetUp,
) -> Result<(TurnCommand, Stdio, Option<ChildSpec>), Report> {
    let turn = || TurnRequest {
        prompt: request.prompt.clone(),
        home: set_up.home.home.clone(),
        context_path: set_up.home.context_path.clone(),
        resume: request.resume.clone(),
        env: set_up.env.clone(),
        user_home: request.user_home.clone(),
        cwd: set_up.cwd.clone(),
        model: request.model.clone(),
        effort: request.effort.clone(),
        settings: request.settings.clone(),
        // ctxloom's server rides every launch with context (OD-38).
        approval_prompt: !request.setup.home.surfaces.0.no_context,
    };
    let engine = engines.engine;
    match request.kind {
        LaunchKind::Terminal => engine
            .drive_interactive(&turn())
            .map(|command| (command, Stdio::Inherit, None))
            .map_err(|e| Report::of(&e)),
        LaunchKind::OneShot => engine
            .drive_turn(&turn())
            .map(|command| (command, Stdio::Piped, None))
            .map_err(|e| Report::of(&e)),
        LaunchKind::Child => {
            let child = engines.child.ok_or_else(|| {
                Report::of(&LaunchError::NoChildHost {
                    engine: engine.name().to_string(),
                })
            })?;
            let spec = ChildSpec {
                home: set_up.home.home.clone(),
                context_path: set_up.home.context_path.clone(),
                env: set_up.env.clone(),
                user_home: request.user_home.clone(),
                cwd: set_up.cwd.clone(),
                model: request.model.clone(),
                effort: request.effort.clone(),
                settings: request.settings.clone(),
                resume: request.resume.clone(),
                session_id: request.session_id.clone(),
                permissions: request.child_permissions,
            };
            let command = child.command(&spec).map_err(|e| Report::of(&e))?;
            Ok((command, child.stdio(), Some(spec)))
        }
        LaunchKind::Editor => Err(Report::of(&LaunchError::NoEditor {
            engine: engine.name().to_string(),
        })),
    }
}

#[cfg(test)]
#[path = "launch.test.rs"]
mod tests;
