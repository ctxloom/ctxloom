//! `run` wired (Plan step 1b-ii): the run use cases over the default
//! adapters. A ONE-SHOT is the user's daemon's (U4, T7): the command is its
//! client ([`client_one_shot`]), and the daemon hosts it
//! ([`HostedOneShots`]: `Runs::one_shot` over the daemon's one store, in
//! the wiring of its client's environment and directory, [`hosted_wiring`]).
//! The interactive session is the daemon's too (U5): the daemon prepares it
//! and this command, its frontend, starts it (`frontend`). No run serves a
//! listener of its own (slice 4 U7, owner ruling s4-Q3): its engine's hooks
//! find the daemon by its discovery file and present the user bearer.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use client_args::Flags;
use coded_diagnostic::Report;
use daemon_ports::Daemons;
use file_system::Fs;
use host_launcher::HostLauncher;
use library_application::Library;
use ports::{Names, Project, ProjectIdentity};
use process_env::EnvSnapshot;
use project_registry::Environment;
use run_application::{Core, Parts, Place, Runs};
use run_control::{Answer, Done, Ended, OneShot, RunControlError, RunService};
use run_launcher::Launcher;
use run_ports::{Engine, Limits};
use runs_application::Enqueuer;
use session_files::SessionDirs;

use crate::signals;
use crate::Wiring;

/// How long one turn has before its command, and everything it started, is
/// killed.
pub const TURN_DEADLINE: Duration = Duration::from_secs(30 * 60);

/// The project, already told: the identity the use case asks again.
struct Told(Project);

impl ProjectIdentity for Told {
    fn for_write(&mut self, _: Option<&str>) -> Result<Project, coded_diagnostic::Report> {
        Ok(self.0.clone())
    }

    fn for_read(&mut self, _: Option<&str>) -> Result<Option<Project>, coded_diagnostic::Report> {
        Ok(Some(self.0.clone()))
    }

    fn every_project(&mut self) -> Result<Vec<Project>, coded_diagnostic::Report> {
        Ok(vec![self.0.clone()])
    }

    fn rootless_directory(&mut self) -> Result<Option<String>, coded_diagnostic::Report> {
        Ok(None)
    }
}

/// The runs as this command asks them of the user's daemon: a one-shot as
/// its client (U4), a session as its frontend (U5). The daemon plans each
/// (its dependencies pulled when `sync.on_run` asks) and records it.
pub struct OneShots<'a> {
    wiring: &'a Wiring,
    /// This binary's stamp, which the daemon that hosts a one-shot must
    /// share (M3).
    stamp: String,
}

impl<'a> OneShots<'a> {
    pub fn new(wiring: &'a Wiring) -> OneShots<'a> {
        OneShots {
            wiring,
            stamp: String::new(),
        }
    }

    /// The same, a one-shot hosted by a daemon of the stamp `stamp` (this
    /// binary's, M3).
    pub fn stamped(mut self, stamp: &str) -> OneShots<'a> {
        self.stamp = stamp.to_string();
        self
    }
}

/// A run's session that could not be made, for `cause`.
fn unmade(cause: &dyn std::fmt::Display) -> RunControlError {
    RunControlError::Session {
        reason: cause.to_string(),
    }
}

/// How a run's engine is started and its session's lock held: by this
/// host (a hosted one-shot's, the daemon's own), or by the frontend that
/// asked (a terminal session's, U5: its runner hands the launch over, and
/// the frontend takes the lock).
pub struct Driven<L> {
    pub runner: L,
    pub locks: Box<dyn session_ports::SessionLock>,
    /// Seals a launch's secrets into its record and opens them again at the
    /// launch; the key is the composition's to inject.
    pub sealing: Arc<dyn run_ports::Sealing>,
    /// Who holds the run's lease from its enqueue: the client that asked
    /// (`frontend:<pid>`); none, this process.
    pub holder: Option<String>,
}

impl Driven<HostLauncher> {
    /// The engine started on this host, stopped by `stop`, each program
    /// found on its own PATH by the host's rules (PATHEXT on Windows); the
    /// session's lock, of the project `project_id`, taken here.
    pub fn here(
        wiring: &Wiring,
        project_id: &str,
        stop: host_launcher::Stop,
        sealing: Arc<dyn run_ports::Sealing>,
    ) -> Driven<HostLauncher> {
        Driven {
            runner: crate::engine_scope::placed_by_home(
                HostLauncher::stopped_by(stop).searching(wiring.fs()),
                wiring,
            ),
            locks: Box::new(liveness::LockFiles::new(
                wiring.fs(),
                wiring.home(),
                project_id,
            )),
            sealing,
            holder: None,
        }
    }
}

