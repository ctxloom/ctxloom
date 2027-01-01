//! What the tests of the body share: a record that is read, a host that is scripted, the stand-in agent's program, and the
//! wiring of a body over Claude's adapter. Test code: it starts processes and reads files, as the test crates do.

#![allow(
    dead_code,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its processes, files, threads and environment are the test's own"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use engine_claude::{Claude, TerminalWake};
use engine_ports::{Conversations, LaunchVariables, RunnerLauncher};
use futures::future::BoxFuture;
use test_dir::TestDir;
use worker_ports::{
    CannotEnd, CannotIdentify, DoorAddress, Ended, Ending, Moments, NoMoments, Place, Process,
    RecordError, Role, RunId, RunRecord, Seen, StartError, StartOrder, WorkerAt, WorkerName,
};
use worker_runner::{ChildEnv, Equipment, RunnerBody, Surrounded, Surroundings};
use worker_test_support::TEST_HOME_VARIABLE;

/// How long a test waits for what it expects before it says it did not come. A backstop, never a wait by the clock.
pub const BACKSTOP: Duration = Duration::from_secs(20);

/// What a program's adapter knows of its conversations: Claude's variables, and the default answer of a conversation (it holds nothing).
pub struct Claudes;

impl Conversations for Claudes {
    fn waits_out_limit(&self, env: &std::collections::BTreeMap<String, String>) -> bool {
        env.get(engine_claude::RETRY_WATCHDOG).map(String::as_str) == Some("1")
    }

    fn launch_variables(&self, go_on: bool) -> LaunchVariables {
        engine_claude::go_on_variables(go_on)
    }
}

/// The record: what the body told, in order, with a wait for what a test expects.
#[derive(Default)]
pub struct Recorder {
    seen: Mutex<Vec<Seen>>,
    bell: Condvar,
}

impl Recorder {
    pub fn all(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// Blocks until `ready` holds of what was told, and answers it.
    pub fn wait(&self, what: &str, ready: impl Fn(&[Seen]) -> bool) -> Vec<Seen> {
        let guard = self.seen.lock().unwrap();
        let (guard, out) = self
            .bell
            .wait_timeout_while(guard, BACKSTOP, |seen| !ready(seen))
            .unwrap();
        assert!(
            !out.timed_out(),
            "did not come within {BACKSTOP:?}: {what}; told so far: {guard:#?}"
        );
        guard.clone()
    }

    pub fn exits(&self) -> Vec<Seen> {
        self.all()
            .into_iter()
            .filter(|s| matches!(s, Seen::AgentExited { .. }))
            .collect()
    }
}

impl RunRecord for Recorder {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        self.seen.lock().unwrap().push(seen);
        self.bell.notify_all();
        Box::pin(async { Ok(()) })
    }
}

/// An ending that knows no process: it names the one process it was told of, and records what it was asked to end.
pub struct Scripted {
    pub process: Process,
    pub ended: Mutex<Vec<(Process, Duration)>>,
}

impl Scripted {
    pub fn named(pid: u32, started: &str) -> Arc<Scripted> {
        Arc::new(Scripted {
            process: Process {
                pid,
                started: started.to_string(),
                place: String::new(),
            },
            ended: Mutex::new(Vec::new()),
        })
    }
}

impl Ending for Scripted {
    fn identify(&self, _: u32) -> Result<Process, CannotIdentify> {
        Ok(self.process.clone())
    }

    fn end(&self, left: &Process, grace: Duration) -> Result<Ended, CannotEnd> {
        self.ended.lock().unwrap().push((left.clone(), grace));
        Ok(Ended::Ended)
    }
}

/// The host's making of a home: folders in the test's own directory.
pub fn surroundings(dir: &Path, agent_env: BTreeMap<String, String>) -> Arc<dyn Surroundings> {
    let dir = dir.to_path_buf();
    Arc::new(
        move |order: &StartOrder| -> Result<Surrounded, StartError> {
            let worker = dir.join("worker").join(order.worker.as_str());
            let home = worker.join("home");
            std::fs::create_dir_all(&home).map_err(|e| StartError::new(e.to_string()))?;
            let context_path = home.join("CTXLOOM.md");
            std::fs::write(&context_path, &order.guidance)
                .map_err(|e| StartError::new(e.to_string()))?;
            Ok(Surrounded {
                home,
                context_path,
                rendezvous: worker.join("messaging.sock"),
                agent_env: agent_env.clone(),
                role_env: worker_runner::RoleEnv::default(),
            })
        },
    )
}

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
}

