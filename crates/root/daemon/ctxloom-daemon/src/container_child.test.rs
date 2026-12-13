//! A container child started THROUGH THE DAEMON: the daemon's own launcher
//! (`serve::launcher`, with its `containing(container_launcher(..))`) over a
//! real store and a real ctxloom home, a real session home prepared by the
//! launch, and the machine's rootless podman. The hosted engine is a stand-in
//! that runs `sh` in the image, so no model and no network are needed: what
//! is proved is that the launch gets as far as a running container whose
//! engine sees the home ctxloom prepared for it.
//!
//! Runs only when `CTXLOOM_LANE=container`; then the agent image the daemon
//! looks for (the `mock` engine's, on the project's own base) is built first
//! by the same use case `ctxloom container build` runs, and a missing podman
//! FAILS the test.

use agent_feed_port::FeedError;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_feed_port::{ChildMessage, MessageDelivery, Queued};
use angzarr_embedded::v1::{CommandBook, Cover};
use angzarr_embedded::CommandBookExt;
use daemon_application::HostedEngine;
use run_ports::{
    ChildControl, ChildEngine, ChildError, ChildObservation, ChildSpec, Ended, Engine, EngineError,
    Exit, HomeFile, PrepareRequest, Prepared, StartedChild, TurnCommand, TurnOutcome, TurnOutput,
    TurnRequest,
};

use crate::{fixtures, InProcessCore};

const OWNER: &str = "5f0c7a52-1111-5111-8111-000000000001";
const CHILD: &str = "5f0c7a52-2222-5222-8222-000000000002";
const PROJECT: &str = "calm-otter";
const ENGINE: &str = "mock";
/// What the stand-in engine's prepare leaves in the session home.
const PREPARED: &str = "prepared-by-ctxloom.txt";
const PREPARED_TEXT: &str = "the engine's own prepared file";

/// An engine that prepares one file in the child's home and starts its child
/// as `sh`, which says what it can see and ends.
#[derive(Default)]
struct Shell {
    /// What the child printed, once started.
    said: Mutex<Option<Result<String, String>>>,
}

impl Engine for Shell {
    fn name(&self) -> &str {
        ENGINE
    }

    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        Ok(Prepared {
            files: vec![HomeFile {
                executable: false,
                rel: PREPARED.to_string(),
                bytes: PREPARED_TEXT.as_bytes().to_vec(),
            }],
            copy_in: Vec::new(),
            seeds: Vec::new(),
            left_out: Vec::new(),
            context_path: format!("{}/CONTEXT.md", request.home),
            workspace_files: Vec::new(),
        })
    }

    fn drive_turn(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a hosted child takes no turn command")
    }

    fn finish_turn(&self, _: &TurnOutput) -> TurnOutcome {
        unreachable!("a hosted child takes no turn command")
    }

    fn drive_interactive(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a hosted child is no terminal")
    }
}

struct Done;

impl agent_feed_port::AgentFeed for Done {
    fn send(
        &self,
        recorded: agent_feed_port::Recorded,
        _: &agent_feed_port::Queueing,
        _: ChildMessage,
        _: MessageDelivery,
    ) -> Result<Queued, agent_feed_port::Unsent> {
        Err(agent_feed_port::Unsent {
            error: FeedError::Closed,
            recorded,
        })
    }

    fn clear(
        &self,
        _: agent_feed_port::Recorded,
        _: &agent_feed_port::Clearing,
    ) -> Result<Queued, FeedError> {
        Err(FeedError::Closed)
    }
}

impl ChildControl for Done {
    fn pid(&self) -> u32 {
        0
    }

    fn interrupt(&self, _: &agent_feed_port::Cause) -> Result<bool, ChildError> {
        Ok(false)
    }

    fn end(&self, _: Duration, _: Option<&agent_feed_port::Cause>) -> Result<Ended, ChildError> {
        Ok(Ended {
            exit: Exit {
                code: Some(0),
                signal: None,
            },
            undelivered: Vec::new(),
        })
    }
}