/// The run use cases over `core`, for the run `wiring` is in: the project
/// `project` (named `project_harp`), its engine started and its session's
/// lock held as `driven` says, its callbacks running `program` (the
/// client's, owner 2026-11-18) and its engine's `PATH` led by its directory.
pub fn runs_over<K: Core, L: run_ports::RunnerLauncher>(
    wiring: &Wiring,
    library: Library,
    output_dir: &str,
    driven: Driven<L>,
    core: K,
    (project, project_harp): (Project, String),
    program: &crate::program::Program,
) -> Runs<K, L, SessionDirs>
where
    K::Edge: 'static,
{
    let Driven {
        runner,
        locks,
        sealing,
        holder,
    } = driven;
    let project_dir = wiring.project_dir();
    let project_id = project.id.clone();
    // The engines' callbacks run the client's binary, by its file name, and
    // its directory leads their PATH (owner rulings 163, 2026-11-18).
    let LaunchEngines { claude, opencode } = launch_engines(wiring, &program.name);
    // The project's checkouts, under ctxloom's home (owner ruling
    // 2026-11-12, Q1), which the launcher makes a worktree run's in.
    let worktrees = isolation_ports::worktrees_root(wiring.home(), &project.id);
    let workspaces = Arc::new(worktree_git::GitWorkspaces::new(
        wiring.fs(),
        wiring.home(),
        project_id.clone(),
        Some(worktrees.clone()),
        Arc::clone(wiring.env()),
    ));
    let launcher = Launcher::new(
        core.edge(),
        runner,
        SessionDirs::new(wiring.fs(), wiring.home(), project_id.clone()),
        vec![claude as Arc<dyn Engine>, opencode as Arc<dyn Engine>],
        holder.unwrap_or_else(|| holder_of(wiring)),
        Arc::clone(&sealing),
        Limits::new(TURN_DEADLINE),
    )
    .leasing_for(crate::daemon::lease_seconds(wiring.env()));
    // A one-shot's end is its host's to record, once it can say how the run
    // ended: the run stays live, its session's lock held, until then.
    let launcher = equipped(launcher, (workspaces, wiring.os_name())).deferring_ends();
    let enqueuer = Enqueuer::new(core.edge());
    let output_root = output_root(&project_dir, output_dir);
    Runs::new(Parts {
        core,
        planner: Box::new(library),
        identity: Box::new(Told(project)),
        harps: Box::new(crate::SessionHarpMint),
        enqueuer,
        launcher,
        dirs: Box::new(SessionDirs::new(
            wiring.fs(),
            wiring.home(),
            project_id.clone(),
        )),
        sealing,
        place: Place {
            project_dir: path_text(&project_dir),
            project_harp,
            output_root: path_text(&output_root),
            program_dir: program.dir.clone(),
            user_home: wiring.user_home().map(|home| path_text(&home)),
            worktrees: path_text(&worktrees),
        },
        env: run_env(wiring.env(), wiring.home()),
        links: Box::new(SessionDirs::new(
            wiring.fs(),
            wiring.home(),
            project_id.clone(),
        )),
        os: wiring.os_name().to_string(),
        locks,
        git_user: git_user(wiring, &project_dir),
    })
    .observing_settings(Arc::new(UserFiles(user_files(wiring))))
}

/// This process as a lease holder: `daemon:<pid>`. Compared, never probed:
/// the run whose lease it holds is the one this process launches.
pub fn holder_of(_: &Wiring) -> String {
    format!("daemon:{}", std::process::id())
}

/// The launcher as every run has it: the checkouts' port, the turn's wait
/// PARKED on a blocking thread, never an async worker (owner, 2026-11-19),
/// and each command measured against this platform's command line before it
/// is spawned (a terminal session's opening prompt is on it).
pub fn equipped<E, L, R>(
    launcher: Launcher<E, L, R>,
    (workspaces, os): (Arc<dyn isolation_ports::Workspaces + Send + Sync>, &str),
) -> Launcher<E, L, R>
where
    E: run_ports::Edge,
    L: run_ports::RunnerLauncher,
    R: run_ports::SessionRecords,
{
    launcher
        .with_workspaces(workspaces)
        .with_parks(Arc::new(crate::daemon::runtime::BlockingParks))
        .on_os(os)
}

