//! The user daemon (D18), as the hidden `ctxloom daemon` noun:
//!
//! - `serve`: be the daemon ([`serve`]); a client spawns it ([`ensure`]);
//! - `status`, `stop`: whether one serves, and ask it to stop or drain;
//! - `resolve`: register this project with it, or recheck it (tests and
//!   diagnosis).
//!
//! The user's child verbs are `session launch|send|clear|close` (slice 4
//! U3, S2, S19), clients of the daemon ([`child_caller`]); the hidden
//! `daemon launch|send|close|clear` are gone (owner ruling s4-Q13, hard
//! migrate).

pub mod broker_files;
/// The pin of the broker, a crate of its own (`broker-pin`), kept at this path for the callers.
pub use broker_pin;
pub mod drain;
mod home_config;
pub use home_config::{config_unreadable, home_config, scope_settings};
pub mod files;
pub mod flush;
pub mod heard;
mod runner_hosts;
mod runner_spec;
mod runner_streams;
/// How a runner meets the daemon's absence, as the daemon hosting it sets it.
pub use runner_core::Outage;
pub use runner_spec::{child_spec_of, child_spec_wire, launch_context_wire};
pub mod runtime;
pub use runner_hosts::{DaemonReach, ProcessHosts, RunnerHandoff, SpawnRunners, RUNNER_VERB};
pub use runner_streams::RegistryStreams;

use files::{instance_lock_path, DaemonFiles};

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cli_support::Failure;
use cli_support::{Exit, ExitClass};
use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_api_client::Backoff;
use daemon_ports::{Daemons, Unreached};
use file_system::Open;
pub use hook_sink_grpc::Health;
use os::Mode;
use process_env::EnvSnapshot;
use sessions::ProjectName;

use crate::{LibError, Wiring};

/// How fast a daemon runs: its idle limit, how often it looks at its stores,
/// and how long a drain waits for a busy child before it hands it over.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub idle: Duration,
    pub poll: Duration,
    pub hand_over: Duration,
}

/// What `ctxloom daemon serve` runs: the daemon's composition
/// (`ctxloom-daemon`'s `serve`), handed to the command line by the binary,
/// which is the one composition root of both programs. The CLI's own wiring
/// opens no store and starts no kernel: it only reaches the daemon.
pub type Serve = fn(&Arc<EnvSnapshot>, &str, Pace) -> Result<Exit, Failure>;

/// What the daemon's composition gives the command line, handed in by the
/// binary (the composition root of both programs): `ctxloom-wiring` itself
/// opens no store and hosts no kernel, so it cannot serve a daemon, name the
/// store's legacy files or run the tests' store commands.
#[derive(Clone, Copy)]
pub struct DaemonEntry {
    pub serve: Serve,
    /// The hidden `test` commands that read or write the store: the field is
    /// there in every build, so the daemon crate (whose `test-support` is its
    /// own) and this crate (whose `test-support` a build of fewer crates than
    /// the workspace's can turn on alone) always agree on the entry's shape;
    /// what it holds is test-support's alone.
    pub store_tests: StoreTests,
}

/// What the daemon's composition hands for the hidden `test` commands that
/// read or write the store: nothing in a build without `test-support` (a
/// zero-size struct, no hook and no store verb compiled in), the hook with it.
#[derive(Clone, Copy)]
pub struct StoreTests {
    #[cfg(feature = "test-support")]
    hook: crate::store_verb::StoreTest,
}

impl StoreTests {
    /// No store test commands: they fail.
    pub const fn none() -> StoreTests {
        StoreTests {
            #[cfg(feature = "test-support")]
            hook: |_, _, _, _| {
                Err(failed(LibError::NoRuntime {
                    detail: NO_DAEMON.to_string(),
                }))
            },
        }
    }

    /// The daemon's own `hook`.
    #[cfg(feature = "test-support")]
    pub const fn of(hook: crate::store_verb::StoreTest) -> StoreTests {
        StoreTests { hook }
    }

    /// What runs a store test command.
    #[cfg(feature = "test-support")]
    pub fn hook(&self) -> crate::store_verb::StoreTest {
        self.hook
    }
}

impl DaemonEntry {
    /// No daemon composition: `daemon serve` fails and the store's test
    /// commands fail. What a command line built
    /// without the daemon crate (a wiring test) has.
    pub const NONE: DaemonEntry = DaemonEntry {
        serve: no_daemon,
        store_tests: StoreTests::none(),
    };
}

const NO_DAEMON: &str = "this command line was built without the daemon's composition";

pub fn no_daemon(_: &Arc<EnvSnapshot>, _: &str, _: Pace) -> Result<Exit, Failure> {
    Err(failed(LibError::NoRuntime {
        detail: NO_DAEMON.to_string(),
    }))
}

/// The stack the daemon serves on (a hosted session's is the same size).
pub const DAEMON_STACK: usize = 16 * 1024 * 1024;

/// The noun.
pub const NOUN: &str = "daemon";

/// The variables a spawned daemon is given of its spawner's (D-N45), as
/// the platform compares names: how to find programs, temp space and locale,
/// and on Windows what a program needs to start
/// (`run_ports::WINDOWS_STARTUP_VARIABLES`, kept beside these). Never the
/// spawner's home or its confinement (`HOME`, `USERPROFILE`, `APPDATA`,
/// `LOCALAPPDATA`, the XDG bases): the daemon's home is the ACCOUNT's (M4,
/// one daemon per OS user), whoever spawned it.
///
/// No seal key crosses (owner ruling 2026-11-27): each project's key is the
/// one ctxloom generated for it in its home, or its trusted `.env`'s, which
/// the daemon reads.
const DAEMON_ENV: [&str; 4] = ["PATH", "TMPDIR", "LANG", "LC_ALL"];

/// S16: how long a hook spends, in all, reaching a daemon (rediscovering
/// it, or spawning one and waiting) and delivering, before it fails open.
pub const HOOK_BOUND: Duration = Duration::from_secs(10);

/// What a delivery is left of [`HOOK_BOUND`] after the longest spawn wait.
pub const DELIVERY_MARGIN: Duration = Duration::from_secs(2);

/// How long a client waits for a daemon it spawned to answer its health
/// check: what [`HOOK_BOUND`] leaves once a delivery has its margin.
pub const SPAWN_WAIT: Duration = HOOK_BOUND.saturating_sub(DELIVERY_MARGIN);

/// Whether the endpoint a discovery file names accepts a connection within
/// [`HEALTH_WAIT`]: a stale file (a killed daemon's) names a port nothing
/// listens on, so it is no daemon that holds the lock and does not answer.
pub fn listens(found: &run_ports::Discovery) -> bool {
    let address = found
        .endpoint
        .strip_prefix("https://")
        .unwrap_or(&found.endpoint);
    address
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|addr| std::net::TcpStream::connect_timeout(&addr, HEALTH_WAIT).is_ok())
}

/// How long the supervisor lets one health check of its server take. A
/// stuck loop answers NOT_SERVING or not at all, and the supervisor kills
/// only a server that stays so for its whole grace over several looks, so a
/// longer check delays a real kill by seconds; a short one turns a loaded
/// machine (load near 30: a TLS handshake that outlasts a second) into Down,
/// and Down into a kill of a healthy server.
pub const SUPERVISED_HEALTH_WAIT: Duration = Duration::from_secs(5);

/// How long one health check of a daemon may take (a loopback TLS
/// handshake and one call; a stale port refuses at once).
pub const HEALTH_WAIT: Duration = Duration::from_secs(1);

/// The environment a spawned daemon is given of its spawner's `vars`
/// (D-N45): what it needs to run, named as `flavor` compares names (so
/// Windows' `Path` is `PATH`), and ctxloom's `home` when the spawner set
/// one (its `CTXLOOM_DATA_DIR`; with none the daemon serves the account's home,
/// [`daemon_home`]). Nothing else of the spawner's crosses: a child's
/// environment is its launcher's (S6).
pub fn daemon_env<N: AsRef<OsStr>, V: AsRef<OsStr>>(
    flavor: os::Flavor,
    vars: impl IntoIterator<Item = (N, V)>,
    home: Option<&Path>,
) -> Vec<(OsString, OsString)> {
    let kept: Vec<String> = DAEMON_ENV
        .iter()
        .chain(run_ports::WINDOWS_STARTUP_VARIABLES)
        .map(|name| flavor.env_key(name))
        .collect();
    let mut env: Vec<(OsString, OsString)> = vars
        .into_iter()
        .filter(|(name, _)| {
            name.as_ref()
                .to_str()
                .is_some_and(|name| kept.contains(&flavor.env_key(name)))
        })
        .map(|(name, value)| (name.as_ref().to_os_string(), value.as_ref().to_os_string()))
        .collect();
    if let Some(home) = home {
        env.push((
            run_ports::DATA_DIR_VARIABLE.into(),
            home.as_os_str().to_os_string(),
        ));
    }
    env
}

/// The environment a runner process is given to find the daemon that serves
/// after the one that spawned it dies (it redials by the home's discovery
/// file): the daemon's own `home` and, in a test, the places a test moved the
/// discovery to. Nothing of its spawner's crosses.
pub fn runner_reach_env(env: &EnvSnapshot, home: &Path) -> Vec<(OsString, OsString)> {
    let mut reach = vec![(
        OsString::from(run_ports::DATA_DIR_VARIABLE),
        home.as_os_str().to_os_string(),
    )];
    if let Some(dir) = instance_override(env) {
        reach.push((files::INSTANCE_DIR_VARIABLE.into(), dir.into_os_string()));
    }
    #[cfg(feature = "test-support")]
    if let Some(account) = account_home(env) {
        reach.push((ACCOUNT_HOME_VARIABLE.into(), account.into_os_string()));
    }
    reach
}

/// The test-support variable moving every ctxloom clock on by a span of the
/// duration grammar (`3h`, `2d`, `90m`, `0s`): the daemon's (a kept trash
/// slot's age, G12), and the screen of `top`. Passed on to a daemon a
/// command starts. A bare integer or a negative span is refused, so a clock
/// only ever moves on ([`clock_offset`]).
#[cfg(feature = "test-support")]
pub const CLOCK_OFFSET_VARIABLE: &str = "CTXLOOM_TEST_CLOCK_OFFSET";

/// How far `env` moves the clocks on: nothing when unset, else the span it
/// names. The ONE reader of [`CLOCK_OFFSET_VARIABLE`]; the shipped binary
/// has no offset and never reads it.
#[cfg(feature = "test-support")]
pub fn clock_offset(
    env: &process_env::EnvSnapshot,
) -> Result<std::time::Duration, duration_text::DurationError> {
    match env.non_empty(CLOCK_OFFSET_VARIABLE) {
        None => Ok(std::time::Duration::ZERO),
        Some(text) => duration_text::parse(&text.to_string_lossy()),
    }
}

/// The shipped binary's clocks are the system's.
#[cfg(not(feature = "test-support"))]
pub fn clock_offset(
    _: &process_env::EnvSnapshot,
) -> Result<std::time::Duration, duration_text::DurationError> {
    Ok(std::time::Duration::ZERO)
}

/// How long a run's lease lasts in seconds, as `env` says it: under
/// test-support `CTXLOOM_TEST_LEASE_SECONDS`, else (and always in the shipped
/// binary) [`run_ports::LEASE_SECONDS`]. The ONE reader of the variable.
#[cfg(feature = "test-support")]
pub fn lease_seconds(env: &process_env::EnvSnapshot) -> u32 {
    run_ports::lease_seconds(
        env.non_empty(run_ports::TEST_LEASE_VARIABLE)
            .map(|text| text.to_string_lossy().into_owned())
            .as_deref(),
    )
}