/// What a body stands on, Claude's adapter and all: the one that the program has.
pub struct Wiring {
    pub record: Arc<Recorder>,
    pub launcher: Arc<dyn RunnerLauncher>,
    pub ending: Arc<dyn Ending>,
    pub surroundings: Arc<dyn Surroundings>,
    pub moments: Arc<dyn Moments>,
    pub env: BTreeMap<String, String>,
    pub handle: tokio::runtime::Handle,
}

impl Wiring {
    pub fn equipment(&self) -> Equipment {
        let claude = Arc::new(Claude::new());
        Equipment {
            in_box: None,
            program: claude,
            wake: Arc::new(TerminalWake),
            launcher: Arc::clone(&self.launcher),
            ending: Arc::clone(&self.ending),
            surroundings: Arc::clone(&self.surroundings),
            record: self.record.clone(),
            moments: Arc::clone(&self.moments),
            runtime: self.handle.clone(),
            env: ChildEnv::new(self.env.clone()),
            prompts_off: engine_claude::prompts_off,
            conversations: Arc::new(Claudes),
        }
    }

    pub fn body(&self, at: WorkerAt) -> RunnerBody {
        RunnerBody::new(self.equipment(), at)
    }

    /// The body of a one-off request, which is the one kind that may start in a container.
    pub fn one_off_body(&self) -> RunnerBody {
        RunnerBody::one_off(self.equipment())
    }
}

pub fn no_moments() -> Arc<dyn Moments> {
    Arc::new(NoMoments)
}

pub fn order(dir: &Path, at: WorkerAt, program: &str) -> StartOrder {
    StartOrder {
        run: RunId::from("run-1"),
        worker: WorkerName::from("brave-otter"),
        role: Role {
            name: "worker".to_string(),
            program: program.to_string(),
            model: String::new(),
            effort: String::new(),
            settings: None,
            same_folder: false,
            place: Place::Host,
        },
        guidance: "be kind".to_string(),
        resume: None,
        directory: dir.to_path_buf(),
        at,
        door: DoorAddress::new("http://127.0.0.1:1", "r.secret-key"),
        goes_on: false,
        ask_wait: std::time::Duration::ZERO,
        trusted: true,
        started_empty: false,
        waits_out_limit: true,
        read: None,
    }
}

/// The stand-in agent's program, found beside the test's own in the target folder; built when a narrow run (`-p worker-runner`)
/// did not.
pub fn stand_in_exe() -> PathBuf {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let test = std::env::current_exe().unwrap();
        let target = test.parent().and_then(Path::parent).unwrap().to_path_buf();
        let exe = target.join("stand-in-agent");
        if !exe.exists() {
            let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../Cargo.toml");
            let built = std::process::Command::new(
                std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()),
            )
            .args([
                "build",
                "-q",
                "-p",
                "next-acceptance",
                "--bin",
                "stand-in-agent",
                "--manifest-path",
            ])
            .arg(manifest)
            .status()
            .unwrap();
            assert!(
                built.success() && exe.exists(),
                "the stand-in agent could not be built"
            );
        }
        exe
    })
    .clone()
}

/// A test home with its own folder for everything a body makes.
pub fn test_home(name: &str) -> TestDir {
    TestDir::new(name)
}

pub fn agent_env(home: &Path) -> BTreeMap<String, String> {
    BTreeMap::from([
        (TEST_HOME_VARIABLE.to_string(), home.display().to_string()),
        ("STAND_IN_ID".to_string(), "worker1".to_string()),
    ])
}

/// An ending that says of every process that it is gone: it exited, and was reaped, before it was looked at.
pub struct AlreadyGone;

impl worker_ports::Ending for AlreadyGone {
    fn identify(&self, pid: u32) -> Result<worker_ports::Process, worker_ports::CannotIdentify> {
        Err(worker_ports::CannotIdentify {
            pid,
            ext_err_txt: "no such process".to_owned(),
            gone: true,
        })
    }

    fn end(
        &self,
        _: &worker_ports::Process,
        _: Duration,
    ) -> Result<worker_ports::Ended, worker_ports::CannotEnd> {
        Ok(worker_ports::Ended::Gone)
    }
}

/// Starts the agent and waits until it is born (the start returns at once): whoever looks at the process next finds it.
pub fn started(
    body: &worker_runner::RunnerBody,
    order: StartOrder,
) -> Result<(), worker_ports::StartError> {
    use worker_ports::AgentBody as _;
    body.start(order)?;
    let begun = std::time::Instant::now();
    while !body.born() && begun.elapsed() < BACKSTOP {
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
