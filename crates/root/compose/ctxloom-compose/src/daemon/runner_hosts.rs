//! The daemon's driven children hosted by runner PROCESSES (session-runner
//! design 2.4, step R4): each child's runner is `ctxloom runner`, spawned
//! detached, told where the daemon listens and the certificate it answers
//! with, and handed its one-time bootstrap token in a file only its user may
//! read. The launch context it is attached with is offered to the registry
//! before it is spawned, so the daemon sends it on the runner's first attach.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use daemon_api_grpc::Registry;
use daemon_application::{RunnerHosts, RunnerLaunch, RunnerStreams};
use file_system::{Fs, Open, Perms};
use local_record::PublicCert;
use os::Mode;
use run_ports::{Bearer, ChildError};

use super::{launch_context_wire, RegistryStreams};

/// The hidden verb a runner process is started as (ruling D7).
pub const RUNNER_VERB: &str = "runner";

/// The file a runner's bootstrap token is handed in, under its directory.
const BOOTSTRAP_FILE: &str = "bootstrap";

/// The runner's log: its stderr, appended to.
const LOG_FILE: &str = "runner.log";

/// Where the daemon is reached and what it answers with.
#[derive(Clone, Debug)]
pub struct DaemonReach {
    pub endpoint: String,
    pub cert: PublicCert,
}

/// [`RunnerHosts`] spawning `ctxloom runner` processes.
pub struct ProcessHosts {
    pub registry: Arc<Registry>,
    pub fs: Arc<dyn Fs>,
    /// The ctxloom binary the runner verb is run from.
    pub program: PathBuf,
    /// The runners' directories, one per run.
    pub dir: PathBuf,
    pub reach: DaemonReach,
    /// The environment each runner process is started with: the daemon's
    /// kept variables alone (the engine's own travels in the launch).
    pub env: Vec<(OsString, OsString)>,
}

/// The runner of `program` not started, for `cause`: trying again may
/// start it (a directory or a spawn the host refused for now).
fn unstarted(program: &Path, cause: impl std::fmt::Display) -> ChildError {
    let failure = run_ports::LaunchFailure {
        deterministic: false,
        detail: cause.to_string(),
    };
    ChildError::unstarted(&program.display().to_string(), failure)
}

impl ProcessHosts {
    /// The arguments of the runner of `launch`, its bootstrap file at
    /// `bootstrap`.
    fn args(&self, launch: &RunnerLaunch<'_>, bootstrap: &Path) -> Vec<OsString> {
        let session = uuid::Uuid::from_slice(&launch.who.session.value)
            .map(|u| u.hyphenated().to_string())
            .unwrap_or_default();
        let mut args: Vec<OsString> = vec![
            RUNNER_VERB.into(),
            "--endpoint".into(),
            self.reach.endpoint.clone().into(),
            "--cert".into(),
            self.reach.cert.to_base64().into(),
            "--bootstrap".into(),
            bootstrap.as_os_str().to_os_string(),
            "--run".into(),
            launch.run.into(),
            "--session".into(),
            session.into(),
            "--engine".into(),
            launch.engine.into(),
        ];
        if let Some(transcripts) = &launch.transcripts {
            args.extend(["--transcripts".into(), transcripts.into()]);
        }
        args
    }
}

impl RunnerHosts for ProcessHosts {
    fn spawn(&self, launch: RunnerLaunch<'_>) -> Result<u32, ChildError> {
        let program = &self.program;
        let context = launch_context_wire(launch.launch, launch.spec)
            .map_err(|lifted| unstarted(program, format!("{lifted:?}")))?;
        self.registry.offer(launch.run, context);
        let dir = self.dir.join(launch.run);
        self.fs
            .create_dir_all(&dir, Mode::from_bits(0o700))
            .map_err(|e| unstarted(program, e))?;
        let bootstrap = dir.join(BOOTSTRAP_FILE);
        let bearer = Bearer::compose(launch.run, &launch.bootstrap);
        self.fs
            .write_atomic(
                &bootstrap,
                bearer.expose().as_bytes(),
                Perms::Exact(Mode::from_bits(0o600)),
            )
            .map_err(|e| unstarted(program, e))?;
        let mut command = os::process::Detach::new(program);
        command
            .args(self.args(&launch, &bootstrap))
            .env_clear()
            .envs(self.env.clone())
            .current_dir(&dir);
        if let Ok(log) = self
            .fs
            .open(&dir.join(LOG_FILE), Open::Append(Mode::from_bits(0o600)))
        {
            command.stderr(os::process::Stream::File(log));
        }
        let detached = os::process::spawn_detached(command).map_err(|e| unstarted(program, e))?;
        Ok(detached.id())
    }

    fn streams(&self) -> Arc<dyn RunnerStreams> {
        Arc::new(RegistryStreams::new(Arc::clone(&self.registry)))
    }
}