/// The shipped binary's leases last [`run_ports::LEASE_SECONDS`].
#[cfg(not(feature = "test-support"))]
pub fn lease_seconds(_: &process_env::EnvSnapshot) -> u32 {
    run_ports::LEASE_SECONDS
}

/// The test-support variable naming the OS account's home, so a test's
/// temporary home is the account's for the daemon (and a test can tell the
/// account's home from a moved HOME). Read only under `test-support`.
#[cfg(feature = "test-support")]
pub const ACCOUNT_HOME_VARIABLE: &str = "CTXLOOM_TEST_ACCOUNT_HOME";

/// The OS account's home, as the system keeps it (rust-support's
/// `Os::user_home`: the account database's, never `HOME` or `USERPROFILE`,
/// so a process whose HOME was moved still finds the account's); none when
/// the account has none. One daemon per OS USER: the single-instance lock
/// and the daemon's own home are derived from it.
#[cfg(not(feature = "test-support"))]
pub fn account_home(_: &EnvSnapshot) -> Option<PathBuf> {
    os::host().user_home().ok()
}

/// Under `test-support` the account's home is the test's
/// ([`ACCOUNT_HOME_VARIABLE`]), else the directory holding the process's
/// `CTXLOOM_DATA_DIR` when that is a `.ctxloom` (an engine's hook processes carry
/// it, their HOME being the session home), else the process's HOME (each
/// test's temporary home), never the real account's: where that would be the
/// real account's ctxloom home under a declared harness
/// ([`refuse_real_home`]) the account has no home, so no test reaches the real
/// account's lock or files.
#[cfg(feature = "test-support")]
pub fn account_home(env: &EnvSnapshot) -> Option<PathBuf> {
    env.non_empty(ACCOUNT_HOME_VARIABLE)
        .or_else(|| {
            let home = std::path::Path::new(env.non_empty(run_ports::DATA_DIR_VARIABLE)?);
            if home.file_name()? == config_files::APP_DIR_NAME {
                home.parent().map(std::path::Path::as_os_str)
            } else {
                None
            }
        })
        .or_else(|| env.home())
        .map(PathBuf::from)
        .filter(|home| refuse_real_home(env, &home.join(config_files::APP_DIR_NAME)).is_ok())
}

/// The account's default ctxloom home, `<account home>/.ctxloom`: where the
/// single-instance lock and the discovery file are, and the daemon's own
/// home when it is given none.
pub fn account_data_dir(env: &EnvSnapshot) -> Option<PathBuf> {
    account_home(env).map(|home| home.join(config_files::APP_DIR_NAME))
}

/// The daemon's ctxloom home (M4): `CTXLOOM_DATA_DIR` when it was given one
/// (its spawner's, [`daemon_env`]), else the ACCOUNT's default
/// ([`account_data_dir`]), never its HOME: the daemon serves the account,
/// whoever spawned it.
pub fn daemon_home(env: &EnvSnapshot) -> Option<PathBuf> {
    env.non_empty(run_ports::DATA_DIR_VARIABLE)
        .map(PathBuf::from)
        .or_else(|| account_data_dir(env))
}

/// The test-support variable that makes the daemon's start die or deepen
/// (CI on Windows, 2026-11-19): `panic` panics on the daemon's thread before
/// it serves; `stack:<MiB>` uses that much of its stack first (more than
/// the thread has overflows it). Passed on to a daemon a command starts.
#[cfg(feature = "test-support")]
pub const START_VARIABLE: &str = "CTXLOOM_TEST_DAEMON_START";

/// The variable a client passes on as the spawned daemon's idle time, in
/// seconds (the tests' short one).
const IDLE_VARIABLE: &str = "CTXLOOM_DAEMON_IDLE_SECONDS";

pub fn failed(cause: impl coded_diagnostic::Diagnostic + 'static) -> Failure {
    Failure::new(cause, Exit::FAILED)
}

/// How long one call to the daemon may take.
const CALL_WAIT: Duration = Duration::from_secs(5);

/// How many git invocations one scratch worktree's removal may take
/// (resolve, inspect, the merge checks, `worktree remove`, `branch -d`).
const GIT_CALLS_PER_WORKTREE: u64 = 6;

/// How many scratch worktrees a destroy's deadline is sized for, every git
/// invocation of each taking its whole timeout.
const WORKTREES_BOUNDED: u64 = 10;

/// How long one destroy call (`DeleteSession`, `SweepSessions`, `PruneSessions`) may take:
/// its worktrees' git, each invocation bounded by worktree-git's own
/// timeout, plus a read's wait as headroom (half an hour and five seconds).
const DESTROY_WAIT: Duration = Duration::from_secs(
    worktree_git::DEFAULT_TIMEOUT.as_secs() * GIT_CALLS_PER_WORKTREE * WORKTREES_BOUNDED
        + CALL_WAIT.as_secs(),
);

/// How long a client waits for a daemon of another version it stopped to
/// exit (M3).
const STOPPED_WAIT: Duration = Duration::from_secs(8);

/// The daemon `found` names, as a client calls it: each request made on
/// the user's behalf filled with `caller` (owner, 2026-11-18) and offering
/// `offer` ([`own_offer`]).
pub fn client_of(
    found: &run_ports::Discovery,
    caller: daemon_proto::v1::Caller,
    offer: daemon_proto::Packages,
) -> daemon_client::DaemonClient {
    daemon_client::DaemonClient::new(found, CALL_WAIT, offer)
        .destroying(DESTROY_WAIT)
        .filling(caller)
}

/// The daemon `found` names, as a command calls it: the warnings each of
/// its answers carries heard, to be said as the command ends (OD-55).
pub fn hearing_client_of(
    found: &run_ports::Discovery,
    caller: daemon_proto::v1::Caller,
    offer: daemon_proto::Packages,
) -> daemon_client::DaemonClient {
    client_of(found, caller, offer).hearing(std::sync::Arc::new(heard::hear))
}

/// `future`, on a runtime of its own.
pub fn block_on<T>(future: impl std::future::Future<Output = T>) -> Result<T, Failure> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map(|runtime| runtime.block_on(future))
        .map_err(|e| {
            failed(LibError::NoRuntime {
                detail: e.to_string(),
            })
        })
}

/// A client's call that came to nothing, as the command's failure.
pub fn called(error: daemon_api_client::CallError) -> Failure {
    let exit = error.exit();
    Failure::new(error, exit)
}

/// The stamp this client compares with the daemon's (M3): the binary's,
/// or, under test-support, the one a test names.
#[cfg(feature = "test-support")]
pub fn own_stamp<'a>(env: &'a EnvSnapshot, stamp: &'a str) -> &'a str {
    env.utf8(STAMP_VARIABLE)
        .filter(|s| !s.is_empty())
        .unwrap_or(stamp)
}

#[cfg(not(feature = "test-support"))]
pub fn own_stamp<'a>(_: &'a EnvSnapshot, stamp: &'a str) -> &'a str {
    stamp
}

/// The stamp of the running build, declared once by the binary
/// ([`declare_build`]).
static BUILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Declare the stamp of the running build: what a give-up record of the
/// daemon's supervisor is compared with ([`give_up_refusal`]) wherever a
/// client would start a daemon, a hook's path included, which holds no stamp
/// of its own. The binary declares it once, before any command runs; a
/// second declaration is ignored.
pub fn declare_build(stamp: &str) {
    let _ = BUILD.set(stamp.to_string());
}

/// The running build's stamp as this client compares it ([`own_stamp`]), none
/// before [`declare_build`] (a client with no build declared refuses no
/// start).
fn own_build(env: &EnvSnapshot) -> Option<String> {
    BUILD.get().map(|stamp| own_stamp(env, stamp).to_string())
}

/// Why a daemon of the build `stamp` is not to be started: its supervisor
/// gave up on it and left a record ([`run_ports::GiveUp`]). A record of another
/// build is stale (a new install may have fixed the cause) and is removed;
/// none, or one this build cannot read, refuses nothing.
pub fn give_up_refusal(files: &DaemonFiles, stamp: &str) -> Option<LibError> {
    let record = files.give_up()?;
    if record.stamp != stamp {
        let _ = files.clear_give_up();
        return None;
    }
    Some(LibError::DaemonGaveUp {
        at: record.at_text(),
        why: record.why,
    })
}

/// The variable a test names a client's stamp by (M3's skew, on demand).
#[cfg(feature = "test-support")]
const STAMP_VARIABLE: &str = "CTXLOOM_TEST_STAMP";

/// The packages this client offers every daemon it calls: the build's, or,
/// under test-support, those a test names (see [`offered_with`]).
#[cfg(feature = "test-support")]
pub fn own_offer(env: &EnvSnapshot) -> daemon_proto::Packages {
    offered_with(env, daemon_api_contract::offer(), OFFER_VARIABLE)
}

#[cfg(not(feature = "test-support"))]
pub fn own_offer(_: &EnvSnapshot) -> daemon_proto::Packages {
    daemon_api_contract::offer()
}

/// The packages a hosted runner, and a terminal run's client, offer the
/// runner service: [`daemon_api_contract::runner_offer`], or, under
/// test-support, those a test names (`CTXLOOM_TEST_RUNNER_OFFER`).
#[cfg(feature = "test-support")]
pub fn runner_offer_of(env: &EnvSnapshot) -> daemon_proto::Packages {
    offered_with(
        env,
        daemon_api_contract::runner_offer(),
        RUNNER_OFFER_VARIABLE,
    )
}

#[cfg(not(feature = "test-support"))]
pub fn runner_offer_of(_: &EnvSnapshot) -> daemon_proto::Packages {
    daemon_api_contract::runner_offer()
}

/// `base`, each package a test names replacing its family's: those in the
/// variable `variable` (comma separated) and in the file
/// [`OFFER_FILE_VARIABLE`] names, which is read at each call, so a test changes
/// what a client already running offers to the daemon it next reaches.
#[cfg(feature = "test-support")]
fn offered_with(
    env: &EnvSnapshot,
    base: daemon_proto::Packages,
    variable: &str,
) -> daemon_proto::Packages {
    let mut offer: Vec<String> = base.iter().map(str::to_string).collect();
    let from_file = env
        .non_empty(OFFER_FILE_VARIABLE)
        .and_then(|path| {
            let fs = env
                .cwd()
                .and_then(|cwd| file_system::Os::new(os::host(), &cwd))
                .ok()?;
            file_system::Fs::read_to_string(&fs, std::path::Path::new(path)).ok()
        })
        .unwrap_or_default();
    let named = env.utf8(variable).unwrap_or_default();
    for named in named
        .split(',')
        .chain(from_file.split([',', '\n']))
        .map(str::trim)
        .filter(|package| !package.is_empty())
    {
        let family = named.rsplit_once('.').map_or(named, |(family, _)| family);
        offer.retain(|package| package.rsplit_once('.').map(|(f, _)| f) != Some(family));
        offer.push(named.to_string());
    }
    daemon_proto::Packages::of(offer)
}

/// The variable a test names a client's packages by.
#[cfg(feature = "test-support")]
const OFFER_VARIABLE: &str = "CTXLOOM_TEST_OFFER";

/// The variable a test names a runner's packages by.
#[cfg(feature = "test-support")]
pub const RUNNER_OFFER_VARIABLE: &str = "CTXLOOM_TEST_RUNNER_OFFER";

/// The variable a test names a file by whose packages a client offers, read
/// at each call (comma or line separated).
#[cfg(feature = "test-support")]
const OFFER_FILE_VARIABLE: &str = "CTXLOOM_TEST_OFFER_FILE";

