//! What the process is given by its program, and what the runner of the new core and the old one both make of it: the body of the agent, the
//! agent of a run before, the signals.

use std::path::PathBuf;
use std::sync::Arc;

use file_system::Fs;
use host_launcher::HostLauncher;
use process_env::EnvSnapshot;
use worker_host::{HostEnding, Places, WorkerHomes};
use worker_ports::WorkerAt;
use worker_runner::{ChildEnv, Equipment, Leftovers, RunnerBody};

use super::brought::Brought;
use super::surroundings::HostSurroundings;
use crate::container::{BoxLauncher, SharedSetup};
use crate::error::{boxed, Failure, NextError};
use crate::programs;
use crate::seams::Seams;

/// What the process is given by its program.
pub struct Host<'a> {
    pub env: &'a EnvSnapshot,
    pub fs: Arc<dyn Fs>,
    pub places: &'a Places,
    pub seams: &'a Seams,
    /// More for the agent's environment: a test names its stand-in here. Empty in the real program.
    pub agent_env: std::collections::BTreeMap<String, String>,
}

pub(super) fn failed(what: &str, e: impl std::fmt::Display) -> Failure {
    boxed(NextError::RunnerFailed {
        why: format!("{what}: {e}"),
    })
}

pub(super) fn leftovers(host: &Host<'_>) -> Leftovers {
    Leftovers::new(
        programs::chosen().running(Arc::clone(&host.fs)),
        host.seams.ending(Arc::new(HostEnding::with_moments(
            Arc::clone(&host.fs),
            Arc::clone(&host.seams.moments),
        ))),
    )
}

/// The first of `kinds` that this process is sent, as its number: waited for by the returned future, which is asked for before the signals
/// can come. The one place that listens, for a person's own worker, for the old one-off request and for the new.
pub(super) fn signal_heard(
    kinds: &[tokio::signal::unix::SignalKind],
) -> Result<futures::future::BoxFuture<'static, Option<i32>>, Failure> {
    let mut streams = Vec::new();
    for kind in kinds {
        streams.push((
            kind.as_raw_value(),
            tokio::signal::unix::signal(*kind).map_err(|e| failed("the signals", e))?,
        ));
    }
    Ok(Box::pin(async move {
        futures::future::select_all(streams.iter_mut().map(|(number, stream)| {
            let number = *number;
            Box::pin(async move { stream.recv().await.map(|()| number) })
        }))
        .await
        .0
    }))
}

/// The program's adapter, its hooks and its tools calling this very program by its path: the name `ctxloom` is the installed one's, or
/// none, and the agent finds the program that runs it wherever its PATH goes.
pub(super) fn adapter_here(host: &Host<'_>) -> program_ports::Adapter {
    programs::chosen().adapter(
        std::env::current_exe().ok().as_deref(),
        host.env,
        host.fs.as_ref(),
    )
}

/// The body of this run's agent, on what the host has: Claude's adapter, the real launcher and ending, the door's record.
pub(super) fn make_body(
    host: &Host<'_>,
    at: WorkerAt,
    one_off: bool,
    record: Arc<dyn worker_ports::RunRecord>,
    door: &Arc<door_grpc::RunningDoor>,
    brought: Option<Arc<std::sync::OnceLock<Brought>>>,
    boxed: SharedSetup,
) -> Arc<RunnerBody> {
    let user_home = host.env.home().map_or_else(PathBuf::new, PathBuf::from);
    let adapter = adapter_here(host);
    let in_box = programs::chosen().adapter_without_callbacks(host.env, host.fs.as_ref());
    let equipment = Equipment {
        program: adapter.program,
        in_box: Some(in_box.program),
        wake: programs::chosen().wake(),
        // The host's launcher, until the reader of the launch finds that the agent is to work in a box and says what it is made of.
        launcher: Arc::new(BoxLauncher::over(
            Arc::new(HostLauncher::default()),
            Arc::clone(&boxed),
        )),
        ending: Arc::new(crate::container::BoxEnding::over(
            Arc::new(HostEnding::with_moments(
                Arc::clone(&host.fs),
                Arc::clone(&host.seams.moments),
            )),
            boxed,
        )),
        surroundings: Arc::new(HostSurroundings {
            places: host.places.clone(),
            fs: Arc::clone(&host.fs),
            homes: WorkerHomes::new(host.places.clone(), Arc::clone(&host.fs)),
            engine: adapter.engine,
            in_box: in_box.engine,
            door: Arc::clone(door),
            user_home,
            more: host.agent_env.clone(),
            brought,
            environ: host.env.vars_utf8().into_iter().collect(),
        }),
        record,
        moments: Arc::clone(&host.seams.moments),
        runtime: tokio::runtime::Handle::current(),
        env: ChildEnv::new(host.env.vars_utf8().into_iter().collect()),
        prompts_off: |settings| programs::chosen().prompts_off(settings),
        conversations: programs::chosen().conversations(Arc::clone(&host.fs), programs::lent()),
    };
    Arc::new(if one_off {
        RunnerBody::one_off(equipment)
    } else {
        RunnerBody::new(equipment, at)
    })
}

/// A test makes a disk with no room by a limit on the size of a file for this process alone, whose default answer is a signal that
/// ends it; a full disk has none, and says no to the write. The real program is not told to ignore it.
#[cfg(feature = "test-support")]
pub(super) fn ignore_the_file_size_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    if let Ok(mut caught) = signal(SignalKind::from_raw(libc::SIGXFSZ)) {
        drop(tokio::spawn(async move {
            while caught.recv().await.is_some() {}
        }));
    }
}
