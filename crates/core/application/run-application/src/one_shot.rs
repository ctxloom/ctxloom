//! The one-shot run: a prompt, one turn, the answer.
//!
//! In one process, in order: the library plans the run (the agent or profile,
//! the assembled context, the engine, the startup findings); the run's own
//! lock is taken (rulings 86, 92) and the run enqueued, its pre-launch checks
//! judged by the run itself; the project is told, a name claimed (never one
//! whose directory exists, defect 3) and the session minted; the session's
//! lock is taken for the run's life (defect 1); the launcher, caught up on
//! the store, finds it owed a runner, drives the engine for one turn (its
//! hooks deliver to the user's daemon, to the session the engine is told by
//! name, `CTXLOOM_SESSION`: no run serves a listener of its own, slice 4 U7)
//! and lets the run's lock go once the runner is started; the session is
//! told its incarnation ended (ruling 85); the run
//! is checked to have ended, and the answer is returned. Nothing is written
//! into the session's directory but its home (ruling 87a: the events are the
//! record). A plan that is refused, or a session that cannot be made, has
//! started no engine.

use std::collections::BTreeMap;
use std::sync::Arc;

use coded_diagnostic::Diagnostic;

use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Catalog, CommandBookExt, Failure, Payload, Processed, ReadStore, Store};
use client_args::Flags;
use client_args::RunRequest;
use library_application::{AppError as PlanError, FindingRow, Notice, Outcome, Previewed};
use ports::{Project, ProjectIdentity};
use run_launcher::{Launched, Launcher, Order, Outcome as Turn};
use run_ports::{Edge, LoginLinks, RunnerLauncher, SessionRecords};
use runs_application::{
    AppError as CoreError, EnqueueError, EnqueueRequest, Enqueued, Enqueuer, Evidence,
};
use sessions::{
    ClaimName, MintSession, NameClaimCommand, NameClaimEvent, Origin, ReleaseName, ResumeSession,
    SessionCommand, SessionEvent, SessionName, SessionRejection, SessionState, NAMES_DOMAIN,
    SESSION_DOMAIN,
};

use crate::credential::{credential_evidence, holds, share_login};
use crate::error::RunError;
use run_control::{Answer, Ended, OneShot};

/// What a command came to: its answer or its error, and what it noticed.
pub type Done<T> = run_control::Done<T, RunError>;

/// How many names are tried for a session before a taken one is the error.
const NAME_TRIES: usize = 3;

/// Why an incarnation ended (ruling 85, Go's causes): its engine ran and
/// exited, or its launch failed before that.
const LAUNCH_FAILED: &str = "launch-failed";

/// What a session is minted as, beside its place: who it is for, and the
/// title it is launched with.
#[derive(Clone, Copy)]
struct Minting<'a> {
    origin: Origin,
    title: Option<&'a str>,
}

/// Who a run's session is for: a person at a terminal (`Session`); ctxloom
/// itself, when the run is a titler or a distill, the purposes it mints for
/// its own use (`Internal`); else a person's non-interactive run (`Oneshot`).
fn origin_of(request: &OneShot, interactive: bool) -> Origin {
    match (interactive, &request.titling, &request.distill) {
        (true, ..) => Origin::Session,
        (false, Some(_), _) | (false, _, Some(_)) => Origin::Internal,
        (false, None, None) => Origin::Oneshot,
    }
}

/// The name an internal titler's session derives from what it is for: the
/// session it titles, the retitle it answers and its attempt. None for a
/// session that is not a titler's.
fn titler_harp(request: &OneShot) -> Option<String> {
    request.titling.as_ref().map(|title| {
        let retitle = match title.retitle.is_empty() {
            true => "auto",
            false => title.retitle.as_str(),
        };
        format!("title-{}-{retitle}-{}", title.session, title.attempt)
    })
}

/// This session's launch among those a step made.
fn ours(launched: Vec<Launched>, session: &str) -> Option<Launched> {
    launched
        .into_iter()
        .find(|l: &Launched| l.session == session)
}

/// What a launch said of itself: the environment it made (entries left out,
/// names not replaced, the `.env` held back) and the user
/// settings its home was not started from.
pub fn launch_notices(
    ignored: &[run_ports::Ignored],
    left_out: &[run_ports::LeftOut],
) -> Vec<Notice> {
    let mut notices: Vec<Notice> = ignored
        .iter()
        .map(crate::credential::ignored_notice)
        .collect();
    notices.extend(left_out.iter().map(|left_out| Notice::UserSettingsLeftOut {
        engine: left_out.engine.clone(),
        path: left_out.path.clone(),
    }));
    notices
}

/// The error of a session whose launch a step did not make.
fn not_ended(session: &str) -> RunError {
    RunError::NotEnded {
        run: session.to_string(),
    }
}

/// What the library plans a run with: its answer to `run --dry-run`.
pub trait Planner {
    fn plan(&self, flags: &Flags, request: &RunRequest) -> Outcome<Previewed>;
}

impl Planner for library_application::Library {
    fn plan(&self, flags: &Flags, request: &RunRequest) -> Outcome<Previewed> {
        self.dry_run(flags, request)
    }
}

/// The core the run is served by: its edge, and the store and catalog the
/// launcher and the recorder catch up from.
pub trait Core {
    type Edge: Edge;
    type Store: ReadStore + Store + Processed;

    fn edge(&self) -> Arc<Self::Edge>;
    fn store(&self) -> &Self::Store;
    fn catalog(&self) -> &Catalog;
}

/// Where the run is: the project's directory (the engine's) and the root of
/// the session output folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub project_dir: String,
    /// The harp the project was named with at its resolution (slice 2 M1),
    /// before any session of it is minted: a session's name, and so its
    /// stable id, is this and its own harp.
    pub project_harp: String,
    pub output_root: String,
    /// The directory of the running ctxloom binary, which leads an
    /// engine's `PATH` (the terminal's and a child's) so a hook's bare
    /// program (the binary's file name, owner ruling 163, which the
    /// composition root tells the engines) is it; empty when it could not be
    /// found.
    pub program_dir: String,
    /// The user's own home, as the composition root resolved it once (the
    /// platform's home variable: `HOME`, `USERPROFILE` on Windows); none when
    /// unset. Her login is found under it, and `session_home: host` gives it
    /// to the engine.
    pub user_home: Option<String>,
    /// The project's checkouts directory under ctxloom's home
    /// (`isolation_ports::worktrees_root`); each session's checkouts are
    /// `<worktrees>/<harp>`. Empty: none, and a worktree asked for is
    /// unavailable.
    pub worktrees: String,
}

/// The run use cases over their ports.
pub struct Runs<K: Core, L: RunnerLauncher, R: SessionRecords> {
    pub(crate) core: K,
    pub(crate) planner: Box<dyn Planner>,
    pub(crate) identity: Box<dyn ProjectIdentity>,
    pub(crate) harps: Box<dyn run_ports::SessionHarps>,
    pub(crate) enqueuer: Enqueuer<K::Edge>,
    pub(crate) launcher: Launcher<K::Edge, L, R>,
    pub(crate) dirs: Box<dyn SessionRecords>,
    pub(crate) sealing: Arc<dyn run_ports::Sealing>,
    /// The user's settings files, recorded as their stream's facts at each
    /// enqueue; none, no stream is touched and the spec names no sequence.
    pub(crate) settings: Option<Arc<dyn run_ports::SettingsFiles>>,
    pub(crate) place: Place,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) links: Box<dyn LoginLinks>,
    pub(crate) os: String,
    pub(crate) locks: Box<dyn session_ports::SessionLock>,
    pub(crate) git_user: Option<run_ports::GitUser>,
    /// Told once the run is placed (U4: the daemon that hosts a one-shot
    /// answers its client then); none, nobody is told.
    pub(crate) told: Option<Telling>,
    /// What the host noticed before the run was planned (a pull's notices):
    /// said first, among the run's own, and recorded with its end.
    pub(crate) prior: Vec<Notice>,
    /// Where the files a run's loadout names are read; none, the loadout
    /// holds the plan's names alone.
    pub(crate) loadouts: Option<Arc<dyn crate::LoadoutSource>>,
}