/// The serving daemon `found`, reconciled with this client's stamp `own`: of
/// another build and idle, it is stopped and waited out (the next `ensure`
/// starts this one's); busy, it is used when it accepts this client's offer
/// ([`own_offer`] of `env`), whatever its build, and the command is refused
/// when it does not (`daemon_api_client::reconcile`).
pub fn reconciled(
    files: &DaemonFiles,
    found: Option<&run_ports::Discovery>,
    own: &str,
    env: &EnvSnapshot,
) -> Result<(), Failure> {
    let Some(found) = found else {
        return Ok(());
    };
    // Its calls (`GetDaemon`, `StopDaemon`) carry no caller, and offer the
    // daemon API's family alone.
    let outcome = block_on(daemon_api_client::reconcile(
        &hearing_client_of(
            found,
            daemon_proto::v1::Caller::default(),
            daemon_api_contract::offer(),
        ),
        own,
        &found.stamp,
        &own_offer(env),
    ))?;
    match outcome {
        Ok(daemon_api_client::Reconciled::Same | daemon_api_client::Reconciled::Permitted) => {
            Ok(())
        }
        Ok(daemon_api_client::Reconciled::Stopped) => {
            let deadline = Instant::now() + STOPPED_WAIT;
            while Instant::now() < deadline && files.discovery().is_some_and(|d| live(&d)) {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(())
        }
        Err(skew) => {
            let exit = skew.exit();
            Err(Failure::new(skew, exit))
        }
    }
}

/// Whether a client waits on for a daemon to advertise itself once the one
/// it spawned has exited with the status `code` (`None`: a signal's): only
/// when that one lost the single-instance lock to another daemon, which is
/// the one to wait for. Any other exit means no daemon is coming of this
/// spawn, so the client stops waiting (the daemon cluster's cap, owner
/// ruling 2026-11-18: it waited out all of [`SPAWN_WAIT`] for a daemon that
/// had died at once).
pub fn spawn_waits_on(code: Option<i32>) -> bool {
    let held = LibError::DaemonInstanceHeld {
        lock: String::new(),
    };
    code == Some(i32::from(held.exit().code(false)))
}

/// The single-instance lock of `wiring`'s ACCOUNT ([`instance_lock_path`]
/// under [`account_data_dir`], its ctxloom home where the account has none), a
/// test's override first.
pub fn instance_lock(wiring: &Wiring) -> PathBuf {
    let account = account_data_dir(wiring.env());
    let base = account.as_deref().unwrap_or(wiring.home());
    instance_lock_path(base, instance_override(wiring.env()).as_deref())
}

/// The directory a test names for the single-instance lock
/// ([`files::INSTANCE_DIR_VARIABLE`]); compiled out of the shipped binary.
#[cfg(feature = "test-support")]
pub fn instance_override(env: &EnvSnapshot) -> Option<PathBuf> {
    env.non_empty(files::INSTANCE_DIR_VARIABLE)
        .map(PathBuf::from)
}

/// The shipped binary has no override: the account's place alone.
#[cfg(not(feature = "test-support"))]
pub fn instance_override(_: &EnvSnapshot) -> Option<PathBuf> {
    None
}

/// The daemon files of `wiring`'s home, its account's single-instance lock.
pub fn files_of(wiring: &Wiring) -> DaemonFiles {
    DaemonFiles::with_instance(wiring.fs(), wiring.home(), instance_lock(wiring))
}

/// The live daemon `files` advertise, if one serves; refused when it serves
/// another ctxloom home than `wiring`'s (one daemon per OS user, so this
/// command is never given a second).
pub fn serving(
    wiring: &Wiring,
    files: &DaemonFiles,
) -> Result<Option<run_ports::Discovery>, Failure> {
    serving_here(wiring, files).map_err(|refused| Failure::new(refused, Exit::REFUSED))
}

/// [`serving`]'s answer, its refusal the wiring's own: the daemon is READY,
/// the one a call may be made to.
pub fn serving_here(
    wiring: &Wiring,
    files: &DaemonFiles,
) -> Result<Option<run_ports::Discovery>, LibError> {
    serving_by(wiring, files, |found| {
        callable_health(found) == Health::Ready
    })
}

/// The daemon the discovery file names while it is ALIVE, warming or ready,
/// asking its health as [`live_patiently`] does: what a client that never
/// starts a daemon (`daemon stop`, `status`) needs, for a daemon
/// still warming holds the store open and is to be stopped like any other.
fn serving_patiently(
    wiring: &Wiring,
    files: &DaemonFiles,
) -> Result<Option<run_ports::Discovery>, LibError> {
    serving_by(wiring, files, |found| {
        live_patiently(
            found,
            |found, within| health_within(found, within).is_alive(),
            listens,
        )
    })
}

/// The pid of a daemon of this home that is alive (warming or ready), asked patiently, else none:
/// what a command that must not run beside a daemon (`library migrate`) refuses on. A daemon of
/// another home is not this home's, and an unreadable discovery is none.
pub fn serving_patient(wiring: &Wiring) -> Option<u32> {
    serving_patiently(wiring, &files_of(wiring))
        .ok()
        .flatten()
        .map(|found| found.pid)
}

fn serving_by(
    wiring: &Wiring,
    files: &DaemonFiles,
    alive: impl Fn(&run_ports::Discovery) -> bool,
) -> Result<Option<run_ports::Discovery>, LibError> {
    let Some(found) = files.read_discovery()?.filter(|found| alive(found)) else {
        return Ok(None);
    };
    let home = wiring.home().display().to_string();
    if found.home == home {
        Ok(Some(found))
    } else {
        Err(LibError::DaemonOtherHome {
            home,
            daemon_home: found.home,
        })
    }
}

/// The user's daemon as a command reaches it (daemon-ports' `Daemons`,
/// slice 2 step 6): the discovery file's, if it is live (health) and this
/// home's; else, for a call, one spawned and waited for (S16's bound), a
/// daemon of another version stopped first when it is idle (M3). A child's
/// reach (`CTXLOOM_SESSION` set, [`Reach::is_child`]) is connect-only: it
/// spawns, stops and replaces no daemon.
pub struct Reach<'a> {
    wiring: &'a Wiring,
    stamp: String,
    /// Whether this reach is a session's MCP server's (it calls as an MCP
    /// client). Whether it is connect-only is [`Reach::is_child`]'s.
    never_stops: bool,
    /// Whether reaching the daemon delivers the home's holds first, once a
    /// process (s4-Q14, H3): every command's but the `daemon` noun's own,
    /// which look at the daemon and change nothing.
    flushes: bool,
    /// Whether the daemon's warnings its answers carry are heard, to be
    /// said on stderr as the command ends (OD-55): every command's but
    /// `daemon status`'s, which shows them in its answer.
    hears: bool,
}

impl<'a> Reach<'a> {
    /// The daemon of `wiring`'s home, as this client of stamp `stamp` (the
    /// binary's; a test's own under test-support) reaches it.
    pub fn new(wiring: &'a Wiring, stamp: &str) -> Reach<'a> {
        Reach {
            wiring,
            stamp: own_stamp(wiring.env(), stamp).to_string(),
            never_stops: false,
            flushes: true,
            hears: true,
        }
    }

    /// The delays this client waits between looks for a daemon that is not
    /// there (a watch lost, a screen with none to show), computed from the
    /// most it waits ([`Wiring::daemon_wait`]).
    pub fn backoff(&self) -> Backoff {
        Backoff::for_deadline(self.wiring.daemon_wait())
    }

    /// The stamp this client compares with the daemon's (M3).
    pub fn stamp(&self) -> &str {
        &self.stamp
    }

    /// This reach as the `daemon` noun's own verbs make it (`status`,
    /// `stop`, `resolve`): it delivers no hold on its way in.
    pub fn observing(self) -> Reach<'a> {
        Reach {
            flushes: false,
            ..self
        }
    }

    /// This reach as `daemon status` makes it: the daemon's warnings are
    /// its answer, not heard to be said on stderr.
    pub fn showing_warnings(self) -> Reach<'a> {
        Reach {
            hears: false,
            ..self
        }
    }

    /// The daemon `found` names, as this reach calls it: hearing the
    /// warnings its answers carry (OD-55), unless it shows them.
    fn client(&self, found: &run_ports::Discovery) -> daemon_client::DaemonClient {
        // A reach that never stops a daemon is a session's MCP server's.
        let kind = match self.never_stops {
            true => daemon_proto::v1::client::Kind::Mcp,
            false => daemon_proto::v1::client::Kind::Cli,
        };
        let caller = caller_of(self.wiring.env(), kind, &self.stamp);
        let offer = own_offer(self.wiring.env());
        match self.hears {
            true => hearing_client_of(found, caller, offer),
            false => client_of(found, caller, offer),
        }
    }

    /// The daemon `found` names, reached: the home's holds delivered to it
    /// first (H3), the first time this process reaches it.
    fn reached(&self, found: &run_ports::Discovery) -> daemon_client::DaemonClient {
        if self.flushes_on_the_way_in() {
            flush::on_the_way_in(self.wiring, &self.stamp, found);
        }
        self.client(found)
    }

    /// This reach as a session's MCP server makes it
    /// ([`daemon_api_client::reconcile_session`]): a daemon that accepts what
    /// this binary speaks used as it is, whatever its stamp; any other a
    /// typed mismatch; and no daemon stopped or replaced.
    pub fn never_stopping(self) -> Reach<'a> {
        Reach {
            never_stops: true,
            ..self
        }
    }

    /// Whether this reach is a child's: a session's MCP server, or any
    /// client run with `CTXLOOM_SESSION` set (owner, 2026-12-03). It is
    /// connect-only: it never spawns a daemon and never stops or replaces
    /// one for its version.
    fn is_child(&self) -> bool {
        self.never_stops || in_session(self.wiring.env())
    }

    /// Whether reaching the daemon delivers the home's holds first
    /// ([`flush::on_the_way_in`]). A child's reach does not: the flush takes
    /// each hold's lock and cuts its delivered prefix, both writes under a
    /// home a container child mounts read-only.
    fn flushes_on_the_way_in(&self) -> bool {
        self.flushes && !self.is_child()
    }

    /// Whether a daemon serves by the time a child's wait for its supervisor's
    /// restart is over ([`await_restart`], under the wiring's total).
    fn restarted(&self, files: &DaemonFiles) -> bool {
        await_restart(
            Patience::standard(self.wiring.daemon_wait()),
            || {
                files
                    .discovery()
                    .map_or(Health::Down, |found| callable_health(&found))
            },
            std::thread::sleep,
            say_waiting,
        )
    }

    /// The daemon log's path as a person reads it: under `~` when it is
    /// below the home.
    fn log(&self, files: &DaemonFiles) -> String {
        let log = files.log_path();
        match self.wiring.env().home().map(PathBuf::from) {
            Some(home) => match log.strip_prefix(&home) {
                Ok(below) => under_home(self.wiring.env().flavor(), below),
                Err(_) => log.display().to_string(),
            },
            None => log.display().to_string(),
        }
    }
}

/// Whether `env` is a session's child's (`CTXLOOM_SESSION` set): a hook, an
/// MCP server or any client run inside a session. Such a client only
/// connects to the daemon (owner, 2026-12-03, 2026-12-05): every path that
/// would start or replace one asks this first.
pub fn in_session(env: &EnvSnapshot) -> bool {
    env.non_empty(run_ports::SESSION_VARIABLE).is_some()
}

/// `below`, a path relative to the home, as a person reads it under `~`:
/// `~` and each of its components joined by `flavor`'s separator (`/`, or
/// `\` on Windows), so a Windows path never mixes the two.
pub fn under_home(flavor: os::Flavor, below: &Path) -> String {
    let separator = match flavor {
        os::Flavor::Unix => "/",
        os::Flavor::Windows => "\\",
    };
    std::iter::once("~".to_string())
        .chain(
            below
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned()),
        )
        .collect::<Vec<_>>()
        .join(separator)
}

