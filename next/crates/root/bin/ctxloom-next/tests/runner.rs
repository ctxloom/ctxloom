//! The runner as a program: `ctxloom-next runner WORKER RUN` against the real `nats-server`, with the stand-in agent as its agent and
//! a scripted daemon on the other side of `runner-wire`. The daemon's worker is the real aggregate in this process, on the same bus.
//!
//! Every race is forced by what a process tells (a line of the stand-in's events, a moment held or killed at), none is waited for
//! by the clock; the waits are on a bell and have a backstop that fails the test.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "test code: its processes, stores and files are the test's own"
)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_bus_nats::{CommandReceiver, CommandSender};
use angzarr_embedded::angzarr_bus::stop;
use angzarr_embedded::v1::Cover;
use angzarr_embedded::{Payload as _, Registry, Remote};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use bearer_token::Token;
use file_system::{Fs, Os};
use futures::future::BoxFuture;
use next_acceptance::agent_handle::AgentHandle;
use run::domain::RunClient;
use runner_app::ids;
use runner_door::{RunDoorKeys, RunnersDoor};
use runner_wire::wire;
use runner_wire::{DaemonAnswers, Refusal, ToStart, Who};
use serde_json::json;
use test_dir::TestDir;
use worker::default_worker::DefaultWorker;
use worker_bus::{client_options, Bus, Expected, KeyFile, Keys as _, Pings};
use worker_ports::RunDoor as _;
use worker_ports::{RunId, WorkerName};
use worker_test_support::{TestMoments, TEST_HOME_VARIABLE};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");
const WORKER: &str = "brisk-copper-moth";
const BOSS: &str = "amber-quiet-heron";
const WITHIN: Duration = Duration::from_secs(10);
const BACKSTOP: Duration = Duration::from_secs(30);

fn fs() -> Arc<dyn Fs> {
    Arc::new(Os::new(os::host(), Path::new("/")).expect("the real file system"))
}

fn nats_server() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../..");
    root.join("target/nats-server")
        .join(Expected::pinned().version)
        .join("nats-server")
}

/// The stand-in agent's program, beside the test's own in the target folder.
fn stand_in_exe() -> PathBuf {
    let test = std::env::current_exe().expect("this test's own path");
    let target = test
        .parent()
        .and_then(Path::parent)
        .expect("the target folder");
    let exe = target.join("stand-in-agent");
    assert!(
        exe.exists(),
        "no stand-in agent at {}: build the workspace first",
        exe.display()
    );
    exe
}

type Shop = App<Arc<SqliteStore>>;

/// The messages of an order, by their ids.
type Texts = Vec<(String, String)>;

/// What the scripted daemon answers.
struct Scripted {
    program: PathBuf,
    folder: PathBuf,
    /// The texts of the order, by the run asked for.
    texts: Mutex<Vec<(String, Texts)>>,
    asked: Mutex<Vec<String>>,
    /// The conversation that the order says to resume, and whether its texts are marked as given before and not answered.
    resume: Mutex<(String, bool)>,
}

impl DaemonAnswers for Scripted {
    fn what_to_start(
        &self,
        who: Who,
        ask: wire::WhatToStart,
    ) -> BoxFuture<'_, Result<ToStart, Refusal>> {
        Box::pin(async move {
            assert_eq!(who.worker, WORKER);
            self.asked.lock().unwrap().push(ask.run.clone());
            let texts = self
                .texts
                .lock()
                .unwrap()
                .iter()
                .find(|(run, _)| *run == ask.run)
                .map(|(_, t)| t.clone())
                .unwrap_or_default();
            let (resume, retry) = self.resume.lock().unwrap().clone();
            Ok(ToStart::Order(wire::Order {
                ask_wait_seconds: 300,
                cut: Vec::new(),
                turn_wait_seconds: 600,
                loadout: Some(words::wire::Loadout {
                    role: "worker".into(),
                    program: self.program.display().to_string(),
                    place: "host".into(),
                    folder: self.folder.display().to_string(),
                    guidance: "be kind".into(),
                    prompts_on: true,
                    ways: vec![
                        words::wire::Way::Wake.into(),
                        words::wire::Way::Steer.into(),
                        words::wire::Way::Urgent.into(),
                        words::wire::Way::Interrupt.into(),
                    ],
                    ..words::wire::Loadout::default()
                }),
                resume,
                texts: texts
                    .into_iter()
                    .map(|(id, text)| words::wire::Text {
                        id,
                        text,
                        way: words::wire::Way::Wake.into(),
                        from: "alice".into(),
                        retry,
                    })
                    .collect(),
            }))
        })
    }
    fn open_child(
        &self,
        _: Who,
        _: wire::OpenChild,
    ) -> BoxFuture<'_, Result<wire::ChildOpened, Refusal>> {
        Box::pin(async {
            Err(Refusal::NoSuchRole {
                role: "none".into(),
            })
        })
    }
    fn send_message(
        &self,
        _: Who,
        _: wire::SendMessage,
    ) -> BoxFuture<'_, Result<wire::Sent, Refusal>> {
        Box::pin(async {
            Err(Refusal::NoSuchWorker {
                worker: "none".into(),
            })
        })
    }
    fn stop_child(
        &self,
        _: Who,
        _: wire::StopChild,
    ) -> BoxFuture<'_, Result<wire::ChildStopped, Refusal>> {
        Box::pin(async {
            Err(Refusal::NotYourChild {
                worker: "none".into(),
            })
        })
    }
    fn clear_child(
        &self,
        _: Who,
        _: wire::ClearChild,
    ) -> BoxFuture<'_, Result<wire::ChildCleared, Refusal>> {
        Box::pin(async { Ok(wire::ChildCleared::default()) })
    }
    fn close_child(
        &self,
        _: Who,
        _: wire::CloseChild,
    ) -> BoxFuture<'_, Result<wire::ChildClosed, Refusal>> {
        Box::pin(async {
            Err(Refusal::NotYourChild {
                worker: "none".into(),
            })
        })
    }
    fn list_workers(&self, _: Who) -> BoxFuture<'_, Result<wire::Workers, Refusal>> {
        Box::pin(async { Ok(wire::Workers::default()) })
    }
}