/// What is told where each run was placed ([`Runs::telling`]).
pub type Telling = Box<dyn FnMut(&Placement) + Send>;

/// Where a run was placed, once its run is enqueued, its session made and
/// its order placed, before its engine is launched: what the daemon that
/// hosts it tells its client (U4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placement {
    /// The run's root, as text.
    pub run: String,
    /// The session's stable id.
    pub session: String,
    /// The session's resource name (`projects/{project}/sessions/{harp}`).
    pub name: String,
    pub harp: String,
    pub engine: String,
    /// The agent the run was planned for (the plan's, else the default
    /// agent it took): what an ask of its engine names (step 8, D7).
    pub agent: String,
    /// Its engine's `approval_timeout`, as its plan read it: how long an
    /// ask of its engine waits (step 8, D7).
    pub approval_timeout: std::time::Duration,
    /// The human's terminal session: its asks are hers to answer at her
    /// terminal (S28), never routed.
    pub interactive: bool,
    /// What the run has said by now (its plan's, the sign-in's): the notices
    /// of a session told to its frontend before its terminal starts, which
    /// has no end the daemon can say them at.
    pub notices: Vec<daemon_proto::v1::Notice>,
}

/// The agent `plan` is for: the one it was asked for, else the default
/// agent it took; none, empty.
fn planned_agent(plan: &library_application::DryRun) -> String {
    [&plan.agent, &plan.settings_agent]
        .into_iter()
        .find(|a| !a.is_empty())
        .cloned()
        .unwrap_or_default()
}

/// A run made and enqueued, its order placed: the session, its name, the
/// engine and the run, and the session's lock, held for the run's life.
struct Started {
    session: String,
    harp: String,
    engine: String,
    run: Uuid,
    /// The session's incarnation the run is: 1 for a new session, the next
    /// for a resume (owner ruling 115).
    incarnation: u32,
    lock: session_ports::Held,
}

/// The run an end is recorded for.
struct Who<'a> {
    run: &'a Uuid,
    session: &'a str,
    incarnation: u32,
    harp: &'a str,
}

/// A session a run resumes (owner ruling 115): its id and name, its engine,
/// and the engine's own session the run hands it.
#[derive(Clone, Debug)]
struct Resume {
    session: String,
    harp: String,
    engine: String,
    native_id: String,
    /// The workspace axis it was minted on (none recorded: `none`).
    workspace: String,
}

/// The engine a run is on: the one asked for, else the plan's.
fn chosen_engine(plan: &library_application::DryRun, request: &OneShot) -> String {
    if request.engine.is_empty() {
        plan.engine.clone()
    } else {
        request.engine.clone()
    }
}

/// How the plan says `engine` is run, in the launch ports' terms. The plan is
/// asked for the engine the caller forces (`run --engine`, ruling 57), so it
/// resolved that engine's settings; a plan for another engine (a caller that
/// did not ask it) runs on the forced engine's built-ins.
pub(crate) fn settings_of(
    plan: &library_application::DryRun,
    engine: &str,
) -> run_ports::EngineSettings {
    if plan.engine != engine {
        return run_ports::EngineSettings::default();
    }
    let drive = &plan.drive;
    // The names an MCP server reads through `${env:..}` are the engine's to read
    // when it starts the server, from its own environment: they ride the launch
    // as pass-through entries, so they reach it (and are said by name when unset).
    let mut env = drive.env.clone();
    env.extend(run_ports::handed_on(&plan.surfaces, &drive.env));
    run_ports::EngineSettings {
        command: drive.command.clone(),
        session_home: if drive.session_home == "host" {
            run_ports::SessionHome::Host
        } else {
            run_ports::SessionHome::Session
        },
        auth: match (drive.auth.is_default(), &drive.auth.value) {
            // Nobody said: the engine's own source, as the adapter holds it.
            (true, _) => run_ports::AuthSetting::Builtin,
            (_, library_application::AuthSource::None) => run_ports::AuthSetting::None,
            (_, library_application::AuthSource::Login) => run_ports::AuthSetting::Login,
            (_, library_application::AuthSource::Credential { env, file }) => {
                run_ports::AuthSetting::Source {
                    env: env.clone(),
                    file: file.clone(),
                }
            }
        },
        env,
        // Read with the plan, once per launch and re-host (T21, OD-41).
        approval_timeout: drive.approval_timeout,
        host_ports: drive.host_ports.clone(),
    }
}

/// The plan without the MCP servers that read a credential variable the engine's auth setting
/// governs, and one notice for each server and name (R-env-ref-policy: a server's reference does
/// not widen the credential policy). The governed names are the engine's own (`base`) and those
/// the plan's resolved auth setting names (`auth: {source: {env: [..]}}`), whichever the setting
/// leaves in force.
pub(crate) fn withhold_governed(
    plan: &mut library_application::DryRun,
    engine: &str,
    base: run_ports::Credentials,
) -> Vec<run_ports::Withheld> {
    let policy = settings_of(plan, engine).credentials(base);
    let mut governed: Vec<String> = base
        .governed_env()
        .into_iter()
        .map(ToString::to_string)
        .collect();
    for name in policy.child_env.into_iter().chain(policy.primary_env) {
        if !governed.contains(&name) {
            governed.push(name);
        }
    }
    let (surfaces, withheld) =
        run_ports::without_governed(std::mem::take(&mut plan.surfaces), &governed);
    plan.surfaces = surfaces;
    withheld
}

/// The environment the engine will be given, for the variables its servers read: the caller's with
/// the plan's `env` entries resolved over it, as the launch resolves them (an entry whose
/// reference is unset removes its variable). What only the launch knows (the session home) is not
/// known here, and an entry reading it counts as unset.
pub(crate) fn effective_env(
    plan: &library_application::DryRun,
    engine: &str,
    caller: &BTreeMap<String, String>,
    user_home: Option<&str>,
    project_root: Option<&str>,
) -> BTreeMap<String, String> {
    let mut env = caller.clone();
    let dotenv = plan.dotenv.view();
    let loaded = plan.dotenv.entries();
    let world = run_ports::EnvWorld {
        caller,
        dotenv: loaded,
        user_home,
        project_root,
        session_home: None,
    };
    run_ports::apply_env(
        &settings_of(plan, engine).env,
        &world,
        dotenv,
        &mut env,
        &std::collections::BTreeSet::new(),
    );
    env
}

/// What a launch did not carry, and what it says of it.
pub(crate) struct Unfit {
    /// Every server left out and the variable that decided it: the grant says them.
    pub withheld: Vec<run_ports::Withheld>,
    /// What the launch says of them: its own notice for a governed credential, the engine's own
    /// words for a server the engine named.
    pub said: Vec<Notice>,
}

/// What the engine is asked of the servers: those it will not carry given the environment it will
/// receive ([`run_ports::Engine::withhold`]).
pub(crate) type AskEngine<'a> = dyn Fn(&[surface_ports::McpServer], &BTreeMap<String, String>) -> Vec<run_ports::ServerWithheld>
    + 'a;

/// The plan without the servers a launch does not carry: those reading a credential variable the
/// engine's auth setting governs, which the launch says itself ([`withheld_notice`]), and those
/// the engine itself names for the caller's `env` (`ask`, [`run_ports::Engine::withhold`]), which
/// it says in its own words.
pub(crate) fn withhold_unfit(
    plan: &mut library_application::DryRun,
    engine: &str,
    base: run_ports::Credentials,
    caller: &BTreeMap<String, String>,
    places: (Option<&str>, Option<&str>),
    ask: &AskEngine<'_>,
) -> Unfit {
    let mut withheld = withhold_governed(plan, engine, base);
    let env = effective_env(plan, engine, caller, places.0, places.1);
    let named = ask(&plan.surfaces.mcp, &env);
    plan.surfaces
        .mcp
        .retain(|server| !named.iter().any(|w| w.server == server.name));
    let mut said: Vec<Notice> = withheld.iter().map(withheld_notice).collect();
    for w in named {
        withheld.push(run_ports::Withheld {
            server: w.server,
            variable: w.variable,
        });
        said.push(Notice::Engine(w.advice));
    }
    Unfit { withheld, said }
}