/// A refusal of the wiring's, as the reach declines.
pub fn declined(refused: impl coded_diagnostic::Diagnostic + Send + Sync + 'static) -> Unreached {
    Unreached::Declined(Arc::new(refused))
}

/// What a reach does after reconciling its stamp with the daemon it found.
#[derive(Debug)]
enum AfterSkew {
    /// The daemon serves the call.
    Use,
    /// It was asked to stop: wait for it to go, then start one.
    AwaitExit,
    /// It could not be asked (no answer in the call's bound): the call goes
    /// on with the daemon found, whose versions every call negotiates, and
    /// the next command asks again.
    GoOn,
    /// It does not accept what this client offers, and may not be stopped:
    /// the call is refused.
    Decline(daemon_api_client::SkewError),
}

fn after_skew(
    reconciled: Result<daemon_api_client::Reconciled, daemon_api_client::SkewError>,
) -> AfterSkew {
    match reconciled {
        Ok(daemon_api_client::Reconciled::Same | daemon_api_client::Reconciled::Permitted) => {
            AfterSkew::Use
        }
        Ok(daemon_api_client::Reconciled::Stopped) => AfterSkew::AwaitExit,
        Err(daemon_api_client::SkewError::Call(_)) => AfterSkew::GoOn,
        Err(busy) => AfterSkew::Decline(busy),
    }
}

impl Daemons for Reach<'_> {
    type Api = daemon_client::DaemonClient;

    async fn serving(&self) -> Result<Option<daemon_client::DaemonClient>, Unreached> {
        let files = files_of(self.wiring);
        match serving_patiently(self.wiring, &files).map_err(declined)? {
            Some(found) => Ok(Some(self.reached(&found))),
            None => Ok(None),
        }
    }

    async fn reach(&self) -> Result<daemon_client::DaemonClient, Unreached> {
        let files = files_of(self.wiring);
        // A child starts no daemon, so one it does not find it waits for: its
        // supervisor restarts a daemon that was lost, within the total
        // ([`Wiring::daemon_wait`]; a child's default is fifteen minutes).
        // This wait is the only bound between a tool's call and a restart:
        // the per-call limit ([`CALL_WAIT`]) starts once a daemon is reached.
        if self.is_child() && !self.restarted(&files) {
            return Err(declined(LibError::ChildDaemonUnreachable {
                variable: run_ports::SESSION_VARIABLE.to_string(),
            }));
        }
        if let Some(found) = serving_here(self.wiring, &files).map_err(declined)? {
            // Its answers' warnings heard (OD-55).
            let api = self.client(&found);
            // A child's call is served by a daemon that accepts what it
            // offers and refused by any other: it never stops one.
            let reconciled = if self.is_child() {
                daemon_api_client::reconcile_session(
                    &api,
                    &self.stamp,
                    &found.stamp,
                    &own_offer(self.wiring.env()),
                )
                .await
            } else {
                daemon_api_client::reconcile(
                    &api,
                    &self.stamp,
                    &found.stamp,
                    &own_offer(self.wiring.env()),
                )
                .await
            };
            match after_skew(reconciled) {
                AfterSkew::Use => return Ok(self.reached(&found)),
                AfterSkew::AwaitExit => {
                    let deadline = Instant::now() + STOPPED_WAIT;
                    while Instant::now() < deadline && files.discovery().is_some_and(|d| live(&d)) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                AfterSkew::GoOn => {}
                AfterSkew::Decline(busy) => return Err(declined(busy)),
            }
        }
        // The one gate: a child (CTXLOOM_SESSION set) only connects. It
        // spawns nothing, so no installer's daemon swap is raced.
        if self.is_child() {
            return Err(declined(LibError::ChildDaemonUnreachable {
                variable: run_ports::SESSION_VARIABLE.to_string(),
            }));
        }
        let died = ensure(self.wiring, self.wiring.env());
        match serving_here(self.wiring, &files).map_err(declined)? {
            Some(found) => Ok(self.reached(&found)),
            None => Err(match died {
                Some(NotServing::TimedOut { phase, waited }) => {
                    declined(LibError::DaemonWaitExpired {
                        phase: phase.key().to_string(),
                        seconds: waited.as_secs(),
                    })
                }
                Some(NotServing::GaveUp(gave_up)) => declined(gave_up),
                Some(NotServing::Died(Died { status, tail })) => Unreached::Exited {
                    log: self.log(&files),
                    status,
                    tail,
                },
                None => Unreached::NotStarted {
                    log: self.log(&files),
                },
            }),
        }
    }
}

/// What a call to the daemon never carries of its caller's environment: a terminal's own server
/// password (opencode's TUI), which only its run client has a use for. The daemon logs and
/// records much of what it is sent.
const NEVER_SENT: [&str; 1] = ["OPENCODE_SERVER_PASSWORD"];

/// The caller's whole environment, as a call to the daemon carries it (S7), less [`NEVER_SENT`].
pub fn env_vars(env: &EnvSnapshot) -> daemon_proto::v1::EnvVars {
    daemon_proto::v1::EnvVars {
        vars: env
            .vars_utf8()
            .into_iter()
            .filter(|(name, _)| !NEVER_SENT.contains(&name.as_str()))
            .map(|(name, value)| daemon_proto::v1::EnvVar { name, value })
            .collect(),
    }
}

/// Which client this process is to the daemon (owner, 2026-11-18): `kind`,
/// the running binary's file name and directory (what a launch it asks for
/// runs for its hooks and leads its engine's `PATH` with), and its version
/// stamp (`stamp`, a test's own under test-support), which the daemon never
/// judges by (the packages a call offers are what the daemon agrees to).
pub fn calling_client(
    env: &EnvSnapshot,
    kind: daemon_proto::v1::client::Kind,
    stamp: &str,
) -> daemon_proto::v1::Client {
    let program = crate::program::running();
    daemon_proto::v1::Client {
        kind: kind as i32,
        program: program.name.clone(),
        program_dir: program.dir.clone(),
        version: own_stamp(env, stamp).to_string(),
    }
}

/// What every request this process makes on its user's behalf carries of
/// it (owner, 2026-11-18): its working directory, its whole environment
/// (S7) and [`calling_client`]; a command's own flags and presentable are its
/// request's.
pub fn caller_of(
    env: &EnvSnapshot,
    kind: daemon_proto::v1::client::Kind,
    stamp: &str,
) -> daemon_proto::v1::Caller {
    daemon_proto::v1::Caller {
        cwd: env
            .cwd()
            .map(|cwd| cwd.display().to_string())
            .unwrap_or_default(),
        env: Some(env_vars(env)),
        client: Some(calling_client(env, kind, stamp)),
        ..daemon_proto::v1::Caller::default()
    }
}

/// This command's client of the daemon (slice 2 step 6): `wiring`'s
/// project, its working directory and its whole environment. A project
/// with no identity yet is read as one where nothing is recorded (a session
/// read names no project, so it mints none: owner ruling 2026-11-14); one
/// that cannot be told is
/// outside a project, as before.
pub fn client<'a>(wiring: &'a Wiring, stamp: &str) -> daemon_api_client::Client<Reach<'a>> {
    client_reaching(wiring, Reach::new(wiring, stamp))
}

/// [`client`], reaching the daemon through `reach`.
pub fn client_reaching<'a>(
    wiring: &'a Wiring,
    reach: Reach<'a>,
) -> daemon_api_client::Client<Reach<'a>> {
    match wiring.registration() {
        Ok(Some(project)) => client_through(wiring, reach, Some(project)),
        Ok(None) | Err(LibError::ProjectUnnamed { .. }) => {
            client_through(wiring, reach, None).unnamed()
        }
        Err(_) => client_through(wiring, reach, None),
    }
}

/// A client of the daemon for `registration`'s project (none: outside one).
pub fn client_for<'a>(
    wiring: &'a Wiring,
    stamp: &str,
    registration: Option<daemon_proto::v1::ResolveProjectRequest>,
) -> daemon_api_client::Client<Reach<'a>> {
    client_through(wiring, Reach::new(wiring, stamp), registration)
}

/// [`client_for`], reaching the daemon through `reach`.
pub fn client_through<'a>(
    wiring: &'a Wiring,
    reach: Reach<'a>,
    registration: Option<daemon_proto::v1::ResolveProjectRequest>,
) -> daemon_api_client::Client<Reach<'a>> {
    let caller = caller_of(
        wiring.env(),
        daemon_proto::v1::client::Kind::Cli,
        reach.stamp(),
    );
    retrying(
        wiring,
        daemon_api_client::Client::new(reach, registration, caller)
            .with_request_ids(Box::new(request_id)),
    )
}

/// The client, its call made once more on a new daemon if this one could
/// not be reached (S8); under test-support, not when the command's
/// environment sets `CTXLOOM_TEST_NO_RETRY` (step 10b's harness: what a
/// killed daemon left is left).
/// And, under test-support, the program `CTXLOOM_TEST_BEFORE_RETRY` names
/// run (and waited for) before that one retry (step 10c U13's harness: a
/// person's hand edit between the daemon's loss and the write sent again).
#[cfg(feature = "test-support")]
pub fn retrying<'a>(
    wiring: &Wiring,
    client: daemon_api_client::Client<Reach<'a>>,
) -> daemon_api_client::Client<Reach<'a>> {
    let client = match wiring.env().non_empty("CTXLOOM_TEST_NO_RETRY") {
        Some(_) => client.without_retry(),
        None => client,
    };
    match wiring.env().non_empty(BEFORE_RETRY) {
        Some(program) => {
            let program = program.to_owned();
            client.before_retry(Box::new(move || run_before_retry(&program)))
        }
        None => client,
    }
}

/// The test-support variable naming what a client runs before its retry.
#[cfg(feature = "test-support")]
const BEFORE_RETRY: &str = "CTXLOOM_TEST_BEFORE_RETRY";

/// `program` run to its end; one that cannot be run is said on stderr
/// and the retry goes on (a test's harness, never a shipped path).
#[cfg(feature = "test-support")]
pub fn run_before_retry(program: &std::ffi::OsStr) {
    let ran = os::process::spawn_tree(std::process::Command::new(program))
        .and_then(|mut tree| tree.wait());
    if let Err(error) = ran {
        eprintln!("ctxloom: {BEFORE_RETRY} {program:?} did not run: {error}");
    }
}

/// The shipped client always retries once (S8).
#[cfg(not(feature = "test-support"))]
pub fn retrying<'a>(
    _: &Wiring,
    client: daemon_api_client::Client<Reach<'a>>,
) -> daemon_api_client::Client<Reach<'a>> {
    client
}

/// Where this process's library resource names are rooted (OD-40, OQ-2,
/// OQ-3): its project as the daemon's `ResolveProject` names it
/// (`projects/{harp}`; the daemon reached, started if none serves), or
/// `users/me` outside a project. A project nothing has named has its id
/// minted at its root, unless `minting` is a dry run's `Never`, which
/// refuses it (owner ruling 2026-11-14). A call that fails fails the command
/// in its own class.
pub fn library_parent(
    wiring: &Wiring,
    stamp: &str,
    minting: crate::Minting,
) -> Result<String, Failure> {
    let registration = wiring.library_registration(minting).map_err(|e| {
        let exit = e.exit();
        Failure::new(e, exit)
    })?;
    resolved_parent(wiring, stamp, registration)
}