/// A nats-server that answers, and its address. The bus looks for a free port and lets it go, so another program can take it before the
/// server has it: a server that ended is started again on a port looked for anew, as the supervisor does.
async fn started_bus(bus: &Bus, key: &Token) -> (Child, String) {
    let start = || {
        let launch = bus.prepare().expect("the bus is prepared");
        let server = Command::new(&launch.program)
            .args(&launch.args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("nats-server starts");
        (server, launch.url)
    };
    let (mut server, mut url) = start();
    tokio::time::timeout(BACKSTOP, async {
        loop {
            if server.try_wait().expect("it can be asked for").is_some() {
                (server, url) = start();
            }
            if worker_bus::answers(&url, key).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the bus answers");
    (server, url)
}

/// The real bus of the test, the daemon's side (the scripted answers and the worker aggregate) and the places of the data directory.
struct World {
    dir: TestDir,
    nats: Child,
    key: Token,
    url: String,
    daemon: Arc<Scripted>,
    worker_app: Arc<Shop>,
    client: async_nats::Client,
    /// The keys of the runs and their records, and the runners' door once the daemon is up.
    keys: Arc<RunDoorKeys>,
    serving: Option<RunnersDoor>,
    receiving: Option<(
        angzarr_embedded::angzarr_bus::StopHandle,
        tokio::task::JoinHandle<()>,
    )>,
    children: Vec<Child>,
}

impl World {
    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }
    fn test_home(&self) -> PathBuf {
        self.dir.path().join("test-home")
    }
    fn agent(&self) -> AgentHandle {
        AgentHandle::new(&self.test_home(), WORKER)
    }

    async fn start(name: &str) -> World {
        let mut world = World::start_away(name).await;
        world.serve().await;
        world
    }

    /// The daemon's side up: the worker listens, the scripted daemon answers, and it says so.
    async fn serve(&mut self) {
        self.listen().await;
        let door = runner_door::open(
            self.keys.keys(),
            self.daemon.clone(),
            std::time::SystemTime::now(),
            |door| door,
        )
        .await
        .expect("the daemon serves");
        // The address and the certificate are written into the records of the runs, which the runners read anew at each attempt.
        self.keys
            .opened(&door.endpoint(), door.cert().clone())
            .expect("the records");
        self.serving = Some(door);
    }

    async fn listen(&mut self) {
        let (fire, stopped) = stop();
        let commands = CommandReceiver::new(self.client.clone(), Arc::clone(&self.worker_app))
            .aggregate("worker")
            .await
            .expect("the worker listens");
        self.receiving = Some((
            fire,
            tokio::spawn(commands.serve(async move { stopped.fired().await })),
        ));
    }

    /// The worker stops listening: what a runner sends it finds nobody, as when the daemon is away.
    async fn pause_worker(&mut self) {
        if let Some((fire, receiving)) = self.receiving.take() {
            fire.fire();
            let _ = receiving.await;
        }
    }

    /// The worker listens again and the daemon says so.
    async fn resume_worker(&mut self) {
        self.listen().await;
    }

    /// A world whose daemon is not up: nothing answers the runner's request, nobody listens for its facts.
    async fn start_away(name: &str) -> World {
        let dir = TestDir::new(name);
        let dir_path = dir.path().to_path_buf();
        let data = dir.path().join("data");
        let keys = Arc::new(KeyFile::new(fs(), &data.join("bus").join("key")));
        let bus = Bus::new(
            fs(),
            &nats_server(),
            &data.join("bus"),
            keys.clone(),
            Pings::default(),
            Expected::pinned(),
        );
        let key = keys.shared().expect("the key");
        let (nats, url) = started_bus(&bus, &key).await;
        let client = client_options(&key).connect(&url).await.expect("a client");
        // The worker: the real aggregate, in a store of this test's, serving the facts that runners send.
        let store = Arc::new(SqliteStore::over(
            connect::to_write(&dir.path().join("worker.db"), &connect::Settings::default())
                .await
                .expect("the worker's store"),
        ));
        let mut registry = Registry::new();
        worker::register_worker(&mut registry, DefaultWorker::default).expect("the worker");
        registry
            .remote(
                "run",
                Remote::new(CommandSender::new(
                    client.clone(),
                    Arc::new(TokioTime::new()),
                ))
                .limit(WITHIN),
            )
            .expect("the run is remote");
        let worker_app = Arc::new(
            App::builder(store, registry, TokioTime::new())
                .spawn_on(Arc::new(TokioSpawn::current()))
                .start()
                .await
                .expect("the worker's app"),
        );
        let work = dir.path().join("work");
        fs().create_dir_all(&work, os::Mode::from_bits(0o700))
            .expect("a folder");
        let daemon = Arc::new(Scripted {
            program: stand_in_exe(),
            folder: work,
            texts: Mutex::new(Vec::new()),
            asked: Mutex::new(Vec::new()),
            resume: Mutex::new((String::new(), false)),
        });
        World {
            dir,
            nats,
            key,
            url,
            daemon,
            worker_app,
            client,
            keys: Arc::new(RunDoorKeys::new(
                fs(),
                worker_host::Places::at(dir_path.join("data"))
                    .expect("the data directory")
                    .runner_doors_dir(),
                Arc::new(|| {
                    use std::sync::atomic::{AtomicU32, Ordering};
                    static KEYS: AtomicU32 = AtomicU32::new(1);
                    let mut key = [7u8; 32];
                    key[..4].copy_from_slice(&KEYS.fetch_add(1, Ordering::SeqCst).to_be_bytes());
                    key[4..8].copy_from_slice(&std::process::id().to_be_bytes());
                    Ok(key)
                }),
                std::process::id(),
            )),
            serving: None,
            receiving: None,
            children: Vec::new(),
        }
    }

    fn texts(&self, run: &str, texts: &[(&str, &str)]) {
        self.daemon.texts.lock().unwrap().push((
            run.to_owned(),
            texts
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect(),
        ));
    }

    /// The runner of `run`, a process, its output where the test can read it.
    fn runner(&mut self, run: &str) -> usize {
        // The key of the run, as the daemon makes it when the run is wished (the first run's was made when the worker was opened).
        self.keys.ensure_key(WORKER, run).expect("the run's key");
        let log = self.dir.path().join(format!("{run}.log"));
        let out = fs()
            .open(&log, file_system::Open::Append(os::Mode::FILE))
            .expect("a log");
        let child = Command::new(PROGRAM)
            .args(["runner", WORKER, run])
            .arg("--data")
            .arg(self.data())
            // Nothing of the machine's: not the installed ctxloom that a hook would find on the path, not a login.
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(TEST_HOME_VARIABLE, self.test_home())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(out)
            .spawn()
            .expect("the runner starts");
        self.children.push(child);
        self.children.len() - 1
    }

    fn log(&self, run: &str) -> String {
        fs().read_to_string(&self.dir.path().join(format!("{run}.log")))
            .unwrap_or_default()
    }

    /// The texts of the turns that the worker was told were done, in order: what its orchestrator is given.
    async fn worker_answers(&self) -> Vec<String> {
        let cover = Cover {
            aggregate: "worker".to_owned(),
            root: Some(ids::worker_root(&WorkerName::from(WORKER))),
            edition: None,
        };
        let pages = self.worker_app.events(&cover).await.unwrap_or_default();
        pages
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| worker::domain::WorkerEvent::from_any(any).ok())
            .filter_map(|event| match event {
                worker::domain::WorkerEvent::TurnDone(done) => Some(done.text),
                _ => None,
            })
            .collect()
    }

    /// The names of the events of one stream of the worker's store, in order.
    async fn worker_events(&self) -> Vec<String> {
        let cover = Cover {
            aggregate: "worker".to_owned(),
            root: Some(ids::worker_root(&WorkerName::from(WORKER))),
            edition: None,
        };
        let pages = self.worker_app.events(&cover).await.unwrap_or_default();
        pages
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .map(|any| {
                let full = angzarr_embedded::type_name(&any.type_url);
                full.rsplit('.').next().unwrap_or(full).to_string()
            })
            .collect()
    }

    /// The worker, opened as a child of its orchestrator with the task `t1` and its first run, as the daemon does it.
    async fn open_worker(&self, run: &str) {
        use angzarr_embedded::markup::AggregateRoot as _;
        use words::domain::{Loadout, Text, Way};
        use worker::domain::{
            Kind, Made, Times, WorkerClient, WorkerRoot, Worktree, WorktreeRecord,
        };
        let secs = angzarr_embedded::SignedDuration::from_secs;
        let sent = WorkerClient::new(Arc::clone(&self.worker_app))
            .open_worker(WorkerRoot::of(ids::worker_root(&WorkerName::from(WORKER))))
            .name(WORKER)
            .kind(Kind::Child)
            .orchestrator(BOSS)
            .loadout(Loadout {
                role: "worker".into(),
                program: "claude".into(),
                place: "host".into(),
                prompts_on: true,
                ways: vec![Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt],
                fragments: Vec::new(),
                library_folder: String::new(),
                library_home: String::new(),
                items: Vec::new(),
                ..Loadout::default()
            })
            .task(Text {
                id: "t1".into(),
                text: "hello".into(),
                way: Way::Wake,
                from: BOSS.into(),
                retry: false,
            })
            .title("a task")
            .worktree(Worktree {
                record: WorktreeRecord::Made(Made {
                    folder: "/work".into(),
                    branch: "worker/x".into(),
                    first_commit: "abc".into(),
                    left_out: vec![],
                }),
            })
            .role_found(true)
            .prompts_off_allowed(false)
            .times(Times {
                first_wait: secs(5),
                longest_wait: secs(60),
                give_up_after: secs(3600),
            })
            .send(ids::command_id(&RunId::from(run), "open"), WITHIN)
            .await
            .expect("the worker opens");
        assert!(sent.accepted().is_some(), "the worker refused to open");
        // The key of the run, as the daemon makes it when the run is wished.
        self.keys.ensure_key(WORKER, run).expect("the run's key");
    }

    fn moments(&self) -> TestMoments {
        TestMoments::open(&self.test_home()).expect("the moments of the test home")
    }

    /// What the daemon says to a runner's run: the stop.
    ///
    /// A runner that does not serve yet is "no responders", at once, and its caller sends again under the same id: this is what the
    /// daemon does (where it sets the command aside and puts it back when the runner is there). The test sends again as soon as the
    /// runner's own answer says it is not there, and never for a time; any other refusal is a failure.
    async fn stop_run(&self, run: &str) {
        for _ in 0..100_000 {
            let sent = RunClient::new(Arc::clone(&self.worker_app))
                .stop_run(ids::run_root(&RunId::from(run)))
                .send(ids::command_id(&RunId::from(run), "stop"), WITHIN)
                .await;
            match sent {
                Ok(_) => return,
                Err(e) if e.to_string().contains("HANDLER_UNAVAILABLE") => {
                    tokio::task::yield_now().await;
                }
                Err(e) => panic!("the stop is not sent: {e}"),
            }
        }
        panic!("the runner of {run} never served");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = self.nats.kill();
        let _ = self.nats.wait();
        let _ = &self.key;
        let _ = &self.url;
    }
}

impl World {
    async fn end(mut self) {
        self.pause_worker().await;
        if let Some(serving) = self.serving.take() {
            let _ = serving.stop_within(Duration::from_secs(1)).await;
        }
        self.worker_app.shutdown(WITHIN).await;
    }
}

/// The run's whole life, with a real bus and a real agent: the agent is asked for, started, given the text of the order, its
/// turn is reported to the worker, a stop from the daemon ends it, and the process ends with every report told.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_starts_feeds_and_reports_its_run_and_ends_when_stopped() {
    let mut world = World::start("runner-e2e").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    let runner = world.runner("brisk-copper-moth.1");
    // The agent says what it was given: the text of the order, in a turn.
    let events = world.agent().wait("the text of the order", |events| {
        events.iter().any(|e| e["ev"] == "turn-ended")
    });
    let alive = world.children[runner].try_wait();
    // What the agent recorded is not printed: its first line holds its whole environment.
    assert!(
        events.is_ok(),
        "{:?}\nrunner: {alive:?}\n{}",
        events.err(),
        world.log("brisk-copper-moth.1")
    );
    // The agent's tools and hooks call this very program, not a `ctxloom` that the PATH may or may not have.
    let home = world.data().join("workers/brisk-copper-moth/home");
    let program = env!("CARGO_BIN_EXE_ctxloom-next");
    for (file, at) in [
        ("ctxloom-mcp.json", "command"),
        ("ctxloom-hooks.json", "command"),
    ] {
        let text = std::fs::read_to_string(home.join(file)).expect("the agent's configuration");
        let found: serde_json::Value = serde_json::from_str(&text).expect("json");
        let commands = text.matches(&format!("\"{at}\": \"{program}\"")).count();
        assert!(commands > 0, "{file} does not call {program}: {found}");
        assert!(
            !text.contains("\"command\": \"ctxloom\""),
            "{file} calls a bare ctxloom"
        );
    }
    world.stop_run("brisk-copper-moth.1").await;
    let status = tokio::task::spawn_blocking(move || {
        let child = &mut world.children[runner];
        let status = child.wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    let (world, status) = status;
    assert!(status.success(), "{}", world.log("brisk-copper-moth.1"));
    // The files that can hold what a server's or a hook's entry holds of secrets are gone with the run.
    for file in ["ctxloom-mcp.json", "ctxloom-hooks.json"] {
        assert!(
            !home.join(file).exists(),
            "{file} is still in the worker's home after its run ended"
        );
    }
    let told = world.worker_events().await;
    assert!(told.contains(&"RunnerConnected".to_owned()), "{told:?}");
    assert!(told.contains(&"AgentStarted".to_owned()), "{told:?}");
    assert!(told.contains(&"HandedOver".to_owned()), "{told:?}");
    assert!(told.contains(&"RunEnded".to_owned()), "{told:?}");
    world.end().await;
}

/// The key of a run's talk to its daemon is in a file for its owner alone, and nowhere that its agent or a reader of the process list
/// or the log can find it: not in the runner's arguments, its environment or its log, and not in what its agent was given (its
/// environment, the files of its home).
#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_a_run_is_in_no_argument_no_environment_no_log_and_nothing_its_agent_was_given()
{
    let mut world = World::start("runner-key-hidden").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    let runner = world.runner("brisk-copper-moth.1");
    let events = world
        .agent()
        .wait("the text of the order", |events| {
            events.iter().any(|e| e["ev"] == "turn-ended")
        })
        .expect("the agent worked");
    let record = fs()
        .read(&world.data().join("daemon/runners/brisk-copper-moth.1.door"))
        .expect("the run's record");
    let key = runner_wire::DoorRecord::decode(&record)
        .expect("a record")
        .key
        .to_text()
        .to_string();
    // The search finds it where it is: in the record, and in the process list as a name of another kind would be.
    assert!(String::from_utf8_lossy(&record).contains(&key));
    let pid = world.children[runner].id();
    for what in ["cmdline", "environ"] {
        let bytes = std::fs::read(format!("/proc/{pid}/{what}")).unwrap_or_default();
        assert!(
            !String::from_utf8_lossy(&bytes).contains(&key),
            "the key is in the runner's {what}"
        );
    }
    assert!(
        !world.log("brisk-copper-moth.1").contains(&key),
        "the key is in the runner's log"
    );
    // What the agent was given: its environment and what it recorded of it, and the files of its home.
    assert!(
        !serde_json::to_string(&events).unwrap().contains(&key),
        "the key is in what the agent recorded of what it was given"
    );
    let home = world.data().join("workers/brisk-copper-moth/home");
    for entry in std::fs::read_dir(&home)
        .expect("the agent's home")
        .flatten()
    {
        if entry.path().is_file() {
            let text = std::fs::read(entry.path()).unwrap_or_default();
            assert!(
                !String::from_utf8_lossy(&text).contains(&key),
                "the key is in {}",
                entry.path().display()
            );
        }
    }
    // The file that holds it is for its owner alone.
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(world.data().join("daemon/runners/brisk-copper-moth.1.door"))
            .expect("the record")
            .permissions(),
    ) & 0o777;
    assert_eq!(mode, 0o600);
    world.stop_run("brisk-copper-moth.1").await;
    let (world, _) = tokio::task::spawn_blocking(move || {
        let child = &mut world.children[runner];
        let status = child.wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    world.end().await;
}

/// The events of a run's own store, in order, read by the test from the file once nobody writes it.
async fn old_run_events(world: &World, run: &str) -> Vec<String> {
    old_run(world, run)
        .await
        .iter()
        .map(|event| {
            let full = format!("{event:?}");
            full.split('(').next().unwrap_or(&full).to_string()
        })
        .collect()
}

/// The events of a run's own store, decoded.
async fn old_run(world: &World, run: &str) -> Vec<run::domain::RunEvent> {
    let file = world
        .data()
        .join("workers")
        .join(WORKER)
        .join("runs")
        .join(format!("{run}.db"));
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&file, &connect::Settings::default())
            .await
            .expect("the old store"),
    ));
    let mut registry = Registry::new();
    run::register_run(&mut registry, run::default_run::DefaultRun::default).expect("the run");
    let app = App::builder(store, registry, TokioTime::new())
        .spawn_on(Arc::new(TokioSpawn::current()))
        .start()
        .await
        .expect("the old app");
    let cover = Cover {
        aggregate: "run".to_owned(),
        root: Some(ids::run_uuid(&RunId::from(run))),
        edition: None,
    };
    let pages = app.events(&cover).await.unwrap_or_default();
    let events = pages
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| run::domain::RunEvent::from_any(any).ok())
        .collect();
    app.shutdown(WITHIN).await;
    events
}