/// The engines a launch is driven on, as the composition root builds them
/// for EVERY launch (a CLI run's and a daemon's hosted children alike, the
/// one session-setup path): their callbacks run `program` (owner ruling
/// 163), claude's settings start from hers (ruling 169), opencode seeds her
/// recent models (ruling 167) and starts from her config (169).
pub struct LaunchEngines {
    pub claude: Arc<engine_claude::Claude>,
    pub opencode: Arc<engine_opencode::Opencode>,
}

/// [`LaunchEngines`] over `wiring`'s user, calling `program`.
pub fn launch_engines(wiring: &Wiring, program: &str) -> LaunchEngines {
    LaunchEngines {
        claude: Arc::new(
            engine_claude::Claude::calling(program)
                .over_user_settings(claude_user_settings(wiring)),
        ),
        opencode: Arc::new(
            engine_opencode::Opencode::calling(program)
                .seeding_model(opencode_recent_models(wiring))
                .over_user_config(opencode_user_config(wiring)),
        ),
    }
}

/// How long the git identity is asked for: a git that hangs delays the run's
/// start by no more than this.
const GIT_USER_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// The git that is asked the user's identity: in the caller's own
/// environment (her `HOME`, never ctxloom's home), under
/// [`GIT_USER_DEADLINE`].
pub fn identity_git(wiring: &Wiring) -> worktree_git::Git {
    worktree_git::Git::new(
        wiring.fs(),
        "git",
        GIT_USER_DEADLINE,
        Arc::clone(wiring.env()),
    )
}

/// The user's git identity in the project (owner ruling 112), asked of git in
/// the caller's own environment; none when git knows neither part.
pub fn git_user(wiring: &Wiring, project_dir: &Path) -> Option<run_ports::GitUser> {
    let user = identity_git(wiring).user(project_dir);
    (!user.name.is_empty() || !user.email.is_empty()).then_some(run_ports::GitUser {
        name: user.name,
        email: user.email,
    })
}

/// The user's own claude `settings.json` (owner ruling 169), which a session
/// home's settings start from: in claude's config dir as claude finds it,
/// `$CLAUDE_CONFIG_DIR` when set, else `~/.claude` (her home as
/// [`Wiring::user_home`] resolves it, `USERPROFILE` on Windows). No home, or
/// no file, is none; a file there that does not read is told unread.
pub fn claude_user_settings(wiring: &Wiring) -> Option<run_ports::UserSettings> {
    user_settings(wiring, &claude_settings_path(wiring)?)
}

/// Where claude reads its settings: `$CLAUDE_CONFIG_DIR/settings.json`, else
/// `~/.claude/settings.json`; none with no home.
fn claude_settings_path(wiring: &Wiring) -> Option<std::path::PathBuf> {
    let dir = match wiring.env().non_empty("CLAUDE_CONFIG_DIR") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => wiring.user_home()?.join(".claude"),
    };
    Some(dir.join("settings.json"))
}

/// The user's own global opencode config (owner ruling 169, by analogy with
/// claude's): where opencode reads it ([`engine_opencode::user_config_file`]),
/// in the caller's environment, under her home as [`Wiring::user_home`]
/// resolves it. No home, or no file, is none.
pub fn opencode_user_config(wiring: &Wiring) -> Option<run_ports::UserSettings> {
    user_settings(wiring, Path::new(&opencode_config_path(wiring)?))
}

/// Where opencode reads its global config; none with no home.
fn opencode_config_path(wiring: &Wiring) -> Option<String> {
    let config = wiring
        .env()
        .non_empty("XDG_CONFIG_HOME")
        .and_then(|v| v.to_str());
    let home = wiring.user_home();
    let home = home.as_deref().and_then(Path::to_str);
    engine_opencode::user_config_file(home, config, wiring.os_name())
}

/// The file at `path` as an engine is told it: none when nothing is there,
/// its bytes when it reads, and unread otherwise.
fn user_settings(wiring: &Wiring, path: &Path) -> Option<run_ports::UserSettings> {
    let bytes = match wiring.fs().read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => None,
    };
    Some(run_ports::UserSettings {
        path: path_text(path),
        bytes,
    })
}