/// A dry run's parent (owner rulings 2026-11-14: every dry run calls the
/// daemon, spawning it if needed; it never mints, and prints an unresolved
/// name as null): [`library_parent`]'s, or none where the project is a
/// ctxloom project nothing has named and `minting` is a dry run's `Never`.
/// The daemon is reached in every case, asked `GetDaemon` where there is
/// nothing to resolve (`daemon_api_client::Client::named_parent`), so one that
/// cannot be started fails the dry run as it fails every client's command.
pub fn library_parent_if_named(
    wiring: &Wiring,
    stamp: &str,
    minting: crate::Minting,
) -> Result<Option<String>, Failure> {
    let client = match wiring.library_registration(minting) {
        Err(LibError::ProjectUnnamed { .. }) if minting == crate::Minting::Never => {
            client_for(wiring, stamp, None).unnamed()
        }
        registration => client_for(
            wiring,
            stamp,
            registration.map_err(|e| {
                let exit = e.exit();
                Failure::new(e, exit)
            })?,
        ),
    };
    block_on(client.named_parent())?.map_err(called)
}

/// A dry run's client of the daemon (step 10a U2): its project registered,
/// never minted (owner ruling 2026-11-14: "dry run should *not* mint"); a
/// ctxloom project nothing has named is asked unnamed, under `users/me`,
/// and the daemon leaves its names unresolved.
pub fn preview_client<'a>(
    wiring: &'a Wiring,
    stamp: &str,
) -> Result<daemon_api_client::Client<Reach<'a>>, Failure> {
    Ok(match wiring.library_registration(crate::Minting::Never) {
        Err(LibError::ProjectUnnamed { .. }) => client_for(wiring, stamp, None).unnamed(),
        registration => client_for(
            wiring,
            stamp,
            registration.map_err(|e| {
                let exit = e.exit();
                Failure::new(e, exit)
            })?,
        ),
    })
}

/// This command's client of the daemon for a library read (step 10a U2):
/// its project registered at its root (its id minted there if it has none
/// yet), else outside a project.
/// The loadout of a run planned on `profile` (step 10c U13's seed): the
/// profile as the daemon assembles it, its fragments' bundles.
#[cfg(feature = "test-support")]
pub fn profile_loadout(
    wiring: &Wiring,
    stamp: &str,
    profile: &str,
) -> Result<runs::Loadout, Failure> {
    use daemon_api_client::LibraryReads;
    let client = library_client(wiring, stamp)?;
    let profiles = vec![profile.to_string()];
    let assembled = answered(
        client.assemble_context(daemon_proto::v1::AssembleContextRequest {
            profiles: profiles.clone(),
            ..daemon_proto::v1::AssembleContextRequest::default()
        }),
    )?;
    Ok(daemon_application::reactions::loadout_of_assembled(
        "", &profiles, &assembled,
    ))
}

pub fn library_client<'a>(
    wiring: &'a Wiring,
    stamp: &str,
) -> Result<daemon_api_client::Client<Reach<'a>>, Failure> {
    let registration = wiring
        .library_registration(crate::Minting::AtRoot)
        .map_err(|e| {
            let exit = e.exit();
            Failure::new(e, exit)
        })?;
    Ok(client_for(wiring, stamp, registration))
}

/// [`library_client`] for a library read: a root with no `.ctxloom` is asked
/// outside a project, and nothing is named, marked or registered for it
/// ([`Wiring::read_registration`]).
pub fn read_client<'a>(
    wiring: &'a Wiring,
    stamp: &str,
) -> Result<daemon_api_client::Client<Reach<'a>>, Failure> {
    let registration = wiring.read_registration().map_err(|e| {
        let exit = e.exit();
        Failure::new(e, exit)
    })?;
    Ok(client_for(wiring, stamp, registration))
}

/// This command's client of the daemon for a read of the home's alone
/// (`loadout`, step 10a U2): asked under `users/me`, wherever it is run,
/// so no project is registered, minted or observed for it.
pub fn home_client<'a>(wiring: &'a Wiring, stamp: &str) -> daemon_api_client::Client<Reach<'a>> {
    client_for(wiring, stamp, None)
}

/// A client call's answer, or the failure it ends the command in, in its
/// own class.
pub fn answered<T>(
    call: impl std::future::Future<Output = Result<T, daemon_api_client::CallError>>,
) -> Result<T, Failure> {
    block_on(call)?.map_err(called)
}

/// The parent the daemon names for `registration` (`users/me` for none).
pub fn resolved_parent(
    wiring: &Wiring,
    stamp: &str,
    registration: Option<daemon_proto::v1::ResolveProjectRequest>,
) -> Result<String, Failure> {
    block_on(client_for(wiring, stamp, registration).library_parent())?.map_err(called)
}

/// The USER's client of the daemon for her child verbs (`session
/// launch|send|clear|close`, slice 4 U3): her project as the daemon names it
/// (registered or rechecked, a daemon reached or started), each write's id
/// minted per call, a launch that names no child minting its harp. Outside a
/// project it is refused (exit 48).
pub fn child_caller<'a>(
    wiring: &'a Wiring,
    stamp: &str,
) -> Result<daemon_api_client::Caller<Reach<'a>>, Failure> {
    caller_in_project(wiring, stamp, None)
}

/// The USER's caller for the verbs of the machine's own site (`station`):
/// no project is looked for, registered or minted, wherever it is run, and
/// each write's id is minted per call.
pub fn site_caller<'a>(wiring: &'a Wiring, stamp: &str) -> daemon_api_client::Caller<Reach<'a>> {
    daemon_api_client::Caller::user_anywhere(
        Reach::new(wiring, stamp),
        caller_of(wiring.env(), daemon_proto::v1::client::Kind::Cli, stamp),
        Box::new(request_id),
    )
}

/// The user's caller for the permission asks (owner ruling 2026-11-30): in
/// her project when her directory is in one, and from anywhere else a caller
/// that names an ask by its full name alone ([`daemon_api_client::Caller::
/// user_anywhere`]); it resolves nothing from the working directory first.
pub fn approvals_caller<'a>(
    wiring: &'a Wiring,
    stamp: &str,
) -> Result<daemon_api_client::Caller<Reach<'a>>, Failure> {
    let parent = library_parent(wiring, stamp, crate::Minting::AtRoot)?;
    match ProjectName::parse(&parent) {
        Ok(_) => caller_in_project(wiring, stamp, Some(parent)),
        Err(_) => Ok(daemon_api_client::Caller::user_anywhere(
            Reach::new(wiring, stamp),
            caller_of(wiring.env(), daemon_proto::v1::client::Kind::Cli, stamp),
            Box::new(request_id),
        )),
    }
}

/// The user's caller for what is hers alone, in no project (`home-write`):
/// resolves nothing from the working directory, so it works from anywhere.
pub fn user_caller<'a>(wiring: &'a Wiring, stamp: &str) -> daemon_api_client::Caller<Reach<'a>> {
    daemon_api_client::Caller::user_anywhere(
        Reach::new(wiring, stamp),
        caller_of(wiring.env(), daemon_proto::v1::client::Kind::Cli, stamp),
        Box::new(request_id),
    )
}

/// Whether a child's name is free: its session directory is not there. The
/// FILESYSTEM decides, never the daemon's records.
pub struct SessionDirsFree {
    /// The file system the session directories are looked for in.
    pub fs: Arc<dyn file_system::Fs>,
    /// ctxloom's home, which holds the projects' session directories.
    pub home: std::path::PathBuf,
}

impl daemon_api_client::NameFree for SessionDirsFree {
    fn taken(&self, project_id: &str, harp: &str) -> bool {
        use run_ports::SessionRecords as _;
        session_files::SessionDirs::new(Arc::clone(&self.fs), self.home.clone(), project_id)
            .exists(harp)
    }
}

fn caller_in_project<'a>(
    wiring: &'a Wiring,
    stamp: &str,
    resolved: Option<String>,
) -> Result<daemon_api_client::Caller<Reach<'a>>, Failure> {
    let parent = match resolved {
        Some(parent) => parent,
        None => library_parent(wiring, stamp, crate::Minting::AtRoot)?,
    };
    if ProjectName::parse(&parent).is_err() {
        let cwd = wiring
            .env()
            .cwd()
            .map(|cwd| cwd.display().to_string())
            .unwrap_or_default();
        return Err(Failure::new(
            daemon_api_client::ApiRejection::ProjectUnknown { cwd },
            Exit::REFUSED,
        ));
    }
    daemon_api_client::Caller::user(
        Reach::new(wiring, stamp),
        &parent,
        caller_of(wiring.env(), daemon_proto::v1::client::Kind::Cli, stamp),
        Box::new(request_id),
    )
    .map(|caller| {
        // `session launch --project <dir>`: the directory as the shell's
        // working directory names it (step 8 Q1).
        let base = wiring.env().cwd().unwrap_or_default();
        caller
            .naming(Box::new(crate::session_harp))
            .placing(Arc::new(SessionDirsFree {
                fs: wiring.fs(),
                home: wiring.home().to_path_buf(),
            }))
            .resolving(project_resolver(wiring, base))
    })
    .map_err(|e| {
        let exit = e.exit();
        Failure::new(e, exit)
    })
}

/// Whether the user trusts the project `wiring` is in (step 8 U2, D4), as
/// the library asks it where the answer decides something: ONE `GetTrust`
/// of her daemon of this `stamp` (reached, or started), asked when the
/// library asks. Outside a project, or with no answer, it is untrusted.
pub fn trust_ask(wiring: &Wiring, stamp: &str) -> library_application::TrustAsk {
    let (env, stamp) = (Arc::clone(wiring.env()), stamp.to_string());
    std::rc::Rc::new(move || {
        let Ok(wiring) = Wiring::new(Arc::clone(&env)) else {
            return false;
        };
        let Ok(caller) = child_caller(&wiring, &stamp) else {
            return false;
        };
        block_on(caller.get_trust())
            .ok()
            .and_then(Result::ok)
            .is_some_and(|trust| trust.trusted)
    })
}

/// What a launch into another project (step 8 Q1) registers it with: the
/// directory as given, relative to `base` unless it is absolute, read as a
/// command run there reads its project (its own `.ctxloom`, never the
/// caller's `CTXLOOM_ROOT`), its id minted at its root where nothing has
/// named it, as a launch's own project's is. A directory in no ctxloom
/// project is refused, `daemon-api-contract-project-unknown`.
pub fn project_resolver(wiring: &Wiring, base: PathBuf) -> Arc<daemon_api_client::ProjectResolver> {
    let env = Arc::clone(wiring.env());
    let home = wiring.home().to_path_buf();
    let user_home = wiring.user_home();
    Arc::new(move |dir: &str| {
        let at = file_system::normalize_lexically(&base.join(dir));
        let vars: Vec<(OsString, OsString)> = env
            .vars()
            .filter(|(name, _)| *name != OsStr::new(run_ports::ROOT_VARIABLE))
            .map(|(name, value)| (name.to_os_string(), value.to_os_string()))
            .collect();
        let there = EnvSnapshot::from_parts(
            env.flavor(),
            Ok(at.clone()),
            env.temp_dir().to_path_buf(),
            vars,
        );
        let unknown = || {
            daemon_api_client::CallError::Refused(daemon_api_client::Rejection::Api(
                daemon_api_client::ApiRejection::ProjectUnknown {
                    cwd: at.display().to_string(),
                },
            ))
        };
        let wiring = Wiring::at(Arc::new(there), home.clone()).with_user_home(user_home.clone());
        match wiring.library_registration(crate::Minting::AtRoot) {
            Ok(Some(registration)) => Ok(registration),
            Ok(None) => Err(unknown()),
            Err(e) => Err(daemon_api_client::CallError::Call(
                daemon_ports::Called::Failed {
                    code: 0,
                    detail: coded_diagnostic::Diagnostic::code(&e).to_string(),
                },
            )),
        }
    })
}