/// A runner killed at `moment`, and the runner after it: what the first left, and what the second found and did.
struct Killed {
    /// The events of the first run's store after its kill, before the next runner opened it.
    first_run: Vec<String>,
    /// What the agent of the first run was given, by the stand-in's record.
    received_by_first: usize,
    /// The first run's store once the next runner has been through it.
    first_run_after: Vec<String>,
    /// What the worker was told in all.
    worker: Vec<String>,
}

async fn killed_at(moment: &str, name: &str) -> Killed {
    use std::os::unix::process::ExitStatusExt as _;
    let mut world = World::start(name).await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.texts("brisk-copper-moth.2", &[]);
    world.open_worker("brisk-copper-moth.1").await;
    world.moments().kill(moment).expect("a kill is set");
    let first = world.runner("brisk-copper-moth.1");
    let status = tokio::task::spawn_blocking(move || {
        let status = world.children[first]
            .wait()
            .expect("the first runner is over");
        (world, status)
    })
    .await
    .expect("joined");
    let (mut world, status) = status;
    assert_eq!(
        status.signal(),
        Some(9),
        "killed at {moment}: {}",
        world.log("brisk-copper-moth.1")
    );
    let first_run = old_run_events(&world, "brisk-copper-moth.1").await;
    let received_by_first = world.agent().events_of("received").len();
    // The next run: it ends what the first left, records the end of the first run, and tells the worker.
    let second = world.runner("brisk-copper-moth.2");
    world.stop_run("brisk-copper-moth.2").await;
    let (world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[second]
            .wait()
            .expect("the second runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.2"));
    let first_run_after = old_run_events(&world, "brisk-copper-moth.1").await;
    // The second runner ended only when every report was through: the worker has been told all of them.
    let worker = world.worker_events().await;
    let killed = Killed {
        first_run,
        received_by_first,
        first_run_after,
        worker,
    };
    world.end().await;
    killed
}