/// The user's own opencode `model.json`, as read (owner ruling 167): where
/// opencode keeps it ([`engine_opencode::user_model_file`]), in the caller's
/// environment, under her home as [`Wiring::user_home`] resolves it
/// (`USERPROFILE` on Windows). No home, no file, or one that does not read is
/// none, said nothing of: opencode runs without it, as on a machine where it
/// never ran.
pub fn opencode_recent_models(wiring: &Wiring) -> Option<Vec<u8>> {
    let env = wiring.env();
    let state = env.non_empty("XDG_STATE_HOME").and_then(|v| v.to_str());
    let home = wiring.user_home();
    let home = home.as_deref().and_then(Path::to_str);
    let file = engine_opencode::user_model_file(home, state, wiring.os_name())?;
    wiring.fs().read(Path::new(&file)).ok()
}

/// The environment a run is given: the caller's, and ctxloom's home named by
/// [`run_ports::DATA_DIR_VARIABLE`], so an engine that is given it (the
/// interactive one) can pass it on to its hook processes, which run without
/// `HOME`. Each name is keyed as the platform compares names
/// (`os::Flavor::env_key`: as it is on unix, uppercase on Windows, where
/// `Path` and `PATH` are one variable), so the run's `PATH`, the engines'
/// allowlists, the names ctxloom owns and the permits, all written in
/// uppercase, find the caller's variable whatever its spelling. The spelling
/// is not kept: on Windows it means nothing to the engine, whose environment
/// is looked up as case-insensitively as it was set.
pub fn run_env(env: &EnvSnapshot, home: &Path) -> BTreeMap<String, String> {
    let flavor = env.flavor();
    let mut vars: BTreeMap<String, String> = env
        .vars_utf8()
        .into_iter()
        .map(|(name, value)| (flavor.env_key(&name), value))
        .collect();
    vars.insert(
        run_ports::DATA_DIR_VARIABLE.to_string(),
        home.to_string_lossy().into_owned(),
    );
    vars
}

/// The project the process is in: the one the registry already holds, else
/// a new one named by `names` and marked in the project's `.ctxloom`
/// ([`crate::PROJECT_MARKER`]), so a run writes nothing outside it.
pub fn tell_project<N: Names>(
    fs: Arc<dyn Fs>,
    environment: Environment,
    names: N,
) -> Result<Project, Report> {
    crate::registry(fs, environment, names).for_write(None)
}

/// The root of the session output folders (owner rulings 89, 106):
/// `output.dir` as `written`, against the project root unless absolute; each
/// session's folder is `<root>/<harp>`. A trailing slash says nothing more.
pub fn output_root(project_dir: &Path, written: &str) -> std::path::PathBuf {
    project_dir.join(
        Path::new(written)
            .components()
            .collect::<std::path::PathBuf>(),
    )
}

/// What a run does with the dependencies at its start (`sync.on_run`, owner
/// rulings 59, 60): with `missing` it `pull`s what the profiles reference and
/// is not installed; with `none` nothing. A pull that fails (offline, a
/// remote unreachable) is said and the run goes on with what is installed:
/// the plan judges what is still missing. What it installed is said; nothing
/// installed, nothing said.
pub fn sync_at_start(
    on_run: library_application::OnRun,
    pull: impl FnOnce() -> Result<u64, coded_diagnostic::Report>,
) -> Vec<library_application::Notice> {
    use library_application::{Notice, OnRun};
    if on_run == OnRun::None {
        return Vec::new();
    }
    match pull() {
        Ok(0) => Vec::new(),
        Ok(installed) => vec![Notice::DependenciesInstalled { count: installed }],
        Err(cause) => vec![Notice::DependenciesNotInstalled { cause }],
    }
}

fn path_text(path: &Path) -> String {
    path.display().to_string()
}

impl RunService for OneShots<'_> {
    /// `run --one-shot`: hosted by the user's daemon (U4, T7), this
    /// command its client; nothing of the run is in this process.
    fn one_shot(&mut self, flags: &Flags, request: &OneShot) -> Done<Answer> {
        client_one_shot(self.wiring, &self.stamp, flags, request)
    }

    /// `run`: the session prepared by the user's daemon (U5, T9), this
    /// command its frontend: the TUI started on this terminal exactly as the
    /// daemon's launch says, its start and exit reported. Nothing of the
    /// run is recorded in this process.
    fn interactive(&mut self, flags: &Flags, request: &OneShot) -> Done<Ended> {
        crate::frontend::client_terminal(self.wiring, &self.stamp, flags, request)
    }
}