/// What a launch says of a server it does not carry.
pub(crate) fn withheld_notice(withheld: &run_ports::Withheld) -> Notice {
    Notice::EnvServerWithheld {
        variable: withheld.variable.clone(),
        server: withheld.server.clone(),
    }
}

/// Everything [`Runs`] is made of.
pub struct Parts<K: Core, L: RunnerLauncher, R: SessionRecords> {
    pub core: K,
    pub planner: Box<dyn Planner>,
    pub identity: Box<dyn ProjectIdentity>,
    pub harps: Box<dyn run_ports::SessionHarps>,
    pub enqueuer: Enqueuer<K::Edge>,
    pub launcher: Launcher<K::Edge, L, R>,
    /// The session directories, asked whether a harp's exists (defect 3).
    pub dirs: Box<dyn SessionRecords>,
    /// Seals the secrets of a launch for the record (the environment's
    /// values, an MCP server's credentials); the launcher opens them.
    pub sealing: Arc<dyn run_ports::Sealing>,
    pub place: Place,
    /// The caller's environment, of which an engine passes on what it allows.
    pub env: BTreeMap<String, String>,
    /// The session directory's one link: the login the primary shares.
    pub links: Box<dyn LoginLinks>,
    /// The operating system's name (`std::env::consts::OS`), which says
    /// whether a login can be shared by a link at all.
    pub os: String,
    /// The session's liveness lock, which the run holds for its life
    /// (defect 1), so the session reads live to every other process.
    pub locks: Box<dyn session_ports::SessionLock>,
    /// The user's git identity in the project, which a session home is
    /// seeded with (owner ruling 112); none known, none is seeded.
    pub git_user: Option<run_ports::GitUser>,
}