/// A write's request id (S8): a fresh UUIDv7, unique per call.
pub fn request_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// The health of the daemon `found` names (T16, M11), within
/// [`HEALTH_WAIT`]: its liveness and readiness over the certificate it
/// advertised, pinned. The single-instance lock says nothing of it.
pub fn health(found: &run_ports::Discovery) -> Health {
    health_within(found, HEALTH_WAIT)
}

/// [`health`], asked for `within`.
pub fn health_within(found: &run_ports::Discovery, within: Duration) -> Health {
    hook_sink_grpc::daemon_health(found, within)
}

/// What a client that CALLS the daemon makes of `health`: a warming daemon
/// that `says_draining` is a draining one, whose readiness went NOT_SERVING
/// with the drain (owner, 2026-12-04) but which still answers `GetDaemon`
/// and refuses every new call with its own refusal, which the client is to
/// be told: it is not waited for as a start-up is. [`Health::Ready`] stands
/// for it, for a call to it is what says so. Only a warming daemon is asked.
fn callable(health: Health, says_draining: impl FnOnce() -> bool) -> Health {
    match health {
        Health::Warming if says_draining() => Health::Ready,
        other => other,
    }
}

/// Whether `daemon`, as it says itself, was asked to drain.
fn in_draining_phase(daemon: &daemon_proto::v1::Daemon) -> bool {
    daemon.phase == daemon_proto::v1::daemon::Phase::Draining as i32
}

/// What the daemon `found` names says of itself (its status, `GetDaemon`:
/// the lifecycle phase among it); none for a daemon that does not answer.
pub fn status_of(found: &run_ports::Discovery) -> Option<daemon_proto::v1::Daemon> {
    use daemon_ports::DaemonApi;
    // A thread of its own, as the health check's: the caller may be inside
    // a runtime's thread, which cannot block on another.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let client = client_of(
                    found,
                    daemon_proto::v1::Caller::default(),
                    daemon_api_contract::offer(),
                );
                let request = daemon_proto::v1::GetDaemonRequest {
                    name: "daemon".to_string(),
                };
                block_on(client.get_daemon(request))
                    .ok()
                    .and_then(Result::ok)
            })
            .join()
            .unwrap_or(None)
    })
}

/// Whether the warming daemon `found` says, in its status, that it was asked
/// to drain. A daemon that does not answer is not.
fn says_draining(found: &run_ports::Discovery) -> bool {
    status_of(found).is_some_and(|daemon| in_draining_phase(&daemon))
}

/// [`health`], for a client that calls the daemon: see [`callable`].
pub fn callable_health(found: &run_ports::Discovery) -> Health {
    callable(health(found), || says_draining(found))
}

/// Whether the daemon `found` names is alive, warming or ready.
pub fn live(found: &run_ports::Discovery) -> bool {
    health(found).is_alive()
}

/// Whether the daemon `found` names is ready: alive, and past its start-up.
pub fn ready(found: &run_ports::Discovery) -> bool {
    health(found) == Health::Ready
}

/// How many more times, and for how long each, a daemon that is advertised
/// and still accepts connections is asked its health when the first check
/// ([`HEALTH_WAIT`]) misses, before a client that never starts one
/// ([`Daemons::serving`]: `daemon stop`, `status`) calls it absent:
/// on a loaded machine the first check's second can be too short for a TLS
/// handshake, and the daemon would be left running, store open.
pub const PATIENT_TRIES: u32 = 2;

/// How long each later ask of [`PATIENT_TRIES`] waits.
pub const PATIENT_WAIT: Duration = Duration::from_secs(3);

/// [`live`], then, for a daemon that accepts connections, again up to
/// [`PATIENT_TRIES`] times within [`PATIENT_WAIT`]; `ask` is one health
/// check within a time, `listening` whether its endpoint accepts.
pub fn live_patiently(
    found: &run_ports::Discovery,
    mut ask: impl FnMut(&run_ports::Discovery, Duration) -> bool,
    listening: impl Fn(&run_ports::Discovery) -> bool,
) -> bool {
    if ask(found, HEALTH_WAIT) {
        return true;
    }
    (0..PATIENT_TRIES).any(|_| listening(found) && ask(found, PATIENT_WAIT))
}

/// The daemon a HOOK delivers to (S16, slice 4 §3.8 (ii)): the live one of
/// this home its discovery file names, else one spawned and waited for, at
/// most `wait`; none when none serves this home within it (none could be
/// started, or the one serving serves another home). A hook run in a session
/// ([`in_session`]) never spawns: it is handed none, and holds its facts.
pub fn hook_daemon(env: &Arc<EnvSnapshot>, wait: Duration) -> Option<run_ports::Discovery> {
    let wiring = Wiring::new(Arc::clone(env)).ok()?;
    let files = files_of(&wiring);
    if let Some(found) = serving(&wiring, &files).ok()? {
        return Some(found);
    }
    if in_session(env) {
        return None;
    }
    let _ = ensure_within(&wiring, env, wait);
    serving(&wiring, &files).ok().flatten()
}

/// The daemon of this home the discovery file names, NOT probed (the lean
/// hook RPC: a health check is a TLS connection of its own): what a hook's
/// one call asks first; reached unreachable, it probes ([`hook_daemon`]).
/// None for a daemon of another home.
pub fn hook_daemon_unprobed(env: &Arc<EnvSnapshot>) -> Option<run_ports::Discovery> {
    let wiring = Wiring::new(Arc::clone(env)).ok()?;
    let found = files_of(&wiring).discovery()?;
    (found.home == wiring.home().display().to_string()).then_some(found)
}

/// `discovery` published as `wiring`'s home's daemon's, for a test.
#[cfg(test)]
pub fn publish_for_test(wiring: &Wiring, discovery: &run_ports::Discovery) {
    files_of(wiring).publish(discovery).unwrap();
}

/// The daemon a hook's library read asks when it may start none (its
/// environment names an endpoint, OD-13): the live one of this home its
/// discovery file names, else none.
pub fn hook_daemon_serving(env: &Arc<EnvSnapshot>) -> Option<run_ports::Discovery> {
    let wiring = Wiring::new(Arc::clone(env)).ok()?;
    let files = files_of(&wiring);
    serving(&wiring, &files).ok().flatten()
}

/// The variable a test harness sets to declare itself (nextest's setup script
/// `guard-homes` does, for every test): while it is non-empty a `test-support`
/// build never spawns its own executable as the daemon, which would run the
/// harness's tests again, each copy spawning once more (2026-11-27). A plain
/// build never reads it, so nothing in an install can tell a real binary not
/// to spawn.
#[cfg(feature = "test-support")]
pub const HARNESS_VARIABLE: &str = "CTXLOOM_TEST_HARNESS";

/// Refuse `home` when it is at or under the real account's ctxloom home
/// (`<passwd home>/.ctxloom`), in a `test-support` build whose harness
/// declared itself ([`HARNESS_VARIABLE`]): a test that reaches the real home
/// writes into the developer's store and talks to their daemon. A plain
/// build never refuses.
#[cfg(feature = "test-support")]
pub fn refuse_real_home(env: &EnvSnapshot, home: &Path) -> Result<(), LibError> {
    if !declared_harness(true, env.non_empty(HARNESS_VARIABLE).map(OsStr::new)) {
        return Ok(());
    }
    match os::host().user_home() {
        Ok(account) if home.starts_with(account.join(config_files::APP_DIR_NAME)) => {
            Err(LibError::RealHomeInTest {
                home: home.display().to_string(),
            })
        }
        _ => Ok(()),
    }
}

/// Refuse to go on when the test that started this process has ended, in a
/// `test-support` build handed a lifeline ([`run_ports::LIFELINE_VARIABLE`]):
/// the test's lock is free, so its temporary home is gone or going, and a
/// command or hook that went on would make it again (`spawn_daemon` makes the
/// home it runs in) with a daemon in it. A fresh install has no lifeline and
/// makes its home; a test still running holds its lifeline and makes its own.
/// A plain build never reads one.
#[cfg(feature = "test-support")]
pub fn refuse_ended_test(env: &EnvSnapshot, fs: &dyn file_system::Fs) -> Result<(), LibError> {
    match env.non_empty(run_ports::LIFELINE_VARIABLE) {
        Some(line) if files::lifeline_cut(fs, Path::new(line)) => Err(LibError::TestEnded {
            lifeline: Path::new(line).display().to_string(),
        }),
        _ => Ok(()),
    }
}

#[cfg(not(feature = "test-support"))]
pub fn refuse_ended_test(_: &EnvSnapshot, _: &dyn file_system::Fs) -> Result<(), LibError> {
    Ok(())
}

/// A plain build has no harness to declare, so nothing is refused.
#[cfg(not(feature = "test-support"))]
pub fn refuse_real_home(_: &EnvSnapshot, _: &Path) -> Result<(), LibError> {
    Ok(())
}

/// The variable that sets the most a client waits for the daemon, in whole
/// seconds above zero, read from the environment the wiring carries. Unset
/// or empty, a command waits [`daemon_api_client::backoff::DEFAULT_WAIT`]
/// (five minutes), and a client run in a session ([`in_session`]), which
/// waits for the daemon's supervisor rather than starting one,
/// [`daemon_api_client::backoff::CHILD_DEFAULT_WAIT`] (fifteen). The delays between its looks and when it says what it
/// waits for are computed from it ([`daemon_api_client::Backoff::for_deadline`]).
pub const WAIT_VARIABLE: &str = "CTXLOOM_DAEMON_WAIT";

/// The most a client waits for the daemon, as `env` sets it
/// ([`WAIT_VARIABLE`]); a value that is not whole seconds above zero is
/// [`LibError::DaemonWaitInvalid`].
pub fn wait_of(env: &EnvSnapshot) -> Result<Duration, LibError> {
    let Some(value) = env.non_empty(WAIT_VARIABLE) else {
        return Ok(match in_session(env) {
            true => daemon_api_client::backoff::CHILD_DEFAULT_WAIT,
            false => daemon_api_client::backoff::DEFAULT_WAIT,
        });
    };
    let text = value.to_string_lossy();
    match text.parse::<u64>() {
        Ok(seconds) if seconds > 0 => Ok(Duration::from_secs(seconds)),
        _ => Err(LibError::DaemonWaitInvalid {
            variable: WAIT_VARIABLE.to_string(),
            value: text.into_owned(),
        }),
    }
}

/// Whether a harness declared itself: a `test-support` build, and `value`
/// (the variable's) non-empty.
pub fn declared_harness(test_support: bool, value: Option<&std::ffi::OsStr>) -> bool {
    test_support && value.is_some_and(|value| !value.is_empty())
}

/// The executable to spawn as the daemon: this one, unless a test harness
/// declared itself ([`HARNESS_VARIABLE`]), or it cannot be named.
// Not mutated: a mutant that lets a unit test's harness spawn itself as the
// daemon starts a detached cascade (each copy runs the daemon tests, which
// spawn again), outside cargo-mutants' process group, until the run's memory
// cap kills cargo-mutants itself; such a mutant can be judged by no test.
#[cfg_attr(test, mutants::skip)]
pub fn own_executable() -> Option<PathBuf> {
    if harness_declared() {
        return None;
    }
    std::env::current_exe().ok().map(replaced_at_its_path)
}

/// The path an executable a reinstall replaced is at. Linux names a running
/// program whose file was renamed over `<path> (deleted)`; a survivor that
/// spawns the daemon from that name finds no file. What now stands at `<path>`
/// is the new binary, which is what is to be spawned.
pub fn replaced_at_its_path(exe: PathBuf) -> PathBuf {
    // The kernel's own suffix (proc(5), /proc/<pid>/exe), not a message. No
    // other OS names a path so; a path of no UTF-8 is left as it is.
    match exe
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
    {
        Some(path) => PathBuf::from(path),
        None => exe,
    }
}