/// Killed before the agent was launched: the run was begun and nothing was given; the next runner records the first run as lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_killed_before_it_launched_its_agent_leaves_a_begun_run_that_the_next_records_as_lost(
) {
    let found = killed_at("start-before-launch", "moment-start").await;
    assert_eq!(found.first_run, ["RunBegun"]);
    assert_eq!(found.received_by_first, 0);
    assert_eq!(
        found.first_run_after.last().map(String::as_str),
        Some("RunOver")
    );
    assert!(
        found.worker.contains(&"RunEnded".to_owned()),
        "{:?}",
        found.worker
    );
}

/// Killed after the hand-over was recorded and before anything was written to the agent: the record says handed over, the agent
/// was given nothing, and the next runner's report of the first run's end lets the worker give the message again.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_killed_before_the_write_has_the_hand_over_on_record_and_the_agent_given_nothing()
{
    let found = killed_at("hand-over-before-write", "moment-before").await;
    assert!(
        found.first_run.contains(&"MessageHandedOver".to_owned()),
        "{:?}",
        found.first_run
    );
    assert_eq!(found.received_by_first, 0);
    assert_eq!(
        found.first_run_after.last().map(String::as_str),
        Some("RunOver")
    );
    assert!(
        found.worker.contains(&"HandedOver".to_owned()),
        "{:?}",
        found.worker
    );
    assert!(
        found.worker.contains(&"RunEnded".to_owned()),
        "{:?}",
        found.worker
    );
}

/// Killed after the write and before the answer: the agent has the message, the record says handed over and holds no turn, and
/// the end is the next runner's, as a loss.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_killed_after_the_write_has_the_hand_over_on_record_and_the_agent_given_the_text()
{
    let found = killed_at("hand-over-after-write", "moment-after").await;
    assert!(
        found.first_run.contains(&"MessageHandedOver".to_owned()),
        "{:?}",
        found.first_run
    );
    assert_eq!(found.received_by_first, 1);
    assert_eq!(
        found.first_run_after.last().map(String::as_str),
        Some("RunOver")
    );
    assert!(
        found.worker.contains(&"RunEnded".to_owned()),
        "{:?}",
        found.worker
    );
}