impl<K, L, R> Runs<K, L, R>
where
    K: Core,
    L: RunnerLauncher,
    R: SessionRecords,
{
    pub fn new(parts: Parts<K, L, R>) -> Runs<K, L, R> {
        Runs {
            core: parts.core,
            planner: parts.planner,
            identity: parts.identity,
            harps: parts.harps,
            enqueuer: parts.enqueuer,
            launcher: parts.launcher,
            dirs: parts.dirs,
            sealing: parts.sealing,
            settings: None,
            place: parts.place,
            env: parts.env,
            links: parts.links,
            os: parts.os,
            locks: parts.locks,
            git_user: parts.git_user,
            told: None,
            prior: Vec::new(),
            loadouts: None,
        }
    }

    /// The use cases, the user's settings files recorded through `files` at
    /// each enqueue (owner ruling 2026-11-25: a stream of their own).
    #[must_use]
    pub fn observing_settings(mut self, files: Arc<dyn run_ports::SettingsFiles>) -> Runs<K, L, R> {
        self.settings = Some(files);
        self
    }

    /// The use cases, the files each run's loadout names read through
    /// `source`.
    #[must_use]
    pub fn sourcing(mut self, source: Arc<dyn crate::LoadoutSource>) -> Runs<K, L, R> {
        self.loadouts = Some(source);
        self
    }

    /// The use cases, telling `told` where each run was placed, once it is
    /// (U4: a hosted one-shot's daemon answers its client then).
    #[must_use]
    pub fn telling(mut self, told: Telling) -> Runs<K, L, R> {
        self.told = Some(told);
        self
    }

    /// The use cases, with `notices` the host said before the run: they head
    /// the run's own, recorded with its end.
    #[must_use]
    pub fn beside(mut self, notices: Vec<Notice>) -> Runs<K, L, R> {
        self.prior = notices;
        self
    }

    /// The core, every other part let go: the enqueuer's and the launcher's
    /// edges dropped with them, so what reaches the core's
    /// store afterwards is the core alone, and what its runtime still runs
    /// (ruling 131: the composition root closes the store once both are
    /// gone).
    pub fn into_core(self) -> K {
        self.core
    }

    /// `run --one-shot`: one turn on the prompt, and its answer.
    pub async fn one_shot(&mut self, flags: &Flags, request: &OneShot) -> Done<Answer> {
        let (request, resume) = match self.resolve(request).await {
            Ok(resolved) => resolved,
            Err(error) => return refused(error),
        };
        let request = &request;
        let (planned, seen) = self.plan(flags, request);
        let mut notices = std::mem::take(&mut self.prior);
        notices.extend(planned.notices);
        let result = match planned.result {
            Err(error) => Err(RunError::Plan(Box::new(error))),
            Ok(previewed) => {
                self.run((previewed, seen), request, resume, &mut notices)
                    .await
            }
        };
        Done {
            result,
            notices: std::mem::take(&mut notices),
        }
    }

    /// `run`: the human's session. The engine's command is given her terminal
    /// and the run ends when she leaves it; a prompt is optional, and opens the
    /// conversation when given.
    pub async fn interactive(&mut self, flags: &Flags, request: &OneShot) -> Done<Ended> {
        let (request, resume) = match self.resolve(request).await {
            Ok(resolved) => resolved,
            Err(error) => return refused(error),
        };
        let request = &request;
        let (planned, seen) = self.plan(flags, request);
        let mut notices = planned.notices;
        let result = match planned.result {
            Err(error) => Err(RunError::Plan(Box::new(error))),
            Ok(previewed) => {
                self.session((previewed, seen), request, resume, &mut notices)
                    .await
            }
        };
        Done {
            result,
            notices: std::mem::take(&mut notices),
        }
    }

    /// The request as it is planned, and the session it resumes, if it names
    /// one (owner ruling 115): planned on the session's own engine and
    /// workspace unless `--engine` or `--workspace` names one (the session's
    /// aggregate refuses another).
    async fn resolve(&mut self, request: &OneShot) -> Result<(OneShot, Option<Resume>), RunError> {
        if request.session.is_empty() {
            return Ok((request.clone(), None));
        }
        let resume = self.resumable(&request.session).await?;
        let mut request = request.clone();
        if request.engine.is_empty() {
            request.engine = resume.engine.clone();
            request.run.engine = resume.engine.clone();
        }
        // A resume works where its session worked (owner ruling
        // 2026-11-12); another `--workspace` is the session's to refuse.
        if request.run.workspace.is_empty() {
            request.run.workspace = resume.workspace.clone();
        }
        Ok((request, Some(resume)))
    }

    /// The session named `harp`, if it can be resumed as far as a read says:
    /// a name no session holds is `SessionUnknown`, a claimed name whose
    /// stream holds nothing (`session remove` destroyed it, its claim kept,
    /// ruling 94c) `SessionIsDestroyed`, and a session whose lock another
    /// process holds `SessionRunning`. Runs other processes left are swept
    /// first (the launcher's step: an owner found dead ends its incarnation,
    /// ruling 93), so a crashed session's open incarnation does not keep it.
    async fn resumable(&mut self, harp: &str) -> Result<Resume, RunError> {
        let refuse = RunError::Resume;
        self.launch().await?;
        self.identity.for_write(None).map_err(RunError::Project)?;
        let edge = self.core.edge();
        let failed = |e: &dyn std::fmt::Display| {
            RunError::Session(CoreError::Failed {
                reason: e.to_string(),
            })
        };
        let mut holder = None;
        for any in event_bodies(
            &edge
                .events(&self.claim_cover(harp).map_err(no_name)?, 0)
                .await
                .map_err(|e| failed(&e))?,
        ) {
            match NameClaimEvent::from_any(any).map_err(|e| failed(&e))? {
                NameClaimEvent::Claimed(claimed) => holder = Some(claimed.session),
                NameClaimEvent::Released(_) => holder = None,
            }
        }
        let Some(session) = holder else {
            return Err(refuse(SessionRejection::SessionUnknown {
                harp: harp.to_string(),
            }));
        };
        let state = self.session_state(&session).await?;
        if state.harp.is_empty() {
            return Err(refuse(SessionRejection::SessionDestroyed {
                harp: harp.to_string(),
            }));
        }
        Ok(Resume {
            session,
            harp: state.harp,
            engine: state.engine,
            native_id: state.native_id,
            workspace: state.workspace,
        })
    }

    /// The session `session` as its stream folds now.
    async fn session_state(&self, session: &str) -> Result<SessionState, RunError> {
        let failed = |e: &dyn std::fmt::Display| {
            RunError::Session(CoreError::Failed {
                reason: e.to_string(),
            })
        };
        let pages = self
            .core
            .edge()
            .events(&session_cover(session)?, 0)
            .await
            .map_err(|e| failed(&e))?;
        let mut state = SessionState::default();
        // A purge's tombstone closes the stream: it folds from after it.
        for page in run_ports::since_closed(&pages) {
            if let Some(angzarr_embedded::v1::event_page::Body::Event(any)) = &page.body {
                let event = SessionEvent::from_any(any).map_err(|e| failed(&e))?;
                let at = page
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.recorded_at)
                    .unwrap_or_default();
                sessions::apply(&mut state, &event, at);
            }
        }
        Ok(state)
    }

    /// Owe `resume`'s session its next incarnation on `engine` in
    /// `workspace` (the aggregate's `ResumeSession`, which refuses a session
    /// running, one with no native session, another engine or another
    /// workspace): the incarnation owed.
    async fn owe(&self, resume: &Resume, engine: &str, workspace: &str) -> Result<u32, RunError> {
        let command: SessionCommand = ResumeSession {
            harp: resume.harp.clone(),
            engine: engine.to_string(),
            workspace: workspace.to_string(),
            runtime: String::new(),
        }
        .into();
        self.core
            .edge()
            .handle(angzarr_embedded::v1::CommandBook::command_of(
                session_cover(&resume.session)?,
                &command,
            ))
            .await
            .map_err(resume_refused)?;
        Ok(self.session_state(&resume.session).await?.incarnation)
    }

    /// The plan of the run asked for. An engine this build does not drive is
    /// planned anyway (ruling 73d), on the agent's own engine, so the plan's
    /// findings and the prompt are still judged beside it: the run's enqueue
    /// refuses the engine itself.
    ///
    /// With the plan comes the trees as they stood BEFORE anything was
    /// assembled (none without a source): the run's loadout is made from them,
    /// so a file changed while its context is assembled is past what the
    /// loadout holds.
    fn plan(
        &self,
        flags: &Flags,
        request: &OneShot,
    ) -> (Outcome<Previewed>, Option<crate::Snapshot>) {
        let seen = self
            .loadouts
            .as_ref()
            .map(|source| source.snapshot(&self.place.project_harp));
        if request.engine.is_empty() || self.launcher.drives(&request.engine) {
            return (self.planner.plan(flags, &request.run), seen);
        }
        let run = RunRequest {
            engine: String::new(),
            engine_named: true,
            ..request.run.clone()
        };
        (self.planner.plan(flags, &run), seen)
    }

    /// Everything a run does before its engine is launched (owner rulings
    /// 73f, 73g, in this order): the run's lock taken and the run enqueued,
    /// its pre-launch checks judged by the run itself; the project told, a
    /// name claimed, the session minted and its lock taken; the order placed
    /// and the primary handed her login. A refused run has made nothing (its
    /// run lock let go); a failure after the enqueue ends the run it enqueued
    /// and its session's incarnation.
    async fn ready(
        &mut self,
        (mut previewed, seen): (Previewed, Option<crate::Snapshot>),
        request: &OneShot,
        resume: Option<Resume>,
        interactive: bool,
        notices: &mut Vec<Notice>,
    ) -> Result<Started, RunError> {
        let engine = chosen_engine(&previewed.plan, request);
        // Before anything reads the plan's servers (the settings, the grant, the launch's
        // packaging), so none of them sees one that is not carried.
        let withheld = self.withhold(&mut previewed.plan, &engine, notices);
        let settings = settings_of(&previewed.plan, &engine);
        let axis = run_launcher::Axis::of(&previewed.plan.axes.0);
        let origin = origin_of(request, interactive);
        let derived = match origin {
            Origin::Internal => titler_harp(request).or_else(|| {
                request
                    .distill
                    .as_ref()
                    .map(|_| format!("distill-{}", self.harps.session_harp()))
            }),
            _ => None,
        };
        let (session, incarnation, chosen) = match derived {
            // An internal session is named under what it is for, and claims
            // no project name (owner ruling Q4): its name is its own to derive.
            Some(harp) if resume.is_none() => {
                let session = self.name_of(&harp).map_err(no_name)?.uid();
                (session, 1, Some(Chosen { harp, free: true }))
            }
            _ => self.placing(resume.as_ref(), &engine, axis.word()).await?,
        };
        let placed = Placed {
            harp: harp_of(resume.as_ref(), chosen.as_ref()),
            resume: resume.as_ref().map(|resume| resume.native_id.clone()),
            session,
            incarnation,
        };
        let enqueued = match self
            .enqueue_recorded(&previewed, request, &placed, interactive, &withheld)
            .await
        {
            Ok(enqueued) => enqueued,
            Err(error) => {
                if matches!(error, RunError::Refused(_)) {
                    notices.extend(findings_beside_refusal(&previewed.fatal));
                }
                if resume.is_some() {
                    self.incarnation_ended(&placed.session, incarnation, LAUNCH_FAILED)
                        .await;
                }
                return Err(error);
            }
        };
        let session = placed.session.clone();
        let made = match (&resume, chosen) {
            (Some(resume), _) => Ok(resume.harp.clone()),
            (None, Some(chosen)) => {
                let minting = Minting {
                    origin,
                    title: Some(request.title.as_str()).filter(|title| !title.is_empty()),
                };
                self.make(&session, chosen, &engine, axis, minting).await
            }
            (None, None) => Err(RunError::Session(CoreError::Failed {
                reason: "no name was chosen".to_string(),
            })),
        };
        let harp = match made {
            Ok(harp) => harp,
            Err(error) => return Err(self.abandon(&enqueued.run, (error, notices)).await),
        };
        // What its plan draws on, recorded on its run.
        if let Err(error) = self
            .record_loadout(&session, incarnation, (&previewed.plan, seen))
            .await
        {
            return Err(self.abandon(&enqueued.run, (error, notices)).await);
        }
        let lock = match self.locks.hold(&harp) {
            Ok(lock) => lock,
            Err(lock) => {
                let error = RunError::Lock(lock);
                return Err(self.abandon(&enqueued.run, (error, notices)).await);
            }
        };
        let agent = planned_agent(&previewed.plan);
        let started = self.start(&previewed, request, placed, &enqueued, lock);
        // The primary is handed her login before her engine starts.
        if interactive {
            notices.extend(self.sign_in(&settings, &started));
        }
        let placement = Placement {
            run: text(&started.run),
            session: started.session.clone(),
            name: self
                .name_of(&started.harp)
                .map(|name| name.to_string())
                .unwrap_or_default(),
            harp: started.harp.clone(),
            engine: started.engine.clone(),
            agent,
            approval_timeout: settings.approval_timeout,
            interactive,
            notices: notices.iter().map(run_control::client::notice_of).collect(),
        };
        if let Some(told) = self.told.as_mut() {
            told(&placement);
        }
        Ok(started)
    }

    /// What the primary's terminal session is told of how it is signed in,
    /// having been handed her login where it is shared. The engine is asked
    /// first (owner ruling 168's seam): where it advises (claude on Windows
    /// with no token, which is token-only there, owner ruling 2026-11-12),
    /// its notice is what she is told, and no login is shared.
    fn sign_in(&mut self, settings: &run_ports::EngineSettings, started: &Started) -> Vec<Notice> {
        let Some(credentials) = self.launcher.credentials(&started.engine) else {
            return Vec::new();
        };
        let policy = settings.credentials(credentials);
        let advice = self.launcher.advise(
            &started.engine,
            &run_ports::Planned {
                os: self.os.clone(),
                interactive: true,
                credential_set: holds(&self.env, &policy.primary_env),
                ..run_ports::Planned::default()
            },
        );
        if !advice.is_empty() {
            return advice.into_iter().map(Notice::Engine).collect();
        }
        share_login(
            &mut *self.links,
            &policy,
            &self.env,
            self.place.user_home.as_deref(),
            &self.os,
            &started.harp,
        )
        .into_iter()
        .collect()
    }

    /// Launch what is owed, let go of the engine's checkout, then tell the
    /// session its incarnation ended
    /// (ruling 85). This run's launch, its
    /// run's end checked. The session's lock is let go by the caller, after.
    async fn drive(
        &mut self,
        started: &Started,
        notices: &mut Vec<Notice>,
    ) -> Result<Launched, RunError> {
        let launched = self.launch().await?;
        let ours = ours(launched, &started.session).ok_or_else(|| not_ended(&started.session))?;
        // The engine is over: its checkout is let
        // go while the session's lock is still held (owner ruling
        // 2026-11-12, Q2), removed when clean, else left and said.
        if let Some(checkout) = &ours.checkout {
            if let isolation_ports::Removal::Left(reason) =
                self.launcher.release(checkout, &ours.checkout_files)
            {
                notices.push(Notice::CheckoutLeft {
                    path: checkout.path.clone(),
                    branch: checkout.branch.clone(),
                    reason,
                });
            }
        }
        // The run's end is the session's: the run-end policy records it.
        // A run whose end its launcher left to its host (a one-shot's) is
        // ended by the host, after the diagnostic is known.
        if ours.end.is_none() {
            self.ended(&started.run).await?;
        }
        Ok(ours)
    }

    /// Tell `session` its incarnation ended, for `cause`; a telling that
    /// fails leaves it to a sweep (ruling 93), and is not the run's failure.
    async fn incarnation_ended(&self, session: &str, incarnation: u32, cause: &str) {
        let facts = runs_application::Facts::new(self.core.edge());
        let _ = facts.incarnation_ended(session, incarnation, cause).await;
    }

    async fn session(
        &mut self,
        planned: (Previewed, Option<crate::Snapshot>),
        request: &OneShot,
        resume: Option<Resume>,
        notices: &mut Vec<Notice>,
    ) -> Result<Ended, RunError> {
        let started = self.ready(planned, request, resume, true, notices).await?;
        let launched = self.drive(&started, notices).await?;
        notices.extend(launch_notices(&launched.ignored, &launched.left_out));
        let Started {
            session,
            harp,
            engine,
            lock,
            ..
        } = started;
        drop(lock);
        match launched.outcome {
            Turn::Ended { code } => Ok(Ended {
                harp,
                session,
                engine,
                code,
            }),
            Turn::NotStarted { detail } => Err(RunError::NotStarted { detail }),
            Turn::TooLong(refusal) => Err(RunError::TooLong(Box::new(refusal))),
            Turn::BatchArguments(refusal) => Err(RunError::BatchArguments(Box::new(refusal))),
            Turn::ProgramNotFound(missing) => Err(RunError::ProgramNotFound(Box::new(missing))),
            other => Err(RunError::Turn {
                class: run_ports::FailureClass::EngineError,
                detail: format!("{other:?}"),
            }),
        }
    }

    /// The run enqueued, its pre-launch checks judged by the run (rulings
    /// 73e, 73f) on what the ports say: the plan's prompt and fatal findings,
    /// the engines the launcher drives, and a child's credential by the names
    /// of its variables. A refusal the plan's fatal findings alone make is the
    /// plan's own error, as it always was.
    async fn enqueue(
        &mut self,
        previewed: &Previewed,
        placed: &Placed,
        (engine, settings): (&str, &run_ports::EngineSettings),
        interactive: bool,
        spec: runs::LaunchSpec,
        withheld: &[run_ports::Withheld],
    ) -> Result<Enqueued, RunError> {
        let (session, incarnation) = (placed.session.as_str(), placed.incarnation);
        let mode = if interactive {
            runs::RunMode::Interactive
        } else {
            runs::RunMode::OneShot
        };
        let evidence = Evidence {
            prompt_given: !previewed.plan.prompt.trim().is_empty(),
            engine: engine.to_string(),
            drivable_engines: self.launcher.engines(),
            credential: self.credential(engine, settings, interactive),
            fatal_findings: u32::try_from(previewed.fatal.len()).unwrap_or(u32::MAX),
            // The library says a one-shot's findings beside the refusal.
            fatal: Vec::new(),
            untrusted_settings: previewed.plan.untrusted.clone(),
        };
        let request = EnqueueRequest {
            session: session.to_string(),
            incarnation,
            mode,
            evidence,
            // What the run is given, journaled for every kind alike.
            grant: Some(crate::hosted::grant_of(
                &previewed.plan.surfaces,
                previewed.plan.permissions.as_deref(),
                withheld,
            )),
            spec: Some(spec),
            // A one-shot's session has no owner to tell of its turns.
            owner: None,
            harp: String::new(),
            // This process opens the session's incarnation itself, its session made
            // after this enqueue: no fold of it exists to state another from.
            open_incarnation: Some(incarnation),
            // Where the run is (ruling D-locations-session): the project it works
            // in and the readable outputs folder its session's mint names.
            location: Some(runs::RunLocation {
                project_dir: self.place.project_dir.clone(),
                output_dir: format!("{}/{}", self.place.output_root, placed.harp),
            }),
            footprint: Box::default(),
        };
        // This process enqueues the run, so it launches it: it takes the
        // run's lease, which says so (P5), and renews it while it hosts it.
        let enqueued = self.enqueuer.enqueue(request).await;
        let enqueued = match enqueued {
            Ok(enqueued) => match self.launcher.take_lease(&enqueued.run).await {
                Ok(()) => Ok(enqueued),
                Err(error) => {
                    let _ = runs_application::Facts::new(self.core.edge())
                        .launch_failed_as(
                            &enqueued.run,
                            false,
                            &error.to_string(),
                            runs_application::diagnosis_of_cause(&error),
                        )
                        .await;
                    return Err(RunError::NotStarted {
                        detail: error.to_string(),
                    });
                }
            },
            Err(error) => Err(error),
        };
        enqueued.map_err(|error| match error {
            EnqueueError::Refused(runs::RunRejection::LaunchRefused { refusals, .. })
                if refusals.is_empty() =>
            {
                RunError::Plan(Box::new(PlanError::aborted(&previewed.fatal)))
            }
            EnqueueError::Refused(rejection) => RunError::Refused(rejection),
            EnqueueError::Failed(error) => RunError::Session(error),
        })
    }

    /// What a child's run authenticates with (ruling 53): none for the
    /// primary, and none for an engine nobody drives (its policy is its
    /// launcher's, ruling 73d).
    fn credential(
        &self,
        engine: &str,
        settings: &run_ports::EngineSettings,
        interactive: bool,
    ) -> Option<runs_application::CredentialEvidence> {
        if interactive {
            return None;
        }
        let base = self.launcher.credentials(engine)?;
        let policy = settings.credentials(base);
        Some(credential_evidence(
            engine,
            &settings.auth,
            &base,
            &policy,
            &self.env,
        ))
    }

    /// The servers the plan does not carry on `engine`, taken out of it and said in `notices`.
    fn withhold(
        &self,
        plan: &mut library_application::DryRun,
        engine: &str,
        notices: &mut Vec<Notice>,
    ) -> Vec<run_ports::Withheld> {
        let ask = |servers: &[surface_ports::McpServer], env: &BTreeMap<String, String>| {
            self.launcher.withhold(engine, servers, env)
        };
        let places = (
            self.place.user_home.as_deref(),
            Some(self.place.project_dir.as_str()),
        );
        let unfit = withhold_unfit(plan, engine, self.base_of(engine), &self.env, places, &ask);
        notices.extend(unfit.said);
        unfit.withheld
    }

    fn base_of(&self, engine: &str) -> run_ports::Credentials {
        self.launcher
            .credentials(engine)
            .unwrap_or(run_ports::Credentials::NONE)
    }

    /// The project told, a name claimed and the session minted on it, for
    /// the run already enqueued. The session's harp.
    async fn make(
        &mut self,
        session: &str,
        chosen: Chosen,
        engine: &str,
        axis: run_launcher::Axis,
        minting: Minting<'_>,
    ) -> Result<String, RunError> {
        let project = self.identity.for_write(None).map_err(RunError::Project)?;
        self.mint(&project, session, chosen, engine, axis, minting)
            .await
    }

    /// Where the run is placed before it is enqueued: its session's id, its
    /// incarnation, and a new session's harp. A resume owes its session the
    /// next incarnation first (owner ruling 115), so a refused resume has
    /// burned no run stream; a new session's stable id is the UUIDv5 of its
    /// name (slice 2 B3), so its harp is chosen now and claimed after the
    /// enqueue, with its first incarnation.
    async fn placing(
        &mut self,
        resume: Option<&Resume>,
        engine: &str,
        workspace: &str,
    ) -> Result<(String, u32, Option<Chosen>), RunError> {
        if let Some(resume) = resume {
            return Ok((
                resume.session.clone(),
                self.owe(resume, engine, workspace).await?,
                None,
            ));
        }
        let chosen = self.choose().await?;
        let session = self.name_of(&chosen.harp).map_err(no_name)?.uid();
        Ok((session, 1, Some(chosen)))
    }

    /// The claim stream of the name `harp`: its name's root (slice 2 B3), the
    /// session's own.
    fn claim_cover(&self, harp: &str) -> Result<Cover, SessionRejection> {
        Ok(Cover {
            aggregate: NAMES_DOMAIN.to_string(),
            root: Some(self.name_of(harp)?.root()),
            edition: None,
        })
    }

    /// The resource name of the session `harp` of this run's project (slice
    /// 2 B3): its project's harp, named at the project's resolution, and its
    /// own.
    fn name_of(&self, harp: &str) -> Result<SessionName, SessionRejection> {
        SessionName::new(&self.place.project_harp, harp)
    }

    /// Whether `harp`'s claim stream holds no claim now.
    async fn unclaimed(&self, harp: &str) -> Result<bool, RunError> {
        let pages = self
            .core
            .edge()
            .events(&self.claim_cover(harp).map_err(no_name)?, 0)
            .await
            .map_err(|e| {
                RunError::Session(CoreError::Failed {
                    reason: e.to_string(),
                })
            })?;
        let mut held = false;
        for any in event_bodies(&pages) {
            match NameClaimEvent::from_any(any) {
                Ok(NameClaimEvent::Claimed(_)) => held = true,
                Ok(NameClaimEvent::Released(_)) => held = false,
                Err(_) => {}
            }
        }
        Ok(!held)
    }

    /// The harp a new session is minted on, chosen before its run is
    /// enqueued (its stable id is its name's): the first fresh harp whose
    /// directory is not there (defect 3) and whose name nobody holds; else
    /// the last tried, marked taken, so the run it is enqueued for ends
    /// refused `NamesTaken` and claims nothing.
    async fn choose(&mut self) -> Result<Chosen, RunError> {
        let mut last = None;
        for _ in 0..NAME_TRIES {
            let harp = self.harps.session_harp();
            if !self.dirs.exists(&harp) && self.unclaimed(&harp).await? {
                return Ok(Chosen { harp, free: true });
            }
            last = Some(harp);
        }
        Ok(Chosen {
            harp: last.unwrap_or_default(),
            free: false,
        })
    }

    /// End the enqueued `run` of `session` that `error` stopped before its
    /// engine was launched (owner ruling 73g): a `RecordLaunchFailed`, so no run is
    /// left owed a runner and its run lock let go; its end is its session's
    /// incarnation's, told by the run-end policy. The error is the run's,
    /// whatever recording its end met.
    async fn abandon(&mut self, run: &Uuid, (error, notices): (RunError, &[Notice])) -> RunError {
        let facts = runs_application::Facts::new(self.core.edge());
        let diagnosis = crate::diagnosis_of(Some(&error), notices);
        let _ = facts
            .launch_failed_as(run, false, error.code(), diagnosis)
            .await;
        error
    }

    /// The run enqueued and its session minted, as the caller follows it.
    fn start(
        &mut self,
        previewed: &Previewed,
        request: &OneShot,
        placed: Placed,
        enqueued: &Enqueued,
        lock: session_ports::Held,
    ) -> Started {
        Started {
            session: placed.session,
            harp: placed.harp,
            engine: chosen_engine(&previewed.plan, request),
            run: enqueued.run.clone(),
            incarnation: placed.incarnation,
            lock,
        }
    }

    /// What the launch is made from, as the plan decided it: the engine, its
    /// context and prompt, the environment naming the run and session, the
    /// settings, the workspace, the surfaces. It is RECORDED on the run's
    /// enqueue ([`Runs::enqueue_recorded`]) and read back from the stream by
    /// the launcher; nothing is handed to it. Where the engine works is not
    /// recorded here: the launcher reads it from the session's minted
    /// `project_dir` (`run_launcher::order_of`), so a resume works where its
    /// session was minted, not where the command was typed.
    fn order_for(
        &self,
        previewed: &Previewed,
        request: &OneShot,
        placed: &Placed,
        interactive: bool,
    ) -> Order {
        let plan = previewed.plan.clone();
        let engine = chosen_engine(&plan, request);
        let settings = settings_of(&plan, &engine);
        let workspace = self.workspace(&plan, &placed.harp);
        // The engine's environment names its run and session (the terminal
        // session's and a one-shot child's alike, ruling 51), and the
        // caller's own hook variables, from a session it was started inside,
        // are replaced by this run's, never passed on: no endpoint, bearer
        // or certificate (slice 4 U7), so its hooks deliver to the daemon.
        let mut env = self.env.clone();
        // What the run itself sets for the engine, which no permit replaces
        // (ruling 78b): HOME, which the engine's adapter makes the session
        // home (ruling 112; ctxloom's own is CTXLOOM_DATA_DIR, which its hook
        // processes' wiring reads first), and the PATH below; the CTXLOOM_*
        // names are the run's whatever this says.
        let mut owned = vec!["HOME".to_string()];
        // The running binary's directory leads the engine's PATH, so a hook's
        // bare program (this binary's file name, ruling 163) is this binary
        // and not another one the user has; the inherited PATH follows it,
        // joined as the platform joins it (`;` on Windows). The caller's
        // names are keyed as the platform compares them (`PATH` whatever its
        // spelling on Windows), by the composition root.
        if !self.place.program_dir.is_empty() {
            let path = run_ports::search_path_led_by(
                &self.os,
                &self.place.program_dir,
                env.get("PATH").map(String::as_str),
            );
            env.insert("PATH".to_string(), path);
            owned.push("PATH".to_string());
        }
        let run_text = text(&runs::run_root(&placed.session, placed.incarnation));
        // The engine's environment is the only thing a hook process is
        // given: the session by its resource name (s3-Q3), whose harp a
        // statusline shows and whose UUIDv5 a hook addresses its facts to.
        let name = self
            .name_of(&placed.harp)
            .map(|name| name.to_string())
            .unwrap_or_default();
        run_ports::name_the_run(&mut env, &run_text, placed.incarnation, &name, None);
        Order {
            harp: placed.harp.clone(),
            engine,
            context: plan.context,
            prompt: plan.prompt,
            env,
            user_home: self.place.user_home.clone(),
            cwd: None,
            workspace,
            interactive,
            model: plan.model,
            effort: plan.effort,
            permissions: plan.permissions,
            settings,
            dotenv: plan.dotenv,
            owned,
            git_user: self.git_user.clone(),
            resume: placed.resume.clone(),
            surfaces: run_ports::LaunchSurfaces(plan.surfaces),
        }
    }

    /// The run enqueued with its plan recorded on it: the order built, its
    /// secrets sealed into the spec, this process claiming the run it
    /// enqueues so its launcher is the one that launches it.
    async fn enqueue_recorded(
        &mut self,
        previewed: &Previewed,
        request: &OneShot,
        placed: &Placed,
        interactive: bool,
        withheld: &[run_ports::Withheld],
    ) -> Result<Enqueued, RunError> {
        let order = self.order_for(previewed, request, placed, interactive);
        let user_settings_sequence = match &self.settings {
            Some(files) => {
                crate::settings_log::observed(
                    self.core.edge().as_ref(),
                    &files.read(),
                    (self.sealing.as_ref(), &self.place.project_harp),
                )
                .await?
            }
            None => None,
        };
        let mut spec = run_launcher::spec_of(
            &order,
            run_launcher::Recording {
                program_dir: &self.place.program_dir,
                workspace_dir: &order.workspace.work_dir,
                runtime: &previewed.plan.axes.1,
                distill: request.distill.clone(),
                project: &self.place.project_harp,
                title: request.titling.clone(),
            },
            self.sealing.as_ref(),
        )
        .map_err(|error| RunError::Sealing(Box::new(error)))?;
        spec.user_settings_sequence = user_settings_sequence;
        let settings = settings_of(&previewed.plan, &order.engine);
        self.enqueue(
            previewed,
            placed,
            (&order.engine, &settings),
            interactive,
            spec,
            withheld,
        )
        .await
    }

    /// What the run asks of the workspace axis: the axis the plan settled
    /// on (`axes.0`: the flag, else the config's default), the session's
    /// checkouts directory under the project's, and the agent the checkout
    /// is for (the plan's, else the default agent it took). The launcher
    /// places the engine.
    fn workspace(&self, plan: &library_application::DryRun, harp: &str) -> run_launcher::Workspace {
        let agent = planned_agent(plan);
        run_launcher::Workspace {
            axis: run_launcher::Axis::of(&plan.axes.0),
            work_dir: if self.place.worktrees.is_empty() {
                String::new()
            } else {
                format!("{}/{harp}", self.place.worktrees)
            },
            agent,
        }
    }

    /// Launch what is owed, not yet recorded.
    async fn launch(&mut self) -> Result<Vec<Launched>, RunError> {
        self.launcher
            .step(self.core.store(), self.core.catalog())
            .await
            .map_err(RunError::Launch)
    }

    /// The one-shot: one turn, and the reply the child's stream gave.
    async fn run(
        &mut self,
        planned: (Previewed, Option<crate::Snapshot>),
        request: &OneShot,
        resume: Option<Resume>,
        notices: &mut Vec<Notice>,
    ) -> Result<Answer, RunError> {
        let started = self.ready(planned, request, resume, false, notices).await?;
        let ours = self.drive(&started, notices).await?;
        notices.extend(launch_notices(&ours.ignored, &ours.left_out));
        let end = ours.end.clone();
        let outcome = ours.outcome;
        let Started {
            session,
            harp,
            engine,
            lock,
            run,
            incarnation,
        } = started;
        let result = match outcome {
            Turn::Answered { answer, .. } if answer.trim().is_empty() => Err(RunError::EmptyAnswer),
            Turn::Answered { answer, .. } => Ok(Answer {
                harp: harp.clone(),
                session: session.clone(),
                engine,
                answer,
            }),
            Turn::Failed { class, detail } => Err(RunError::Turn { class, detail }),
            Turn::NotStarted { detail } => Err(RunError::NotStarted { detail }),
            Turn::TooLong(refusal) => Err(RunError::TooLong(Box::new(refusal))),
            Turn::BatchArguments(refusal) => Err(RunError::BatchArguments(Box::new(refusal))),
            Turn::ProgramNotFound(missing) => Err(RunError::ProgramNotFound(Box::new(missing))),
            Turn::Ended { .. } => Err(RunError::Turn {
                class: run_ports::FailureClass::EngineError,
                detail: "a turn ended as a session".to_string(),
            }),
        };
        // The run's end, ONE fact carrying the exit and how the run ended,
        // recorded while the session's lock is still held: a sweep that
        // finds the engine gone finds the lock held, and leaves the run to
        // its host.
        let result = match end {
            Some(end) => {
                let result = self.stopped(&run, result).await;
                let said = Who {
                    run: &run,
                    session: &session,
                    incarnation,
                    harp: &harp,
                };
                self.end_run(said, end, &result, notices).await?;
                self.ended(&run).await?;
                result
            }
            None => result,
        };
        drop(lock);
        result
    }

    /// A run asked to stop ends as the stop says, whatever its turn came to
    /// (ruling 114): read from its own stream, where `RequestStop` recorded
    /// it, so no table of stops stands between the request and the end.
    async fn stopped(
        &self,
        run: &Uuid,
        result: Result<Answer, RunError>,
    ) -> Result<Answer, RunError> {
        let cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(run.clone()),
            edition: None,
        };
        let Ok(pages) = self.core.edge().events(&cover, 0).await else {
            return result;
        };
        use angzarr_embedded::Payload as _;
        let reason =
            event_bodies(&pages)
                .into_iter()
                .find_map(|any| match runs::RunEvent::from_any(any) {
                    Ok(runs::RunEvent::StopRequested(stop)) => Some(stop.reason),
                    _ => None,
                });
        match reason {
            Some(signal) => Err(RunError::Stopped {
                status: run_control::client::status_of(&signal),
                signal,
            }),
            None => result,
        }
    }

    /// Record the end the launcher left to this host, with how it came out.
    async fn end_run(
        &self,
        who: Who<'_>,
        end: run_launcher::PendingEnd,
        result: &Result<Answer, RunError>,
        notices: &[Notice],
    ) -> Result<(), RunError> {
        let facts = runs_application::Facts::new(self.core.edge());
        let diagnosis = crate::diagnosis_of(result.as_ref().err(), notices);
        let recorded = match end {
            run_launcher::PendingEnd::Exited { code, signal } => {
                let session = sessions::parse_id(who.session)?;
                let identity = runs_application::Identity {
                    run: who.run.clone(),
                    session: Uuid::from_bytes(*session.as_bytes()),
                    incarnation: who.incarnation,
                    harp: who.harp.to_string(),
                    depth: 0,
                };
                facts
                    .record(
                        &identity,
                        runs_application::RunnerFact::RunExited(runs::RecordRunExited {
                            code,
                            signal,
                            diagnosis,
                        }),
                    )
                    .await
            }
            run_launcher::PendingEnd::Failed {
                deterministic,
                detail,
            } => {
                facts
                    .launch_failed_as(who.run, deterministic, &detail, diagnosis)
                    .await
            }
        };
        recorded.map(drop).map_err(|e| {
            RunError::Session(CoreError::Failed {
                reason: e.to_string(),
            })
        })
    }

    /// Claim the chosen name and mint the session on it: its harp. A name
    /// taken (by its directory, or a claim another run made since it was
    /// chosen: the claim refused `NamesTaken`, read by the refusal's type) is
    /// the run's refusal. A mint refused after its name was claimed gives
    /// the name back (review finding 7), best effort: the mint's refusal is
    /// the error.
    async fn mint(
        &mut self,
        project: &Project,
        session: &str,
        chosen: Chosen,
        engine: &str,
        axis: run_launcher::Axis,
        minting: Minting<'_>,
    ) -> Result<String, RunError> {
        let edge = self.core.edge();
        let Chosen { harp, free } = chosen;
        if minting.origin == Origin::Internal {
            // No project name claim (owner ruling Q4): the session's name is
            // derived under what it is for, and its stream is its own.
            self.mint_on(project, engine, session, &harp, axis, minting)
                .await?;
            return Ok(harp);
        }
        if !free {
            return Err(RunError::Session(names_taken(&harp)));
        }
        let claim = NameClaimCommand::from(ClaimName {
            project_id: project.id.clone(),
            harp: harp.clone(),
            session: session.to_string(),
        });
        let cover = self.claim_cover(&harp).map_err(no_name)?;
        match edge
            .handle(angzarr_embedded::v1::CommandBook::command_of(
                cover.clone(),
                &claim,
            ))
            .await
        {
            Ok(_) => {
                let minted = self
                    .mint_on(project, engine, session, &harp, axis, minting)
                    .await;
                if minted.is_err() {
                    let release = NameClaimCommand::from(ReleaseName {
                        session: session.to_string(),
                    });
                    let _ = edge
                        .handle(angzarr_embedded::v1::CommandBook::command_of(
                            cover, &release,
                        ))
                        .await;
                }
                minted.map(|()| harp)
            }
            Err(Failure::Rejected(rejected)) if refused_taken(&rejected) => {
                Err(RunError::Session(names_taken(&harp)))
            }
            Err(failure) => Err(RunError::Session(CoreError::from_failure(failure))),
        }
    }

    async fn mint_on(
        &self,
        project: &Project,
        engine: &str,
        session: &str,
        harp: &str,
        axis: run_launcher::Axis,
        minting: Minting<'_>,
    ) -> Result<(), RunError> {
        let mint: SessionCommand = MintSession {
            harp: harp.to_string(),
            project_id: project.id.clone(),
            project_dir: self.place.project_dir.clone(),
            output_dir: format!("{}/{harp}", self.place.output_root),
            engine: engine.to_string(),
            origin: minting.origin,
            started_at: None,
            depth: 0,
            owner: None,
            // The axis is a session trait: a resume works in the same place.
            workspace: axis.word().to_string(),
            runtime: String::new(),
            title: minting.title.map(str::to_string),
        }
        .into();
        let cover = session_cover(session)?;
        self.core
            .edge()
            .handle(angzarr_embedded::v1::CommandBook::command_of(cover, &mint))
            .await
            .map(drop)
            .map_err(|failure| RunError::Session(CoreError::from_failure(failure)))
    }

    /// The loadout of `plan` recorded on the run of the incarnation
    /// `incarnation` of the session `session` (keyed by the run, the epoch
    /// and the ids, so it is recorded once). The launcher acts only once it
    /// is recorded, so a loadout that cannot be fails the launch. It names
    /// the agent, profiles and bundles; the files it was assembled from are
    /// the run's own re-recording to give.
    async fn record_loadout(
        &self,
        session: &str,
        incarnation: u32,
        (plan, seen): (&library_application::DryRun, Option<crate::Snapshot>),
    ) -> Result<(), RunError> {
        let agent = planned_agent(plan);
        let named = crate::loadout_of_plan(&agent, &plan.profiles, &plan.fragments);
        let loadout = match seen {
            Some(snapshot) => snapshot(named),
            None => named,
        };
        self.core
            .edge()
            .record(runs::loadout_book(session, incarnation, 0, loadout))
            .await
            .map(|_| ())
            .map_err(|e| {
                RunError::Session(CoreError::Failed {
                    reason: e.to_string(),
                })
            })
    }

    /// The run's stream holds its end.
    async fn ended(&self, run: &Uuid) -> Result<(), RunError> {
        let cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(run.clone()),
            edition: None,
        };
        let pages = self.core.edge().events(&cover, 0).await.map_err(|e| {
            RunError::Session(CoreError::Failed {
                reason: e.to_string(),
            })
        })?;
        let ended = pages.iter().any(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                any.type_url.ends_with(".RunEnded")
            }
            _ => false,
        });
        if ended {
            Ok(())
        } else {
            Err(RunError::NotEnded { run: text(run) })
        }
    }
}