/// What a run's frontend settles before it starts a runtime of its own (the
/// resolution blocks on one): the project root required, the project
/// resolved and named by the daemon, and the request's names made the text
/// they stand for ([`named_in`]). The parent and the named request.
pub(crate) fn prepared(
    wiring: &Wiring,
    stamp: &str,
    request: &OneShot,
) -> Result<(String, OneShot), Box<RunControlError>> {
    wiring.require_project_root().map_err(|e| {
        Box::new(failed(cli_support::Failure::new(
            e,
            cli_support::Exit::REFUSED,
        )))
    })?;
    let parent = crate::daemon::library_parent(wiring, stamp, crate::Minting::AtRoot)
        .map_err(|failure| Box::new(failed(failure)))?;
    let request = named_in(&parent, request)?;
    Ok((parent, request))
}

/// The ask the daemon is given to start a run: where it is asked from, the
/// environment it is asked in, and what is asked.
pub(crate) fn asked_of(
    wiring: &Wiring,
    stamp: &str,
    flags: &Flags,
    (parent, request): (String, OneShot),
) -> run_control::client::Asked {
    run_control::client::Asked {
        parent,
        cwd: wiring
            .env()
            .cwd()
            .map(|cwd| cwd.display().to_string())
            .unwrap_or_default(),
        env: wiring.env().vars_utf8().into_iter().collect(),
        flags: flags.clone(),
        request,
        request_id: crate::daemon::request_id(),
        client: crate::daemon::calling_client(
            wiring.env(),
            daemon_proto::v1::client::Kind::Cli,
            stamp,
        ),
    }
}

/// `run --one-shot` as the daemon's client (U4, T7): its project resolved
/// and named by the daemon (its id minted at its root where nothing has),
/// the daemon reached (started if none serves, S16), the run created and
/// followed (`run_application::client`), and each of SIGHUP, SIGINT and
/// SIGTERM sent to the daemon as the run's stop (ruling 114). Nothing here
/// opens the store or starts an engine (T1).
pub fn client_one_shot(
    wiring: &Wiring,
    stamp: &str,
    flags: &Flags,
    request: &OneShot,
) -> Done<Answer> {
    let refused = |error: RunControlError| Done {
        result: Err(error),
        notices: Vec::new(),
    };
    let prepared = match prepared(wiring, stamp, request) {
        Ok(prepared) => prepared,
        Err(error) => return refused(*error),
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => return refused(unmade(&e)),
    };
    runtime.block_on(async {
        let api = match crate::daemon::Reach::new(wiring, stamp).reach().await {
            Ok(api) => api,
            Err(unreached) => return refused(RunControlError::Unreached(unreached)),
        };
        let asked = asked_of(wiring, stamp, flags, prepared);
        let (heard, hearing, unheard) = heard_stops(wiring);
        let mut done = run_control::client::one_shot(&api, &asked, heard).await;
        if let Some(hearing) = hearing {
            hearing.abort();
        }
        done.notices.splice(0..0, unheard);
        done
    })
}

/// The run `run` a call was answered with (a distill's model, step 10b:
/// the daemon owns the model call as a run), followed to its end through
/// the daemon of the stamp `stamp`, as a one-shot is: a signal heard asks
/// the daemon to stop it.
pub fn client_follow(
    wiring: &Wiring,
    stamp: &str,
    run: &str,
    stops: Option<&crate::signals::CommandStops>,
) -> Done<Answer> {
    let refused = |error: RunControlError| Done {
        result: Err(error),
        notices: Vec::new(),
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => return refused(unmade(&e)),
    };
    runtime.block_on(async {
        let api = match crate::daemon::Reach::new(wiring, stamp).reach().await {
            Ok(api) => api,
            Err(unreached) => return refused(RunControlError::Unreached(unreached)),
        };
        let asked = daemon_proto::v1::Run {
            name: run.to_string(),
            ..daemon_proto::v1::Run::default()
        };
        // The command's own stops when it hears them already (ruling 114: a
        // stop heard before the follow began asks the daemon to stop the
        // run at once); else heard from here on.
        let (heard, hearing, unheard, signal) = match stops {
            Some(stops) => {
                let signal = stops.signal().map(|signal| signal.name().to_string());
                let heard: run_control::client::Heard<'static> = if signal.is_some() {
                    Box::pin(std::future::pending())
                } else {
                    stops.heard()
                };
                let unheard = stops.unheard().map(unheard_notice).into_iter().collect();
                (heard, None, unheard, signal)
            }
            None => {
                let (heard, hearing, unheard) = heard_stops(wiring);
                (heard, hearing, unheard, None)
            }
        };
        let mut done = run_control::client::followed(&api, &asked, heard, signal).await;
        if let Some(hearing) = hearing {
            hearing.abort();
        }
        done.notices.splice(0..0, unheard);
        done
    })
}