impl ChildEngine for Shell {
    fn deliveries(&self) -> &'static [MessageDelivery] {
        &[MessageDelivery::Wake]
    }

    fn command(&self, spec: &ChildSpec) -> Result<TurnCommand, ChildError> {
        let mut command = TurnCommand::new("sh");
        command.args = vec![
            "-c".to_string(),
            format!("echo \"HOME=$HOME\"; cat \"$HOME/{PREPARED}\""),
        ];
        command.env = spec.env.clone();
        // As an engine's own `command` does: its home and its XDG bases are
        // the child's prepared home.
        for name in ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"] {
            command.env.insert(name.to_string(), spec.home.clone());
        }
        command.cwd = spec.cwd.clone();
        Ok(command)
    }

    fn stdio(&self) -> run_ports::Stdio {
        run_ports::Stdio::StreamJson
    }

    fn start(
        &self,
        _: &ChildSpec,
        launch: &run_ports::Launch,
        launcher: &dyn run_ports::RunnerLauncher,
    ) -> Result<StartedChild, ChildError> {
        let started = launcher
            .start_child(launch)
            .map_err(|failure| ChildError::unstarted("sh", failure));
        let said = match started {
            Ok(mut piped) => {
                let mut out = String::new();
                let _ = piped.stdout.read_to_string(&mut out);
                let mut err = String::new();
                let _ = piped.stderr.read_to_string(&mut err);
                let _ = piped.process.wait();
                Ok(format!("{out}{err}"))
            }
            Err(error) => Err(error.to_string()),
        };
        let failed = said.is_err();
        *self.said.lock().unwrap() = Some(said);
        if failed {
            return Err(ChildError::Feed(FeedError::Closed));
        }
        Ok(StartedChild {
            control: Box::new(Done),
            observations: Box::new(std::iter::once(ChildObservation::Exited {
                exit: Exit {
                    code: Some(0),
                    signal: None,
                },
                detail: String::new(),
            })),
        })
    }
}

fn host_lane() -> bool {
    process_env::EnvSnapshot::from_process().utf8("CTXLOOM_LANE") == Some("container")
}

fn session_cover(session: &str) -> Cover {
    Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes(
            *uuid::Uuid::parse_str(session).expect("a uuid").as_bytes(),
        )),
        edition: None,
    }
}

fn handle_book(session: &str, command: impl Into<sessions::SessionCommand>) -> CommandBook {
    CommandBook::command_of(session_cover(session), &command.into())
}

/// The daemon's own launcher starts a container child on the machine's rootless podman, and the
/// engine inside sees the home ctxloom prepared for it; runs only in the container lane
/// (`CTXLOOM_LANE=container`).
#[test]
fn a_container_child_is_started_through_the_daemon_and_sees_its_prepared_home() {
    if !host_lane() {
        eprintln!("SKIP: CTXLOOM_LANE is not container");
        return;
    }
    // The launch's futures are large: the test body runs on a stack of its own.
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(32 * 1024 * 1024)
                .enable_all()
                .build()
                .expect("a runtime")
                .block_on(started_through_the_daemon());
        })
        .expect("a thread")
        .join()
        .expect("the test body passed");
}