/// The harp the run's session is named: the resumed session's, else the one
/// chosen for the new one.
fn harp_of(resume: Option<&Resume>, chosen: Option<&Chosen>) -> String {
    match (resume, chosen) {
        (Some(resume), _) => resume.harp.clone(),
        (None, Some(chosen)) => chosen.harp.clone(),
        (None, None) => String::new(),
    }
}

/// Where a run's order is placed: its session, name and incarnation, and
/// the engine's own session it resumes (none: a new one).
struct Placed {
    session: String,
    harp: String,
    incarnation: u32,
    resume: Option<String>,
}

/// The plan's fatal findings, beside a refusal of other checks, are said as
/// warnings (the preview leaves them to the refusal that lists them, which
/// this one does not).
fn findings_beside_refusal(fatal: &[FindingRow]) -> impl Iterator<Item = Notice> + '_ {
    fatal.iter().map(|f| match &f.cause {
        Some(cause) => Notice::Engine(Box::new(cause.clone())),
        None => Notice::Finding {
            text: f.text.clone(),
            remedy: f.remedy.clone(),
        },
    })
}

/// A command refused before it ran: its error, nothing noticed.
fn refused<T>(error: RunError) -> Done<T> {
    Done {
        result: Err(error),
        notices: Vec::new(),
    }
}