/// Whether this process is a declared test harness: only a `test-support`
/// build looks.
#[cfg(feature = "test-support")]
fn harness_declared() -> bool {
    let env = EnvSnapshot::from_process();
    declared_harness(
        true,
        env.non_empty(HARNESS_VARIABLE).map(std::ffi::OsStr::new),
    )
}

#[cfg(not(feature = "test-support"))]
fn harness_declared() -> bool {
    declared_harness(false, None)
}

/// Make sure the user's daemon serves: spawn one when none is alive, and
/// wait, under [`Patience::standard`], for a ready one to advertise itself
/// (the one spawned, or another client's, whichever took the single-instance
/// lock). One that is alive and warming is waited for, never spawned over. A
/// stale file is left for the new daemon to publish over. A daemon that
/// cannot be spawned is not this command's failure (what it recorded stands;
/// the next client spawns one).
pub fn ensure(wiring: &Wiring, env: &EnvSnapshot) -> Option<NotServing> {
    ensure_by(wiring, env, Patience::standard(wiring.daemon_wait()))
}

/// [`ensure`], waiting at most `wait` and saying nothing (a hook's is what
/// its bound leaves); how the daemon it spawned died, when it exited before
/// it served and no other is coming; or the phase it was last seen in, when
/// `wait` ran out.
pub fn ensure_within(wiring: &Wiring, env: &EnvSnapshot, wait: Duration) -> Option<NotServing> {
    ensure_by(wiring, env, Patience::quiet(wait, wiring.daemon_wait()))
}

fn ensure_by(wiring: &Wiring, env: &EnvSnapshot, patience: Patience) -> Option<NotServing> {
    let files = files_of(wiring);
    // A newer daemon's file: nothing is spawned beside it (the caller's
    // `serving` refuses it, DaemonNewer).
    if files.read_discovery().is_err() {
        return None;
    }
    // A ready daemon, this home's or (refused before the command ran)
    // another's: never a second.
    let first = files
        .discovery()
        .map_or(Health::Down, |found| callable_health(&found));
    if first == Health::Ready {
        return None;
    }
    // A supervisor that gave up on this build is not asked again by a client:
    // `daemon start` is the human's override.
    let refusal = || own_build(env).and_then(|stamp| give_up_refusal(&files, &stamp));
    // One that is alive holds the lock: it is waited for, not spawned over.
    let spawned = std::cell::RefCell::new(match first {
        Health::Down => {
            if let Some(refused) = refusal() {
                return Some(NotServing::GaveUp(refused));
            }
            Some(spawn_daemon(wiring, env, &files)?)
        }
        Health::Stalled | Health::Warming | Health::Ready => None,
    });
    let log = files.log_path();
    // This client spawned none: the daemon it met holds the lock.
    let on_holder = spawned.borrow().is_none();
    let waited = wait_for_daemon(
        (patience, on_holder),
        || {
            files
                .discovery()
                .map_or(Health::Down, |found| callable_health(&found))
        },
        || {
            spawned
                .borrow_mut()
                .as_mut()?
                .try_wait()
                .ok()
                .flatten()
                .map(|s| (s.code(), s.to_string()))
        },
        // The lock holder this spawn lost to has let go with no daemon
        // serving (it was stopping, or it gave up): the next one is this
        // client's to start, unless the holder left its give-up.
        || {
            holder_left(&files, refusal, || {
                *spawned.borrow_mut() = spawn_daemon(wiring, env, &files);
                spawned.borrow().is_some()
            })
        },
        |status| {
            let text = wiring.fs().read(&log).unwrap_or_default();
            Died {
                status,
                tail: tail_of(&String::from_utf8_lossy(&text), DIED_TAIL),
            }
        },
        std::thread::sleep,
        say_waiting,
    );
    match waited {
        Waited::Serving => None,
        Waited::Died(died) => Some(NotServing::Died(died)),
        Waited::GaveUp => refusal().map(NotServing::GaveUp),
        Waited::TimedOut(phase) => Some(NotServing::TimedOut {
            phase,
            waited: patience.total,
        }),
    }
}

/// The daemon of `wiring`'s home spawned, detached, its stderr its log: its
/// supervisor (`daemon supervise`), which runs the server and starts it
/// again after a crash. A supervisor that finds the lock held exits as a
/// server does, which the spawner reads as a daemon to wait for.
fn spawn_daemon(
    wiring: &Wiring,
    env: &EnvSnapshot,
    files: &DaemonFiles,
) -> Option<os::process::Detached> {
    let exe = own_executable()?;
    let mut args: Vec<String> = ["daemon", "supervise"].map(String::from).into();
    if let Some(idle) = env.utf8(IDLE_VARIABLE) {
        args.extend(["--idle-seconds".to_string(), idle.to_string()]);
    }
    // A scope of its own, never its launcher's (a terminal's, an editor's),
    // unless `daemon.scope: off`: when something in the launcher's scope runs
    // away with memory, systemd stops that whole scope, and the daemon and
    // every session with it. scope-systemd knows how; the settings
    // (`daemon.*` of the home config, the `CTXLOOM_*` variables over them)
    // also reach the daemon in its environment, which sizes its engines'.
    let (settings, bad) = home_config::scope_settings(&wiring.fs(), wiring.home(), env);
    let placed = scope_systemd::scope::place_daemon(
        (wiring.fs().as_ref(), env),
        &settings,
        (&exe.display().to_string(), &args),
    );
    let mut command = os::process::Detach::new(PathBuf::from(&placed.program));
    command.args(&placed.args);
    // The daemon's own environment is what it needs to run, nothing more: a
    // child's is its launcher's (S6, D-N45), so no spawner's credential
    // lives in the daemon.
    let ctxloom_home = env
        .non_empty(run_ports::DATA_DIR_VARIABLE)
        .map(PathBuf::from);
    let mut kept = daemon_env(env.flavor(), env.vars(), ctxloom_home.as_deref());
    // `systemd-run` reaches the user's manager through the runtime directory.
    if let Some(dir) = &placed.runtime_dir {
        kept.push((
            scope_systemd::scope::RUNTIME_DIR_VARIABLE.into(),
            dir.as_os_str().to_os_string(),
        ));
    }
    kept.extend(
        settings
            .env_pairs()
            .into_iter()
            .map(|(name, value)| (name.into(), value.into())),
    );
    // A test's place for the single-instance lock, and its account's home,
    // are the daemon's too.
    if let Some(dir) = instance_override(env) {
        kept.push((files::INSTANCE_DIR_VARIABLE.into(), dir.into_os_string()));
    }
    #[cfg(feature = "test-support")]
    if let Some(account) = account_home(env) {
        kept.push((ACCOUNT_HOME_VARIABLE.into(), account.into_os_string()));
    }
    // A test's clock offset is the daemon's clock's.
    #[cfg(feature = "test-support")]
    if let Some(span) = env.non_empty(CLOCK_OFFSET_VARIABLE) {
        kept.push((CLOCK_OFFSET_VARIABLE.into(), span.to_os_string()));
    }
    // A test's lease time is the daemon's and its frontends' (P5).
    #[cfg(feature = "test-support")]
    if let Some(seconds) = env.non_empty(run_ports::TEST_LEASE_VARIABLE) {
        kept.push((
            run_ports::TEST_LEASE_VARIABLE.into(),
            seconds.to_os_string(),
        ));
    }
    // A test's stamp is the daemon its client starts (M3's skew on demand):
    // the daemon admits a client of its own version (owner, 2026-11-18; a
    // session's MCP server of an older one besides), so the daemon a client
    // of a test's version starts is of that version too.
    #[cfg(feature = "test-support")]
    if let Some(stamp) = env.non_empty(STAMP_VARIABLE) {
        kept.push((STAMP_VARIABLE.into(), stamp.to_os_string()));
    }
    // A test's lifeline is its daemon's, whoever starts it.
    #[cfg(feature = "test-support")]
    if let Some(line) = env.non_empty(run_ports::LIFELINE_VARIABLE) {
        kept.push((run_ports::LIFELINE_VARIABLE.into(), line.to_os_string()));
    }
    #[cfg(feature = "test-support")]
    if let Some(start) = env.non_empty(START_VARIABLE) {
        kept.push((START_VARIABLE.into(), start.to_os_string()));
    }
    // The daemon runs in its home, so a home not made yet (`just install`'s
    // `~/.ctxloom-rs` on a new machine) is made first, 0700 as the daemon
    // makes its own directories: a spawn into a missing directory fails.
    let _ = wiring
        .fs()
        .create_dir_all(wiring.home(), Mode::from_bits(0o700));
    command.env_clear().envs(kept).current_dir(wiring.home());
    // Its stderr is its log (appended to, as the daemon writes it), so a
    // death no panic hook hears (a stack overflow) still says why there.
    let log = files.log_path();
    if let Some(dir) = log.parent() {
        let _ = wiring.fs().create_dir_all(dir, Mode::from_bits(0o700));
    }
    if let Ok(mut file) = wiring.fs().open(&log, Open::Append(Mode::from_bits(0o600))) {
        // Said once per spawn, where the daemon says what it does: the
        // spawner is a hook or a command whose stderr is not its own.
        use std::io::Write as _;
        if let Some(uncapped) = &placed.uncapped {
            let _ = writeln!(file, "{}", scope_systemd::scope::said(uncapped));
        }
        if let Some(bad) = &bad {
            let _ = writeln!(file, "{}", scope_systemd::scope::said(bad));
        }
        command.stderr(os::process::Stream::File(file));
    }
    // DETACHED (T3, M8): a session of its own on unix (setsid), no console
    // and a process group of its own on Windows, so neither this terminal's
    // hangup or Ctrl-C nor a kill of this command's group reaches it; its
    // stdio null (the default) and no other handle of this command's
    // inherited, so a reader of this command's output sees its end when the
    // command exits; dropped, not waited for: it outlives this command.
    os::process::spawn_detached(command).ok()
}

/// How a client waits for the daemon: how long between looks, how long in
/// all, and when to say what it waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// The waits between looks: they grow, and stop at a cap.
    pub backoff: Backoff,
    /// How long in all, from when the wait began.
    pub total: Duration,
    /// How long into the wait it says on stderr what it waits for; none for
    /// a hook, whose stderr is not its own to fill.
    pub note_after: Option<Duration>,
}

impl Patience {
    /// A command's: a wait of `max` in all, its backoff and its word on
    /// stderr computed from it ([`Backoff::for_deadline`],
    /// [`daemon_api_client::backoff::note_after`]).
    pub fn standard(max: Duration) -> Patience {
        Patience {
            backoff: Backoff::for_deadline(max),
            total: max,
            note_after: Some(daemon_api_client::backoff::note_after(max)),
        }
    }

    /// A hook's: `budget` at most, or `max` when that is less, its backoff
    /// computed from what it waits, saying nothing. A hook never waits the
    /// command's deadline: it holds its facts instead.
    pub fn quiet(budget: Duration, max: Duration) -> Patience {
        let total = budget.min(max);
        Patience {
            backoff: Backoff::for_deadline(total),
            total,
            note_after: None,
        }
    }
}

/// What the daemon being waited for was last seen doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Nothing answered: no daemon has started, or none answers.
    NotStarted,
    /// Alive, its readiness NOT_SERVING: replaying its read models.
    Warming,
    /// Answering, its liveness NOT_SERVING: stalled, or going.
    Stalled,
}