#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
async fn started_through_the_daemon() {
    // A daemon's environment is the spawner's `PATH` and little else
    // (`daemon_env`): never its home or its XDG bases.
    let path = process_env::EnvSnapshot::from_process()
        .utf8("PATH")
        .unwrap_or_default()
        .to_string();
    let process = Arc::new(process_env::EnvSnapshot::of([("PATH", path.as_str())]));
    let root = fixtures::root();
    let fs = fixtures::fs();
    let base = fs.canonicalize(root.root()).expect("canonical");
    let home = base.join("home").join(".ctxloom");
    let temp = base.join("tmp");
    let project = base.join("work").join("proj");
    fixtures::mkdirs(&temp);
    lay_project(&fs, &project);
    image_built_as_container_build_does(&fs, &process, &project);
    let store = ctxloom_store_sqlite::Stores::new(Arc::clone(&fs), home.clone())
        .open()
        .await
        .expect("the store opens");
    let mut kept = crate::Projectors::default();
    let core = InProcessCore::start_with(store, |store| {
        kept = crate::Projectors::filled(store);
        kept.clone()
    })
    .await;
    let sealing: Arc<dyn run_ports::Sealing> = Arc::new(run_ports::TestSealing);
    let pace = crate::Pace {
        idle: Duration::from_secs(3600),
        poll: Duration::from_millis(5),
        hand_over: Duration::from_secs(1),
    };
    let shared = super::shared_over(&kept, (&fs, &home), pace);
    let engine = Arc::new(Shell::default());
    let say: super::Say = Arc::new(Mutex::new(Box::new(|line: &str| {
        eprintln!("daemon: {line}")
    })));
    let mut launcher = super::launcher(
        &fs,
        (&home, &temp),
        &core.edge(),
        &kept,
        (
            vec![HostedEngine {
                engine: engine.clone(),
                child: engine.clone(),
                transcripts: Arc::new(|_| None),
                for_launch: None,
            }],
            None,
            &process,
        ),
        (
            super::told(&home, std::env::consts::OS.to_string(), None),
            &sealing,
            shared.wake(),
            0,
        ),
        (say, daemon_api::Holders::default()),
    );
    owner_launches_child(&core.edge(), &project, &path).await;
    for _ in 0..40 {
        launcher.tick(core.store(), core.catalog(), false).await;
        if engine.said.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let said = engine.said.lock().unwrap().clone();
    drop(launcher);
    // The pumps of a hosted child may still hold the store: the test is over.
    let _ = core.close().await;
    let said = said
        .expect("the daemon started the child")
        .expect("the container child started through the daemon");
    assert!(said.contains(PREPARED_TEXT), "{said}");
}

/// The agent image of `project`'s `mock` engine, built the way `ctxloom
/// container build mock` builds it: on the project's own base.
fn image_built_as_container_build_does(
    fs: &Arc<dyn file_system::Fs>,
    env: &Arc<process_env::EnvSnapshot>,
    project: &Path,
) {
    use isolation_ports::Images as _;
    let devcontainer =
        ctxloom_compose::devcontainer::detect(&**fs, project).expect("the devcontainer reads");
    let images = ctxloom_compose::containers::host_images(fs, env);
    let choice = images
        .choose(ENGINE, None, devcontainer.as_ref())
        .expect("an image is chosen");
    if !images.present("podman", &choice) {
        images
            .build("podman", &choice, &mut |_| {})
            .expect("the image builds");
    }
}

/// The project on disk: a repository, ctxloom's private state, its marker and
/// a devcontainer, whose base is what `container build` builds on and so what
/// a child must run on.
fn lay_project(fs: &Arc<dyn file_system::Fs>, project: &Path) {
    for dir in [
        ".git/hooks",
        ".ctxloom/cache",
        ".ctxloom/state",
        ".devcontainer",
    ] {
        fixtures::mkdirs(project.join(dir));
    }
    for (name, text) in [
        (
            ".devcontainer/devcontainer.json",
            "{\"build\": {\"dockerfile\": \"Dockerfile\"}}\n",
        ),
        (
            ".devcontainer/Dockerfile",
            "FROM docker.io/library/alpine:3.20\n",
        ),
        (".ctxloom/project", PROJECT),
    ] {
        fs.write_atomic(
            &project.join(name),
            text.as_bytes(),
            file_system::Perms::Exact(os::Mode::from_bits(0o644)),
        )
        .expect("a project file");
    }
}

/// The records the daemon hosts a child from: the project named, its owner
/// minted and watched, and the owner's launch of the child on a container
/// runtime, which carries the child's environment (`PATH`, as a launcher's
/// does).
async fn owner_launches_child(edge: &Arc<impl run_ports::Edge>, project: &Path, path: &str) {
    edge.handle(CommandBook::command_of(
        Cover {
            domain: projects::PROJECTS_DOMAIN.to_string(),
            root: Some(sessions::project_id_root(PROJECT)),
            edition: None,
        },
        &projects::ProjectCommand::from(projects::NameProject {
            project_id: PROJECT.to_string(),
            harp: "calm-quiet-heron".to_string(),
        }),
    ))
    .await
    .expect("the project is named");
    edge.handle(handle_book(
        OWNER,
        sessions::MintSession {
            harp: "boss".to_string(),
            project_id: PROJECT.to_string(),
            project_dir: project.display().to_string(),
            output_dir: project.join("out").display().to_string(),
            engine: ENGINE.to_string(),
            origin: sessions::Origin::Agent,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        },
    ))
    .await
    .expect("the owner is minted");
    edge.handle(sessions::watch_opened_book(OWNER, "test-watcher").unwrap())
        .await
        .expect("watched");
    edge.handle(
        sessions::agent_launch_book(
            CHILD,
            sessions::AgentLaunch {
                owner: Some(sessions::SessionRef {
                    project_id: PROJECT.to_string(),
                    session: OWNER.to_string(),
                }),
                harp: "kid".to_string(),
                engine: ENGINE.to_string(),
                env: vec![sessions::ChildEnvEntry {
                    name: "PATH".to_string(),
                    sealed: Vec::new(),
                    plain: path.to_string(),
                }],
                runtime: "container-rootless".to_string(),
                workspace: "none".to_string(),
                grant: Some(sessions::owned_child_grant()),
                ..sessions::AgentLaunch::default()
            },
        )
        .unwrap(),
    )
    .await
    .expect("the child's launch is recorded");
    edge.handle(handle_book(
        OWNER,
        sessions::LaunchChild {
            child_project_id: PROJECT.to_string(),
            child_session: CHILD.to_string(),
            child_root: project.display().to_string(),
            trust: sessions::TargetTrust {
                same_project: true,
                trusted: true,
            },
            delegation_limit: 16,
            requester: None,
            runtime: "container-rootless".to_string(),
            workspace: "none".to_string(),
            harp: String::new(),
            output_dir: String::new(),
            output_sources: Some(sessions::SourceIds::default()),
            output_recorded: None,
        },
    ))
    .await
    .expect("the child is launched");
}