/// `request` with the agent and profile it names as a person types them
/// (`library_api::names`): a full name `list` printed is taken as the short
/// text it stands for, one in another project refused, so the daemon plans
/// the run as it plans the short form.
pub fn named_in(parent: &str, request: &OneShot) -> Result<OneShot, Box<RunControlError>> {
    let refused = |error| {
        Box::new(failed(cli_support::Failure::new(
            error,
            cli_support::Exit::REFUSED,
        )))
    };
    let mut request = request.clone();
    request.run.agent =
        library_api::names::agent_text(parent, &request.run.agent).map_err(refused)?;
    request.run.profile =
        library_api::names::profile_text(parent, &request.run.profile).map_err(refused)?;
    Ok(request)
}

/// A command's failure, as the run's error: its diagnostic, exit and
/// refusals, said as they were.
pub fn failed(failure: cli_support::Failure) -> RunControlError {
    RunControlError::Hosted(Box::new(run_control::HostedEnd {
        report: Report::of(&*failure.cause),
        exit: failure.exit,
        refusals: failure
            .refusals
            .iter()
            .map(|refusal| Report::of(&**refusal))
            .collect(),
    }))
}

/// What is said when no signal can be heard: `why`.
fn unheard_notice(why: &str) -> library_application::Notice {
    library_application::Notice::SignalsDeaf {
        cause: why.to_string(),
    }
}

/// The first of the signals that stop a one-shot (all three), once heard,
/// by its name; the task that hears them for the command's whole run (so
/// none ends it by its default, and a second changes nothing); and the
/// notice that none can be heard, when none can.
fn heard_stops(
    wiring: &Wiring,
) -> (
    run_control::client::Heard<'static>,
    Option<tokio::task::JoinHandle<()>>,
    Vec<library_application::Notice>,
) {
    let mut signals = match wiring.fs().os().signals(&signals::HEARD) {
        Ok(signals) => signals,
        Err(e) => {
            return (
                Box::pin(std::future::pending()),
                None,
                vec![unheard_notice(&e.to_string())],
            )
        }
    };
    let (tell, heard) = tokio::sync::oneshot::channel::<&'static str>();
    let hearing = tokio::spawn(async move {
        let mut tell = Some(tell);
        loop {
            let signal = signals.recv().await;
            if signals::STOP_ONE_SHOT.contains(&signal) {
                if let Some(tell) = tell.take() {
                    let _ = tell.send(signal.name());
                }
            }
        }
    });
    let heard = Box::pin(async move {
        match heard.await {
            Ok(name) => name.to_string(),
            Err(_) => std::future::pending().await,
        }
    });
    (heard, Some(hearing), Vec::new())
}

#[cfg(test)]
#[path = "oneshot.test.rs"]
mod tests;

/// The user's settings files as the caller's places name them, read once for
/// a run: what its enqueue records on the user-settings stream.
struct UserFiles(Vec<run_ports::SettingsFile>);

impl run_ports::SettingsFiles for UserFiles {
    fn read(&self) -> Vec<run_ports::SettingsFile> {
        self.0.clone()
    }
}

/// claude's settings, opencode's config and opencode's `model.json`, each
/// where the caller's environment says: its bytes when it is there, none when
/// it is not (so a file deleted since the last launch is seen to be gone). A
/// file that is there and does not read is left out, for it is not gone.
fn user_files(wiring: &Wiring) -> Vec<run_ports::SettingsFile> {
    use run_ports::SettingsFileKind;
    let env = wiring.env();
    let state = env.non_empty("XDG_STATE_HOME").and_then(|v| v.to_str());
    let home = wiring.user_home();
    let home = home.as_deref().and_then(Path::to_str);
    [
        (
            SettingsFileKind::Claude,
            claude_settings_path(wiring).map(|path| path_text(&path)),
        ),
        (
            SettingsFileKind::OpencodeConfig,
            opencode_config_path(wiring),
        ),
        (
            SettingsFileKind::OpencodeModel,
            engine_opencode::user_model_file(home, state, wiring.os_name()),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, path)| {
        let path = path?;
        let bytes = match wiring.fs().read(Path::new(&path)) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        Some(run_ports::SettingsFile { kind, path, bytes })
    })
    .collect()
}