/// A resume's command refused or failed: the session domain's refusal as
/// itself (its type read back as the rejection), anything else the kernel's.
fn resume_refused(failure: Failure<angzarr_embedded::Rejected>) -> RunError {
    if let Failure::Rejected(rejected) = &failure {
        let rejection = rejected
            .rejection::<angzarr_embedded::markup::TypedRefusal>()
            .and_then(|typed| SessionRejection::try_from(typed).ok());
        if let Some(rejection) = rejection {
            return RunError::Resume(rejection);
        }
    }
    RunError::Session(CoreError::from_failure(failure))
}

/// The event bodies of a stream's pages, oldest first.
fn event_bodies(pages: &[angzarr_embedded::v1::EventPage]) -> Vec<&angzarr_embedded::Any> {
    pages
        .iter()
        .filter_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => Some(any),
            _ => None,
        })
        .collect()
}

/// The stream of the session `session` (its id's text).
fn session_cover(session: &str) -> Result<Cover, sessions::IdInvalid> {
    let id = sessions::parse_id(session)?;
    Ok(Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(*id.as_bytes())),
        edition: None,
    })
}

/// A name that is no session's (its project's harp, or its own, no harp),
/// as the run's error.
fn no_name(rejection: SessionRejection) -> RunError {
    RunError::Session(CoreError::Refused {
        code: rejection.code().to_string(),
        args: BTreeMap::new(),
    })
}

/// A new session's harp, chosen before its run is enqueued: `free` when
/// no directory or claim held it then.
struct Chosen {
    harp: String,
    free: bool,
}

/// Whether a claim was refused because the name is taken: the refusal's
/// TYPE, read back as the domain's rejection, never its code's text.
fn refused_taken(rejected: &angzarr_embedded::Rejected) -> bool {
    rejected
        .rejection::<angzarr_embedded::markup::TypedRefusal>()
        .and_then(|typed| SessionRejection::try_from(typed).ok())
        .is_some_and(|rejection| matches!(rejection, SessionRejection::NamesTaken { .. }))
}

/// The refusal of a run whose names were all taken, the last being `harp`.
fn names_taken(harp: &str) -> CoreError {
    let rejection = SessionRejection::NamesTaken {
        harp: harp.to_string(),
    };
    CoreError::Refused {
        code: rejection.code().to_string(),
        args: BTreeMap::from([("harp".to_string(), harp.to_string())]),
    }
}

fn text(uuid: &Uuid) -> String {
    uuid::Uuid::from_slice(&uuid.value)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "one_shot.test.rs"]
mod tests;