/// A runner started before its daemon is up asks again and goes on when the daemon serves: it is not given up, and nothing is lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_whose_daemon_is_away_goes_on_when_the_daemon_serves() {
    let mut world = World::start_away("daemon-away-at-start").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    let runner = world.runner("brisk-copper-moth.1");
    world.serve().await;
    let started = world.agent().wait("the text of the order", |events| {
        events.iter().any(|e| e["ev"] == "turn-ended")
    });
    assert!(
        started.is_ok(),
        "{:?}\n{}",
        started.err(),
        world.log("brisk-copper-moth.1")
    );
    world.stop_run("brisk-copper-moth.1").await;
    let (world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[runner].wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.1"));
    assert!(world.worker_events().await.contains(&"RunEnded".to_owned()));
    world.end().await;
}

/// The daemon is away while a message is handed over and its turn ends: the agent goes on, what is to be told is kept and sent
/// when the daemon is back, in order and once.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_runner_could_not_tell_its_worker_is_kept_and_sent_in_order_and_once_when_the_daemon_is_back(
) {
    use angzarr_embedded::markup::AggregateRoot as _;
    use worker::domain::{Caller, Origin, Times, WorkerClient, WorkerRoot};
    let mut world = World::start("daemon-away-mid-run").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    // The worker knows the second message before its run is told of it.
    let secs = angzarr_embedded::SignedDuration::from_secs;
    WorkerClient::new(Arc::clone(&world.worker_app))
        .send_to_worker(WorkerRoot::of(ids::worker_root(&WorkerName::from(WORKER))))
        .text(words::domain::Text {
            id: "m2".into(),
            text: "again".into(),
            way: words::domain::Way::Wake,
            from: "alice".into(),
            retry: false,
        })
        .caller(Caller {
            origin: Origin::Person,
            worker: String::new(),
        })
        .times(Times {
            first_wait: secs(5),
            longest_wait: secs(60),
            give_up_after: secs(3600),
        })
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "send-m2"),
            WITHIN,
        )
        .await
        .expect("the worker takes the message");
    let runner = world.runner("brisk-copper-moth.1");
    // The first turn is reported while the worker is there.
    let first = world.agent().wait("the first turn", |events| {
        events.iter().any(|e| e["ev"] == "turn-ended")
    });
    assert!(first.is_ok(), "{:?}", first.err());
    world.pause_worker().await;
    RunClient::new(Arc::clone(&world.worker_app))
        .post_message(ids::run_root(&RunId::from("brisk-copper-moth.1")))
        .text(words::domain::Text {
            id: "m2".into(),
            text: "again".into(),
            way: words::domain::Way::Wake,
            from: "alice".into(),
            retry: false,
        })
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "post-m2"),
            WITHIN,
        )
        .await
        .expect("the run takes the message");
    let second = world.agent().wait("the second turn", |events| {
        events.iter().filter(|e| e["ev"] == "turn-ended").count() >= 2
    });
    assert!(second.is_ok(), "{:?}", second.err());
    world.resume_worker().await;
    world.stop_run("brisk-copper-moth.1").await;
    let (world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[runner].wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.1"));
    let told = world.worker_events().await;
    let count = |name: &str| told.iter().filter(|e| *e == name).count();
    assert_eq!(count("HandedOver"), 2, "{told:?}");
    assert_eq!(count("TurnDone"), 2, "{told:?}");
    assert_eq!(count("RunEnded"), 1, "{told:?}");
    let last = |name: &str| told.iter().rposition(|e| e == name).expect("told");
    assert!(last("HandedOver") < last("TurnDone"), "in order: {told:?}");
    assert!(last("TurnDone") < last("RunEnded"), "in order: {told:?}");
    world.end().await;
}

