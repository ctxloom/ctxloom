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
use run_ports::{Bearer, ChildError, ChildSpec, Edge, Launch, Token, TokenSource};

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
    /// How each runner meets the daemon's absence: sent in its launch
    /// context.
    pub outage: runner_core::Outage,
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

/// One runner to start: the run it is the client of, as UUID text, and what
/// its process is told of it.
struct Starting<'a> {
    run: &'a str,
    session: String,
    engine: &'a str,
    transcripts: Option<&'a str>,
    bootstrap: &'a Token,
    launch: &'a Launch,
    spec: &'a ChildSpec,
}

impl ProcessHosts {
    /// The arguments of the runner of `starting`, its bootstrap file at
    /// `bootstrap`.
    fn args(&self, starting: &Starting<'_>, bootstrap: &Path) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            RUNNER_VERB.into(),
            "--endpoint".into(),
            self.reach.endpoint.clone().into(),
            "--cert".into(),
            self.reach.cert.to_base64().into(),
            "--bootstrap".into(),
            bootstrap.as_os_str().to_os_string(),
            "--run".into(),
            starting.run.into(),
            "--session".into(),
            starting.session.clone().into(),
            "--engine".into(),
            starting.engine.into(),
        ];
        if let Some(transcripts) = starting.transcripts {
            args.extend(["--transcripts".into(), transcripts.into()]);
        }
        args
    }

    /// The runner of `starting` spawned: its launch context offered to the
    /// registry first, its bootstrap token in a file only its user reads.
    fn start(&self, starting: Starting<'_>) -> Result<u32, ChildError> {
        let program = &self.program;
        let context = launch_context_wire(starting.launch, starting.spec, self.outage)
            .map_err(|lifted| unstarted(program, format!("{lifted:?}")))?;
        self.registry.offer(starting.run, context);
        let dir = self.dir.join(starting.run);
        self.fs
            .create_dir_all(&dir, Mode::from_bits(0o700))
            .map_err(|e| unstarted(program, e))?;
        let bootstrap = dir.join(BOOTSTRAP_FILE);
        let bearer = Bearer::compose(starting.run, starting.bootstrap);
        self.fs
            .write_atomic(
                &bootstrap,
                bearer.expose().as_bytes(),
                Perms::Exact(Mode::from_bits(0o600)),
            )
            .map_err(|e| unstarted(program, e))?;
        let mut command = os::process::Detach::new(program);
        command
            .args(self.args(&starting, &bootstrap))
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
}

/// A session id's UUID text; empty for bytes that are no UUID.
fn uuid_text(bytes: &[u8]) -> String {
    uuid::Uuid::from_slice(bytes)
        .map(|u| u.hyphenated().to_string())
        .unwrap_or_default()
}

impl RunnerHosts for ProcessHosts {
    fn spawn(&self, launch: RunnerLaunch<'_>) -> Result<u32, ChildError> {
        self.start(Starting {
            run: launch.run,
            session: uuid_text(&launch.who.session.value),
            engine: launch.engine,
            transcripts: launch.transcripts.as_deref(),
            bootstrap: &launch.bootstrap,
            launch: launch.launch,
            spec: launch.spec,
        })
    }

    fn streams(&self) -> Arc<dyn RunnerStreams> {
        Arc::new(RegistryStreams::new(Arc::clone(&self.registry)))
    }
}

/// What the launch runner is given to start a run's runner from: the engine's
/// launch and the child spec, as the environment's gathering made them.
pub type RunnerHandoff = (Launch, ChildSpec);

/// The spawn half of the launch runner: a bootstrap token minted and its
/// digest recorded on the run BEFORE the runner is spawned, so the runner
/// gate admits its exchange whenever it dials; then the runner spawned by
/// `hosts`.
pub struct SpawnRunners<E: Edge> {
    pub hosts: ProcessHosts,
    pub tokens: Arc<dyn TokenSource>,
    pub edge: Arc<E>,
    /// Where the engine writes its transcripts, by engine name.
    pub transcripts: fn(&str, &ChildSpec) -> Option<String>,
}

impl<E: Edge> run_application::Spawn<RunnerHandoff> for SpawnRunners<E> {
    async fn spawn(
        &self,
        run: &str,
        owed: &run_application::Owed,
        (launch, spec): RunnerHandoff,
    ) -> Result<u32, ChildError> {
        let program = &self.hosts.program;
        let root = uuid::Uuid::parse_str(run)
            .map(|id| angzarr_embedded::v1::Uuid {
                value: id.as_bytes().to_vec().into(),
            })
            .map_err(|e| unstarted(program, e))?;
        let token = self.tokens.mint();
        let book = runs_application::credential_book(
            &root,
            runs::CredentialKind::Bootstrap,
            token.digest().as_bytes(),
        );
        // A projection or downstream failure still wrote the digest.
        match self.edge.record(book).await {
            Ok(_)
            | Err(
                angzarr_embedded::Failure::Projection { .. }
                | angzarr_embedded::Failure::Downstream { .. },
            ) => {}
            Err(other) => return Err(unstarted(program, format!("{other:?}"))),
        }
        let transcripts = (self.transcripts)(&owed.engine, &spec);
        self.hosts.start(Starting {
            run,
            session: owed.session.clone(),
            engine: &owed.engine,
            transcripts: transcripts.as_deref(),
            bootstrap: &token,
            launch: &launch,
            spec: &spec,
        })
    }
}

#[cfg(test)]
#[path = "runner_hosts.test.rs"]
mod tests;