impl Phase {
    /// The phase a daemon of `health` is in (a ready one is waited for no
    /// more, and is none).
    pub fn of(health: Health) -> Phase {
        match health {
            Health::Down | Health::Ready => Phase::NotStarted,
            Health::Warming => Phase::Warming,
            Health::Stalled => Phase::Stalled,
        }
    }

    /// The key a message chooses its words by.
    pub fn key(self) -> &'static str {
        match self {
            Phase::NotStarted => "not-started",
            Phase::Warming => "warming",
            Phase::Stalled => "stalled",
        }
    }
}

/// What a client says on stderr after it has waited a while: the phase it
/// waits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub phase: Phase,
}

impl std::fmt::Display for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for Waiting {}

impl Diagnostic for Waiting {
    fn code(&self) -> &str {
        code!("daemon-waiting")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("phase", self.phase.key().into())]
    }
}

/// The format the note on stderr follows: the command's `--format`, set by
/// [`note_in`] once its arguments are read (text until then, and for a
/// process that is no command, a hook's or the daemon's).
static NOTE_FORMAT: std::sync::Mutex<presentation::Format> =
    std::sync::Mutex::new(presentation::Format::Text);

/// Have the note of a wait follow `format`: a json document on stderr under
/// json, text otherwise, as the warnings of the same command are.
pub fn note_in(format: presentation::Format) {
    if let Ok(mut held) = NOTE_FORMAT.lock() {
        *held = format;
    }
}

/// The format the note of a wait is said in ([`note_in`]).
fn noting_in() -> presentation::Format {
    NOTE_FORMAT
        .lock()
        .map_or(presentation::Format::Text, |held| *held)
}

/// Say on stderr what the client waits for, in this crate's own words (the
/// catalog of the binary is not in reach of a wait this deep).
fn say_waiting(phase: Phase) {
    write_waiting(phase, noting_in(), &mut std::io::stderr());
}

/// The note of a wait written to `err` in `format`, through the diagnostics
/// path every other warning takes.
fn write_waiting(phase: Phase, format: presentation::Format, err: &mut dyn std::io::Write) {
    // Under a structured format the note is one of the document the command
    // prints as it ends, with the notes the daemon's answers carried
    // ([`heard`]).
    if format.structured() {
        heard::hear(vec![daemon_proto::v1::Notice {
            code: Waiting { phase }.code().to_string(),
            args: vec![daemon_proto::v1::NeedArg {
                name: "phase".to_string(),
                value: phase.key().to_string(),
            }],
            text: String::new(),
        }]);
        return;
    }
    if let Ok(catalog) = presentation::Catalog::en_us(&[crate::error::EN_US]) {
        let voice = cli_support::Voice::new(surface_ports::CALLBACK_PROGRAM, format, &catalog);
        let _ = voice.say(cli_support::Said::Notice(&Waiting { phase }), err);
    }
}

/// What became of the lock holder a client waited on, once nothing serves:
/// it still holds the lock, or its supervisor runs on ([`Holder::Stays`]); it let go and its supervisor
/// left a give-up (`refusal`), so no daemon is started ([`Holder::GaveUp`]);
/// or it let go and `start` started the next, which the client holds the
/// lock for while it does ([`Holder::Replaced`]), `start` saying whether one
/// started.
fn holder_left(
    files: &DaemonFiles,
    refusal: impl Fn() -> Option<LibError>,
    start: impl FnOnce() -> bool,
) -> Holder {
    let Ok(_lock) = files.take_instance(Duration::ZERO) else {
        return Holder::Stays;
    };
    // A supervisor holds its own lock through its server's backoff, when no
    // server holds the instance lock: its next server is the next daemon,
    // and a second supervisor would only decline.
    // (Let go at once: the supervisor this starts takes it.)
    if files.take_supervision(Duration::ZERO).is_err() {
        return Holder::Stays;
    }
    if refusal().is_some() {
        return Holder::GaveUp;
    }
    match start() {
        true => Holder::Replaced,
        false => Holder::Stays,
    }
}

/// How a wait for a spawned daemon ended.
#[derive(Debug, PartialEq)]
enum Waited {
    Serving,
    /// The spawned daemon died, and no other is coming.
    Died(Died),
    /// The wait ran out, the daemon last seen in this phase.
    TimedOut(Phase),
    /// The daemon waited on was gone, its supervisor having given up and
    /// left its record: no other is started.
    GaveUp,
}

/// What became of the lock holder a client waits on, when nothing serves.
#[derive(Debug, PartialEq)]
enum Holder {
    /// It holds the lock still (or a replacement could not be started).
    Stays,
    /// It let go with no daemon serving, and this client started the next.
    Replaced,
    /// It let go, its supervisor having given up: none is started.
    GaveUp,
}

/// Why no daemon serves after a client's wait.
#[derive(Debug, PartialEq)]
pub enum NotServing {
    Died(Died),
    /// It waited `waited` and gave up, the daemon last seen in `phase`.
    TimedOut {
        phase: Phase,
        waited: Duration,
    },
    /// The daemon's supervisor gave up on this build and left its record:
    /// none is started until `ctxloom daemon start` clears it.
    GaveUp(LibError),
}

/// Wait under `patience` for a daemon to be ready (`probe`), looking again
/// after each of its backoff's delays (`pause` waits one), and saying
/// (`note`) once, after `patience.note_after`, the phase it waits in. The
/// spawned one's exit (`on_holder`: this client spawned none, so a daemon it
/// met holds the lock from the first look; `exited`: its code, a signal's `None`, and its status
/// text, once it has) decides what the wait is for: an exit that is not the
/// lost lock ([`spawn_waits_on`]) ends it at once as [`Waited::Died`]; the
/// lost lock means another daemon holds it, which is waited for, however long
/// it warms, until the deadline, unless it lets go with no daemon serving
/// (`holder_gone` starts the replacement and says so, or, its supervisor
/// having given up, [`Waited::GaveUp`] ends the wait). Running out names the
/// last phase seen.
fn wait_for_daemon(
    (patience, on_holder): (Patience, bool),
    mut probe: impl FnMut() -> Health,
    mut exited: impl FnMut() -> Option<(Option<i32>, String)>,
    mut holder_gone: impl FnMut() -> Holder,
    died: impl FnOnce(String) -> Died,
    mut pause: impl FnMut(Duration),
    mut note: impl FnMut(Phase),
) -> Waited {
    let started = Instant::now();
    let deadline = started + patience.total;
    let mut backoff = patience.backoff;
    let mut lost_lock = on_holder;
    let mut noted = false;
    loop {
        let seen = probe();
        if seen == Health::Ready {
            return Waited::Serving;
        }
        let phase = Phase::of(seen);
        // The holder the spawn lost the lock to is gone and nothing serves:
        // the daemon `holder_gone` started in its place is waited for, as the
        // first was.
        if lost_lock && seen == Health::Down {
            match holder_gone() {
                Holder::Stays => {}
                Holder::Replaced => lost_lock = false,
                Holder::GaveUp => return Waited::GaveUp,
            }
        }
        // Looked at once, after the probe, so one that served and exited
        // is seen first.
        if !lost_lock {
            if let Some((code, status)) = exited() {
                if !spawn_waits_on(code) {
                    return Waited::Died(died(status));
                }
                lost_lock = true;
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return Waited::TimedOut(phase);
        }
        if !noted
            && patience
                .note_after
                .is_some_and(|after| now - started >= after)
        {
            noted = true;
            note(phase);
        }
        pause(backoff.next_delay().min(deadline - now));
    }
}

/// Whether a daemon serves within `patience`: a connect-only client's wait
/// for the daemon's supervisor to restart a daemon it lost or never met. It
/// only looks (`probe`), pausing between looks as the backoff says
/// (`pause`), and says once (`note`) what it waits for; it starts nothing,
/// so the wait has no spawn to watch and no lock holder to replace.
fn await_restart(
    patience: Patience,
    probe: impl FnMut() -> Health,
    pause: impl FnMut(Duration),
    note: impl FnMut(Phase),
) -> bool {
    let waited = wait_for_daemon(
        (patience, true),
        probe,
        || None,
        || Holder::Stays,
        |status| Died {
            status,
            tail: String::new(),
        },
        pause,
        note,
    );
    waited == Waited::Serving
}

/// How a daemon a client spawned died before it served: its exit status,
/// as the platform says it, and the last lines of its log.
#[derive(Debug, PartialEq)]
pub struct Died {
    pub status: String,
    pub tail: String,
}

/// The lines of a daemon's log [`Died`] holds.
const DIED_TAIL: usize = 12;

/// The last `lines` lines of `text`, joined by a line break, its blank lines
/// left out.
pub fn tail_of(text: &str, lines: usize) -> String {
    let kept: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    kept[kept.len().saturating_sub(lines)..].join("\n")
}

/// The environment of a call the daemon serves (S7; step 10a U2, the ONE
/// builder every per-call read and run is made over): the caller's `env`
/// as a process at `dir` (its working directory) sees it, `root`, when
/// given, the project it is in, as `CTXLOOM_ROOT` over any the caller had
/// (as the platform compares names), its temporary directory the caller's
/// ([`caller_temp`]; `temp`, the daemon's, only for a call with no
/// environment).
pub fn caller_env<'a>(
    flavor: os::Flavor,
    temp: &Path,
    (dir, root): (&str, Option<&str>),
    env: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> EnvSnapshot {
    let owned = flavor.env_key(run_ports::ROOT_VARIABLE);
    let mut vars: Vec<(OsString, OsString)> = env
        .into_iter()
        .filter(|(name, _)| root.is_none() || flavor.env_key(name) != owned)
        .map(|(name, value)| (name.into(), value.into()))
        .collect();
    let temp = caller_temp(flavor, &vars, temp);
    if let Some(root) = root {
        vars.push((run_ports::ROOT_VARIABLE.into(), root.into()));
    }
    EnvSnapshot::from_parts(flavor, Ok(PathBuf::from(dir)), temp, vars)
}
/// The temporary directory of a call made in `vars` (owner, 2026-11-18):
/// the CALLER's, as the platform's standard library reads it from an
/// environment (unix: `TMPDIR`, else `/tmp`; Windows: `TMP`, `TEMP`,
/// `USERPROFILE`, else the Windows directory), never the daemon's own. A
/// call that carries no environment at all (the daemon's own work, no
/// caller's) is the daemon's, `own`.
pub fn caller_temp(flavor: os::Flavor, vars: &[(OsString, OsString)], own: &Path) -> PathBuf {
    if vars.is_empty() {
        return own.to_path_buf();
    }
    let var = |name: &str| {
        let key = flavor.env_key(name);
        vars.iter()
            .find(|(found, value)| {
                flavor.env_key(&found.to_string_lossy()) == key && !value.is_empty()
            })
            .map(|(_, value)| PathBuf::from(value))
    };
    match flavor {
        os::Flavor::Unix => var("TMPDIR").unwrap_or_else(|| PathBuf::from("/tmp")),
        os::Flavor::Windows => var("TMP")
            .or_else(|| var("TEMP"))
            .or_else(|| var("USERPROFILE"))
            .or_else(|| var("WINDIR"))
            .unwrap_or_else(|| own.to_path_buf()),
    }
}
/// The wiring of a call the daemon serves: [`caller_env`]'s process, with
/// ctxloom's `home` as its home (the caller's own home stays its own, so her
/// login and settings are found under it, M4).
pub fn caller_wiring<'a>(
    home: &Path,
    temp: &Path,
    place: (&str, Option<&str>),
    env: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Wiring {
    let snapshot = caller_env(os::host().flavor(), temp, place, env);
    Wiring::at(Arc::new(snapshot), home.to_path_buf())
}

#[cfg(test)]
#[path = "mod.test.rs"]
mod tests;