/// The same, and then nothing more happens on the run's stream: the report that waited behind the one that was held is told when the
/// daemon is back, by angzarr's own sending again, with no event of the stream to bring it and no notice acted on.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_that_waited_behind_a_held_report_is_told_when_the_daemon_is_back_and_the_run_stays_quiet(
) {
    use angzarr_embedded::markup::AggregateRoot as _;
    use worker::domain::{Caller, Origin, Times, WorkerClient, WorkerRoot};
    let mut world = World::start("daemon-away-quiet").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    // The worker knows the second message before its run is told of it.
    let secs = angzarr_embedded::SignedDuration::from_secs;
    WorkerClient::new(Arc::clone(&world.worker_app))
        .send_to_worker(WorkerRoot::of(ids::worker_root(&WorkerName::from(WORKER))))
        .text(words::domain::Text {
            id: "m2".into(),
            text: "again".into(),
            way: words::domain::Way::Wake,
            from: "alice".into(),
            retry: false,
        })
        .caller(Caller {
            origin: Origin::Person,
            worker: String::new(),
        })
        .times(Times {
            first_wait: secs(5),
            longest_wait: secs(60),
            give_up_after: secs(3600),
        })
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "send-m2"),
            WITHIN,
        )
        .await
        .expect("the worker takes the message");
    let runner = world.runner("brisk-copper-moth.1");
    let first = world.agent().wait("the first turn", |events| {
        events.iter().any(|e| e["ev"] == "turn-ended")
    });
    assert!(first.is_ok(), "{:?}", first.err());
    world.pause_worker().await;
    RunClient::new(Arc::clone(&world.worker_app))
        .post_message(ids::run_root(&RunId::from("brisk-copper-moth.1")))
        .text(words::domain::Text {
            id: "m2".into(),
            text: "again".into(),
            way: words::domain::Way::Wake,
            from: "alice".into(),
            retry: false,
        })
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "post-m2"),
            WITHIN,
        )
        .await
        .expect("the run takes the message");
    let second = world.agent().wait("the second turn", |events| {
        events.iter().filter(|e| e["ev"] == "turn-ended").count() >= 2
    });
    assert!(second.is_ok(), "{:?}", second.err());
    world.resume_worker().await;
    // Nothing else is done to the run: angzarr sends the held report and the one behind it by itself (its pauses are timed on the
    // real clock, which a test cannot move).
    let told = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let told = world.worker_events().await;
            let count = |name: &str| told.iter().filter(|e| *e == name).count();
            if count("HandedOver") == 2 && count("TurnDone") == 2 {
                return told;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let seen = world.worker_events().await;
    world.stop_run("brisk-copper-moth.1").await;
    let (world, _) = tokio::task::spawn_blocking(move || {
        let status = world.children[runner].wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(
        told.is_ok(),
        "{seen:?}\n{:?}\n{}",
        world.worker_events().await,
        world.log("brisk-copper-moth.1")
    );
    world.end().await;
}

/// What the runner's log says when the daemon is away: the report that cannot be told waits (held, sent again by angzarr with growing
/// pauses; no dead letter), and when its few quick tries are spent the log has one line that names the handler, the stream and the
/// code, and nothing of the message (here a text that begins `test-`).
#[tokio::test(flavor = "multi_thread")]
async fn a_report_that_waits_for_a_daemon_that_is_away_is_a_line_of_the_runners_log_without_the_message(
) {
    use angzarr_embedded::markup::AggregateRoot as _;
    use worker::domain::{Caller, Origin, Times, WorkerClient, WorkerRoot};
    let mut world = World::start("daemon-away-alert").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    let secs = angzarr_embedded::SignedDuration::from_secs;
    let text = || words::domain::Text {
        id: "m2".into(),
        text: "test-prompt-text-of-the-second-message".into(),
        way: words::domain::Way::Wake,
        from: "alice".into(),
        retry: false,
    };
    WorkerClient::new(Arc::clone(&world.worker_app))
        .send_to_worker(WorkerRoot::of(ids::worker_root(&WorkerName::from(WORKER))))
        .text(text())
        .caller(Caller {
            origin: Origin::Person,
            worker: String::new(),
        })
        .times(Times {
            first_wait: secs(5),
            longest_wait: secs(60),
            give_up_after: secs(3600),
        })
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "send-m2"),
            WITHIN,
        )
        .await
        .expect("the worker takes the message");
    let runner = world.runner("brisk-copper-moth.1");
    let first = world.agent().wait("the first turn", |events| {
        events.iter().any(|e| e["ev"] == "turn-ended")
    });
    assert!(first.is_ok(), "{:?}", first.err());
    world.pause_worker().await;
    RunClient::new(Arc::clone(&world.worker_app))
        .post_message(ids::run_root(&RunId::from("brisk-copper-moth.1")))
        .text(text())
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "post-m2"),
            WITHIN,
        )
        .await
        .expect("the run takes the message");
    // The daemon stays away until the runner's log has the line: a wait on a file that the runner writes, bounded by a backstop.
    let lined = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let log = world.log("brisk-copper-moth.1");
            if log.contains("holds an event") {
                return log;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    world.resume_worker().await;
    world.stop_run("brisk-copper-moth.1").await;
    let (world, _) = tokio::task::spawn_blocking(move || {
        let status = world.children[runner].wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    let log = lined.unwrap_or_else(|_| {
        panic!(
            "no line of the alert:\n{}",
            world.log("brisk-copper-moth.1")
        )
    });
    let line = log
        .lines()
        .find(|l| l.contains("holds an event"))
        .expect("the line");
    assert!(
        line.contains("policy-to-worker")
            && line.contains("run/")
            && line.contains("ANGZARR_REASON_"),
        "{line}"
    );
    assert!(
        !world.log("brisk-copper-moth.1").contains("test-"),
        "nothing of the message is in the log:\n{}",
        world.log("brisk-copper-moth.1")
    );
    world.end().await;
}

/// The daemon is away while the runner's reports are held, and comes back: the facts reach it by angzarr's own sending again, with no
/// put-back and no call of the runner's.
#[tokio::test(flavor = "multi_thread")]
async fn the_facts_of_a_runner_reach_a_daemon_that_comes_back() {
    use angzarr_embedded::markup::AggregateRoot as _;
    use worker::domain::{Caller, Origin, Times, WorkerClient, WorkerRoot};
    let mut world = World::start("daemon-back-promptly").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    let secs = angzarr_embedded::SignedDuration::from_secs;
    let text = || words::domain::Text {
        id: "m2".into(),
        text: "again".into(),
        way: words::domain::Way::Wake,
        from: "alice".into(),
        retry: false,
    };
    WorkerClient::new(Arc::clone(&world.worker_app))
        .send_to_worker(WorkerRoot::of(ids::worker_root(&WorkerName::from(WORKER))))
        .text(text())
        .caller(Caller {
            origin: Origin::Person,
            worker: String::new(),
        })
        .times(Times {
            first_wait: secs(5),
            longest_wait: secs(60),
            give_up_after: secs(3600),
        })
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "send-m2"),
            WITHIN,
        )
        .await
        .expect("the worker takes the message");
    let runner = world.runner("brisk-copper-moth.1");
    let first = world.agent().wait("the first turn", |events| {
        events.iter().any(|e| e["ev"] == "turn-ended")
    });
    assert!(first.is_ok(), "{:?}", first.err());
    world.pause_worker().await;
    RunClient::new(Arc::clone(&world.worker_app))
        .post_message(ids::run_root(&RunId::from("brisk-copper-moth.1")))
        .text(text())
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "post-m2"),
            WITHIN,
        )
        .await
        .expect("the run takes the message");
    // The runner's reports are held (its log says so once). Its pauses are angzarr's own, timed on the real clock, which a test cannot move.
    let held = tokio::time::timeout(Duration::from_secs(60), async {
        while !world.log("brisk-copper-moth.1").contains("holds an event") {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(held.is_ok(), "{}", world.log("brisk-copper-moth.1"));
    world.resume_worker().await;
    let told = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let told = world.worker_events().await;
            if told.iter().filter(|e| *e == "TurnDone").count() >= 2 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    world.stop_run("brisk-copper-moth.1").await;
    let (world, _) = tokio::task::spawn_blocking(move || {
        let status = world.children[runner].wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(
        told.is_ok(),
        "the facts were not sent again by themselves:\n{}",
        world.log("brisk-copper-moth.1")
    );
    world.end().await;
}

// ---- RUN-FEED-001: what the agent's conversation says it took ----

/// claude's name for the folder of a working directory.
fn folder_of(cwd: &Path) -> String {
    cwd.display()
        .to_string()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The conversation `OLD` of the worker, as the stand-in agent writes it: one line for each of `lines`.
fn conversation(world: &World, lines: &[serde_json::Value]) {
    let file = world
        .data()
        .join("workers")
        .join(WORKER)
        .join("home/projects")
        .join(folder_of(&world.daemon.folder))
        .join("OLD.jsonl");
    let mut text = String::new();
    for line in lines {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    let dir = file.parent().expect("a folder");
    fs().create_dir_all(dir, os::Mode::from_bits(0o700))
        .expect("the folder of the conversation");
    fs().write_atomic(
        &file,
        text.as_bytes(),
        file_system::Perms::Exact(os::Mode::FILE),
    )
    .expect("the conversation");
}

fn took(id: &str, text: &str) -> serde_json::Value {
    let uuid = worker_runner::program_id(
        &WorkerName::from(WORKER),
        &worker_ports::MessageId::from(id),
    );
    json!({"type":"user","uuid":uuid,"message":{"role":"user","content":text}})
}

fn ended() -> serde_json::Value {
    json!({"type":"assistant","message":{"role":"assistant","stop_reason":"end_turn",
        "content":[{"type":"text","text":"the docs are done"}]}})
}

/// What a run that was given the message `t1` as one given before, in the conversation `OLD`, did and what it told its worker.
struct Taking {
    received: Vec<serde_json::Value>,
    continued: Vec<serde_json::Value>,
    start: serde_json::Value,
    run: Vec<String>,
    /// The ids of the texts of the run's first event (an old retry mark in the order is read and changes nothing), and the ids taken.
    begun: Vec<String>,
    taken: Vec<String>,
    worker: Vec<String>,
    answers: Vec<String>,
}

async fn taking(name: &str, lines: Option<&[serde_json::Value]>, over_goes_on: bool) -> Taking {
    taking_marked(name, lines, over_goes_on, true).await
}

/// [`taking`], the texts of the order carrying an old retry mark or not.
async fn taking_marked(
    name: &str,
    lines: Option<&[serde_json::Value]>,
    over_goes_on: bool,
    retry: bool,
) -> Taking {
    let mut world = World::start(name).await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    *world.daemon.resume.lock().unwrap() = ("OLD".to_owned(), retry);
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    if let Some(lines) = lines {
        conversation(&world, lines);
    }
    let runner = world.runner("brisk-copper-moth.1");
    // What the run does is told by its agent: the turn that it goes on with, or the message it is given, ends.
    let events = world.agent().wait("a turn ends", |events| {
        events.iter().any(|e| e["ev"] == "turn-ended")
            || (!over_goes_on && events.iter().any(|e| e["ev"] == "start"))
    });
    assert!(
        events.is_ok(),
        "{:?}\nthe agent's events: {:?}\nrunner: {}",
        events.err(),
        world
            .agent()
            .events()
            .iter()
            .map(|e| e["ev"].to_string())
            .collect::<Vec<_>>(),
        world.log("brisk-copper-moth.1")
    );
    world.stop_run("brisk-copper-moth.1").await;
    let (world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[runner].wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.1"));
    let (begun, taken) = match old_run(&world, "brisk-copper-moth.1").await.first() {
        Some(run::domain::RunEvent::RunBegun(begun)) => (
            begun.texts.iter().map(|t| t.id.clone()).collect(),
            begun.taken.clone(),
        ),
        other => panic!("the run did not begin: {other:?}"),
    };
    let found = Taking {
        received: world.agent().events_of("received"),
        continued: world.agent().events_of("turn-continued"),
        start: world.agent().events_of("start").remove(0),
        run: old_run_events(&world, "brisk-copper-moth.1").await,
        begun,
        taken,
        worker: world.worker_events().await,
        answers: world.worker_answers().await,
    };
    world.end().await;
    found
}

const GO_ON: &str = "CLAUDE_CODE_RESUME_INTERRUPTED_TURN";

/// The conversation holds the message and the turn was cut: the agent is launched to go on with it, is given nothing, answers
/// it, and the worker is told that the message was handed over and then answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_holds_in_a_cut_turn_is_gone_on_with_and_not_given_again() {
    let found = taking("feed-held-cut", Some(&[took("t1", "hello")]), true).await;
    assert!(found.received.is_empty(), "{:?}", found.received);
    assert_eq!(found.continued.len(), 1);
    assert_eq!(found.continued[0]["texts"], json!(["hello"]));
    assert_eq!(found.start["env"][GO_ON], "1");
    assert!(
        found.start["args"].to_string().contains("OLD"),
        "{}",
        found.start["args"]
    );
    assert_eq!(found.run.first().map(String::as_str), Some("RunBegun"));
    assert!(
        found.run.contains(&"TurnEnded".to_owned()),
        "{:?}",
        found.run
    );
    assert!(
        !found.run.contains(&"MessageHandedOver".to_owned()),
        "{:?}",
        found.run
    );
    assert_eq!(
        found.taken,
        ["t1"],
        "recorded in the run's first event, before anything was given"
    );
    assert_eq!(found.begun, ["t1"]);
    assert!(
        found.worker.contains(&"HandedOver".to_owned()),
        "{:?}",
        found.worker
    );
    assert!(
        found.worker.contains(&"TurnDone".to_owned()),
        "{:?}",
        found.worker
    );
    assert_eq!(
        found.answers,
        ["re: hello"],
        "the orchestrator is told the answer once"
    );
}

/// The conversation shows the turn over: the message is answered at the begin, the agent is not asked to go on with anything.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_holds_in_a_turn_that_is_over_is_answered_and_not_given_again(
) {
    let found = taking(
        "feed-held-over",
        Some(&[took("t1", "hello"), ended()]),
        false,
    )
    .await;
    assert!(found.received.is_empty(), "{:?}", found.received);
    assert!(found.continued.is_empty());
    assert!(
        found.start["env"].get(GO_ON).is_none(),
        "{}",
        found.start["env"]
    );
    assert!(
        found.worker.contains(&"HandedOver".to_owned()),
        "{:?}",
        found.worker
    );
    assert!(
        found.worker.contains(&"TurnDone".to_owned()),
        "{:?}",
        found.worker
    );
    assert_eq!(
        found.answers,
        ["the docs are done"],
        "what the child answered just before the crash is what the worker is told, once"
    );
}

/// A child that begins with nothing to hand over has nothing written to its agent, which says nothing then (Claude's stream is silent
/// until it is written to): it is told as started and so shown, it takes the next message, and a stop ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_with_nothing_to_hand_over_is_started_takes_the_next_message_and_stops() {
    let mut world = World::start("feed-nothing-to-hand").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    *world.daemon.resume.lock().unwrap() = ("OLD".to_owned(), false);
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    conversation(&world, &[took("t1", "hello"), ended()]);
    let runner = world.runner("brisk-copper-moth.1");
    let up = world.agent().wait("the agent runs", |events| {
        events.iter().any(|e| e["ev"] == "start")
    });
    assert!(up.is_ok(), "{:?}", up.err());
    // Started, though it has said nothing: the worker is told, and the agent was written nothing.
    let mut told = world.worker_events().await;
    for _ in 0..200 {
        if told.contains(&"AgentStarted".to_owned()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        told = world.worker_events().await;
    }
    assert!(told.contains(&"AgentStarted".to_owned()), "{told:?}");
    assert!(world.agent().events_of("received").is_empty());
    RunClient::new(Arc::clone(&world.worker_app))
        .post_message(ids::run_root(&RunId::from("brisk-copper-moth.1")))
        .text(words::domain::Text {
            id: "m2".into(),
            text: "again".into(),
            way: words::domain::Way::Wake,
            from: "alice".into(),
            retry: false,
        })
        .send(
            ids::command_id(&RunId::from("brisk-copper-moth.1"), "post-m2"),
            WITHIN,
        )
        .await
        .expect("the run takes the message");
    let answered = world
        .agent()
        .wait("the next message is answered", |events| {
            events.iter().any(|e| e["ev"] == "turn-ended")
        });
    assert!(answered.is_ok(), "{:?}", answered.err());
    world.stop_run("brisk-copper-moth.1").await;
    let (world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[runner].wait().expect("the runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.1"));
    world.end().await;
}

/// A conversation that shows the turn over and holds no words for it: the worker is told so, not nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_is_over_and_has_no_words_in_its_conversation_says_so() {
    let silent =
        json!({"type":"assistant","message":{"role":"assistant","stop_reason":"end_turn"}});
    let found = taking(
        "feed-held-silent",
        Some(&[took("t1", "hello"), silent]),
        false,
    )
    .await;
    assert_eq!(found.answers, [runner_app::NO_ANSWER]);
}

/// The conversation does not hold the message: the agent is given it, once, as new (no mark that it was given before), and is not
/// launched to go on with a turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_lacks_is_given_as_new() {
    let found = taking(
        "feed-lacking",
        Some(&[took("other", "earlier"), ended()]),
        true,
    )
    .await;
    assert_eq!(found.received.len(), 1, "{:?}", found.received);
    let text = found.received[0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("hello"), "{text}");
    assert!(found.taken.is_empty());
    assert_eq!(found.begun, ["t1"], "given, by its own id");
    assert!(found.continued.is_empty());
    assert!(found.start["env"].get(GO_ON).is_none());
}

/// The worker did not know that its message had been given (the daemon was away when the run told so), so the order does not mark it as
/// a retry: the conversation still shows it answered, and it is not given a second time.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_answered_is_not_given_again_though_the_worker_never_heard_it_was_given(
) {
    let found = taking_marked(
        "feed-held-unmarked",
        Some(&[took("t1", "hello"), ended()]),
        false,
        false,
    )
    .await;
    assert!(found.received.is_empty(), "{:?}", found.received);
    assert_eq!(found.answers, ["the docs are done"], "answered once");
}

/// The conversation cannot be read: "can't say is deliver", the message is given again, once, with the id it had, and no mark.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_whose_conversation_cannot_be_read_is_given_again_with_the_same_id() {
    let found = taking("feed-cannot-say", None, true).await;
    assert_eq!(found.received.len(), 1, "{:?}", found.received);
    let text = found.received[0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("hello"), "{text}");
    assert!(!text.contains("again"), "no mark and no sentence: {text}");
    assert!(found.taken.is_empty());
    assert_eq!(found.begun, ["t1"], "given again by the id it had");
    assert!(found.continued.is_empty());
}

/// A crash loop: the run goes on with the cut turn, is killed in it, and the next run asks the same conversation again. Each start
/// asks anew and comes to the same answer, so the message is never given, in any run, and each run's agent goes on with the turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_killed_in_the_turn_it_went_on_with_has_the_next_run_go_on_with_it_again_and_give_nothing(
) {
    use std::os::unix::process::ExitStatusExt as _;
    let mut world = World::start("feed-crash-loop").await;
    // The agent holds the turn it goes on with, so the run is cut again in it.
    world
        .agent()
        .configure(&json!({"held": true}))
        .expect("the stand-in's config");
    *world.daemon.resume.lock().unwrap() = ("OLD".to_owned(), true);
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.texts("brisk-copper-moth.2", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    conversation(&world, &[took("t1", "hello")]);
    let first = world.runner("brisk-copper-moth.1");
    world
        .agent()
        .wait_for("turn-continued", 1)
        .expect("the first agent goes on with the turn");
    world.children[first]
        .kill()
        .expect("the first runner is killed");
    let status = tokio::task::spawn_blocking(move || {
        let status = world.children[first]
            .wait()
            .expect("the first runner is over");
        (world, status)
    })
    .await
    .expect("joined");
    let (mut world, status) = status;
    assert_eq!(status.signal(), Some(9));
    let second = world.runner("brisk-copper-moth.2");
    world
        .agent()
        .wait_for("turn-continued", 2)
        .expect("the second agent goes on with the turn as well");
    assert!(
        world.agent().events_of("received").is_empty(),
        "nothing was given to either agent: {:?}",
        world.agent().events_of("received")
    );
    world.stop_run("brisk-copper-moth.2").await;
    let (world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[second]
            .wait()
            .expect("the second runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.2"));
    world.end().await;
}

/// What the worker's events say, decoded.
async fn worker_decoded(world: &World) -> Vec<worker::domain::WorkerEvent> {
    let cover = Cover {
        aggregate: "worker".to_owned(),
        root: Some(ids::worker_root(&WorkerName::from(WORKER))),
        edition: None,
    };
    let pages = world.worker_app.events(&cover).await.unwrap_or_default();
    pages
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| worker::domain::WorkerEvent::from_any(any).ok())
        .collect()
}

