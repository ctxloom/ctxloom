//! The daemon's driven children under runner processes (session-runner
//! design, step R4), behind the hosting switch, off by default: the runner
//! service mounted beside the daemon's own on its one listener (design
//! section 14), its transport admitting the user's bearer or a runner the
//! runner gate judges, and each child's runner a `ctxloom runner` process.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use credentials::OsTokenSource;
use daemon_api_grpc::{ControlEvents, CoordinatedWrites, Registry, RunnerServer};
use daemon_proto::runner::service::runner_service_server::RunnerServiceServer;
use file_system::Fs;
use hook_listener::Beside;
use runs_application::{ChildEvidence, ChildPlans, RunFacts, RunGate, StoreRunRecords};

use crate::serve::CoreEdge;

/// Whether this daemon hosts its driven children under runners: only a
/// test's daemon, and only when its switch says so; every other daemon
/// hosts them itself.
#[cfg(feature = "test-support")]
pub(crate) fn hosting_runners(env: &process_env::EnvSnapshot) -> bool {
    use ctxloom_compose::daemon::{HOSTING_RUNNER, HOSTING_VARIABLE};
    env.utf8(HOSTING_VARIABLE) == Some(HOSTING_RUNNER)
}

/// Off in every build but a test's.
#[cfg(not(feature = "test-support"))]
pub(crate) fn hosting_runners(_: &process_env::EnvSnapshot) -> bool {
    false
}

/// A runner's child launches: none is planned yet. A runner sends none in
/// this step (its agent's tools reach the daemon as they always have), so
/// the gate refuses any it is sent.
struct NoChildPlans;

impl ChildPlans for NoChildPlans {
    fn plan(&self, _: &RunFacts, _: &sessions::LaunchChild) -> Option<ChildEvidence> {
        None
    }
}

/// What a runner's control stream says that the daemon does not act on yet:
/// its lease renewals and its flushes are R5's (adoption), and an order's
/// answer is the fact its runner records.
struct Unheeded;

impl ControlEvents for Unheeded {
    fn alive(&self, _: &str) {}
    fn applied(&self, _: &str, _: &daemon_proto::runner::Applied) {}
    fn flushed(&self, _: &str) {}
}

/// The runners of this daemon: the gate that judges their bearers, and the
/// registry of those attached.
pub(crate) struct Runners {
    pub gate: Arc<RunGate>,
    pub registry: Arc<Registry>,
    edge: Arc<CoreEdge>,
}

impl Runners {
    /// The runners of the daemon whose core's edge is `edge`, when the
    /// hosting switch in `env` says it hosts its driven children under
    /// runners; none when it hosts them itself.
    pub(crate) fn switched(
        env: &process_env::EnvSnapshot,
        edge: &Arc<CoreEdge>,
    ) -> Option<Runners> {
        hosting_runners(env).then(|| Runners::over(edge))
    }

    /// The runners of the daemon whose core's edge is `edge`: their records
    /// read from its store, so a runner is judged by what its run recorded.
    pub(crate) fn over(edge: &Arc<CoreEdge>) -> Runners {
        let gate = RunGate::new(
            Arc::new(StoreRunRecords::new(Arc::clone(edge))),
            Arc::new(NoChildPlans),
            Arc::new(OsTokenSource),
        );
        Runners {
            gate: Arc::new(gate),
            registry: Arc::new(Registry::default()),
            edge: Arc::clone(edge),
        }
    }

    /// The runner service, beside the daemon's own on its listener.
    pub(crate) fn served(&self) -> Beside {
        let writes = CoordinatedWrites::new(Arc::clone(&self.edge), (*self.gate).clone());
        let server = RunnerServer::new(
            Arc::clone(&self.gate),
            Arc::clone(&self.registry),
            Arc::new(Unheeded),
            Arc::new(writes),
        );
        Beside::new(RunnerServiceServer::new(server))
    }

    /// What spawns each child's runner process: the binary `program`'s
    /// runner verb, its directory under `dir`, told to reach the daemon at
    /// `reach`, started with `env`.
    pub(crate) fn hosts(
        self,
        fs: &Arc<dyn Fs>,
        (program, dir): (PathBuf, PathBuf),
        reach: ctxloom_compose::daemon::DaemonReach,
        env: Vec<(OsString, OsString)>,
    ) -> ctxloom_compose::daemon::ProcessHosts {
        ctxloom_compose::daemon::ProcessHosts {
            registry: self.registry,
            fs: Arc::clone(fs),
            program,
            dir,
            reach,
            env,
        }
    }
}