/// An agent that dies in its turn while its runner lives (SIGKILL) has not ended the turn: the run's own end says so, the worker is
/// told no turn is done, the message is given back, and the next run holds it in the conversation as taken, goes on with the turn
/// and is given nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_killed_in_its_turn_while_its_runner_lives_has_its_message_given_back_and_gone_on_with(
) {
    let mut world = World::start("feed-agent-killed").await;
    world
        .agent()
        .configure(&json!({"held": true}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_worker("brisk-copper-moth.1").await;
    let first = world.runner("brisk-copper-moth.1");
    world
        .agent()
        .wait_for("turn-begun", 1)
        .expect("the agent is in its turn");
    world
        .agent()
        .order(&json!({"op":"signal","signal":"KILL"}))
        .expect("the order");
    let (mut world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[first].wait().expect("the first runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.1"));
    // The run: no end of the turn, only the end of the run.
    let run = old_run_events(&world, "brisk-copper-moth.1").await;
    assert!(!run.contains(&"TurnEnded".to_owned()), "{run:?}");
    assert_eq!(run.last().map(String::as_str), Some("RunOver"));
    // The worker: not a turn done, and the message waits again for a run.
    let events = worker_decoded(&world).await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, worker::domain::WorkerEvent::TurnDone(_))),
        "nothing was answered"
    );
    assert_eq!(
        worker::default_worker::DefaultWorker::waiting_after(&events),
        ["t1"],
        "given back"
    );
    let conversation = events
        .iter()
        .find_map(|e| match e {
            worker::domain::WorkerEvent::AgentStarted(started) => {
                Some(started.conversation.clone())
            }
            _ => None,
        })
        .expect("the worker knows the conversation");
    // The next run: the order says what the worker holds, marked as given before.
    *world.daemon.resume.lock().unwrap() = (conversation, true);
    world.texts("brisk-copper-moth.2", &[("t1", "hello")]);
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    let second = world.runner("brisk-copper-moth.2");
    world
        .agent()
        .wait_for("turn-continued", 1)
        .expect("the next agent goes on with the turn");
    assert_eq!(
        world.agent().events_of("received").len(),
        1,
        "only the first agent was given it"
    );
    world.agent().wait_for("turn-ended", 1).expect("it ends");
    world.stop_run("brisk-copper-moth.2").await;
    let (world, status) = tokio::task::spawn_blocking(move || {
        let status = world.children[second]
            .wait()
            .expect("the second runner ends");
        (world, status)
    })
    .await
    .expect("joined");
    assert!(status.success(), "{}", world.log("brisk-copper-moth.2"));
    world.end().await;
}
