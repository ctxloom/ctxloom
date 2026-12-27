//! The runner as a program: `ctxloom-next runner SEAT RUN` against the real `nats-server`, with the stand-in agent as its agent and
//! a scripted daemon on the other side of `runner-wire`. The daemon's seat is the real aggregate in this process, on the same bus.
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
use angzarr_embedded::{Registry, Remote};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use bearer_token::Token;
use file_system::{Fs, Os};
use futures::future::BoxFuture;
use next_acceptance::agent_handle::AgentHandle;
use run::domain::RunClient;
use runner_app::ids;
use runner_wire::wire;
use runner_wire::{DaemonAnswers, Refusal, ToStart, Who};
use runner_wire_nats::{announce, serve, Serving};
use seat::default_seat::DefaultSeat;
use seat_bus::{client_options, Bus, Expected, KeyFile, Keys as _, Pings};
use seat_ports::{RunId, SeatName};
use seat_test_support::{TestMoments, TEST_HOME_VARIABLE};
use serde_json::json;
use test_dir::TestDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");
const SEAT: &str = "brisk-copper-moth";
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

/// What the scripted daemon answers.
struct Scripted {
    program: PathBuf,
    folder: PathBuf,
    /// The texts of the order, by the run asked for.
    texts: Mutex<Vec<(String, Vec<(String, String)>)>>,
    asked: Mutex<Vec<String>>,
}

impl DaemonAnswers for Scripted {
    fn what_to_start(
        &self,
        who: Who,
        ask: wire::WhatToStart,
    ) -> BoxFuture<'_, Result<ToStart, Refusal>> {
        Box::pin(async move {
            assert_eq!(who.seat, SEAT);
            self.asked.lock().unwrap().push(ask.run.clone());
            let texts = self
                .texts
                .lock()
                .unwrap()
                .iter()
                .find(|(run, _)| *run == ask.run)
                .map(|(_, t)| t.clone())
                .unwrap_or_default();
            Ok(ToStart::Order(wire::Order {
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
                resume: String::new(),
                texts: texts
                    .into_iter()
                    .map(|(id, text)| words::wire::Text {
                        id,
                        text,
                        way: words::wire::Way::Wake.into(),
                        from: "alice".into(),
                        retry: false,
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
            Err(Refusal::NoSuchSeat {
                seat: "none".into(),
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
                seat: "none".into(),
            })
        })
    }
    fn close_child(
        &self,
        _: Who,
        _: wire::CloseChild,
    ) -> BoxFuture<'_, Result<wire::ChildClosed, Refusal>> {
        Box::pin(async {
            Err(Refusal::NotYourChild {
                seat: "none".into(),
            })
        })
    }
    fn list_seats(&self, _: Who) -> BoxFuture<'_, Result<wire::Seats, Refusal>> {
        Box::pin(async { Ok(wire::Seats::default()) })
    }
}

/// The real bus of the test, the daemon's side (the scripted answers and the seat aggregate) and the places of the data directory.
struct World {
    dir: TestDir,
    nats: Child,
    key: Token,
    url: String,
    daemon: Arc<Scripted>,
    seat_app: Arc<Shop>,
    serving: Option<Serving>,
    receiving: Option<tokio::task::JoinHandle<()>>,
    fire: Option<angzarr_embedded::angzarr_bus::StopHandle>,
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
        AgentHandle::new(&self.test_home(), SEAT)
    }

    async fn start(name: &str) -> World {
        let dir = TestDir::new(name);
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
        let launch = bus.prepare().expect("the bus is prepared");
        let nats = Command::new(&launch.program)
            .args(&launch.args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("nats-server starts");
        let key = keys.shared().expect("the key");
        tokio::time::timeout(BACKSTOP, async {
            while !seat_bus::answers(&launch.url, &key).await {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the bus answers");
        let client = client_options(&key)
            .connect(&launch.url)
            .await
            .expect("a client");
        // The seat: the real aggregate, in a store of this test's, serving the facts that runners send.
        let store = Arc::new(SqliteStore::over(
            connect::to_write(&dir.path().join("seat.db"), &connect::Settings::default())
                .await
                .expect("the seat's store"),
        ));
        let mut registry = Registry::new();
        seat::register_seat(&mut registry, DefaultSeat::default).expect("the seat");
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
        let seat_app = Arc::new(
            App::builder(store, registry, TokioTime::new())
                .spawn_on(Arc::new(TokioSpawn::current()))
                .start()
                .await
                .expect("the seat's app"),
        );
        let (fire, stopped) = stop();
        let commands = CommandReceiver::new(client.clone(), Arc::clone(&seat_app))
            .aggregate("seat")
            .await
            .expect("the seat listens");
        let receiving = tokio::spawn(commands.serve(async move { stopped.fired().await }));
        let work = dir.path().join("work");
        fs().create_dir_all(&work, os::Mode::from_bits(0o700))
            .expect("a folder");
        let daemon = Arc::new(Scripted {
            program: stand_in_exe(),
            folder: work,
            texts: Mutex::new(Vec::new()),
            asked: Mutex::new(Vec::new()),
        });
        let serving = serve(client.clone(), daemon.clone())
            .await
            .expect("the daemon serves");
        announce(&client).await.expect("announced");
        World {
            dir,
            nats,
            key,
            url: launch.url,
            daemon,
            seat_app,
            serving: Some(serving),
            receiving: Some(receiving),
            fire: Some(fire),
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
        let log = self.dir.path().join(format!("{run}.log"));
        let out = fs()
            .open(&log, file_system::Open::Append(os::Mode::FILE))
            .expect("a log");
        let child = Command::new(PROGRAM)
            .args(["runner", SEAT, run])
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

    /// The names of the events of one stream of the seat's store, in order.
    async fn seat_events(&self) -> Vec<String> {
        let cover = Cover {
            aggregate: "seat".to_owned(),
            root: Some(ids::seat_root(&SeatName::from(SEAT))),
            edition: None,
        };
        let pages = self.seat_app.events(&cover).await.unwrap_or_default();
        pages
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .map(|any| {
                let full = angzarr_embedded::type_name(&any.type_url);
                full.rsplit('.').next().unwrap_or(full).to_string()
            })
            .collect()
    }

    /// The seat, opened as a child of its orchestrator with the task `t1` and its first run, as the daemon does it.
    async fn open_seat(&self, run: &str) {
        use angzarr_embedded::markup::AggregateRoot as _;
        use seat::domain::{Kind, Made, SeatClient, SeatRoot, Times, Worktree, WorktreeRecord};
        use seat::words::{Loadout, Text, Way};
        let secs = angzarr_embedded::SignedDuration::from_secs;
        let sent = SeatClient::new(Arc::clone(&self.seat_app))
            .open_seat(SeatRoot::of(ids::seat_root(&SeatName::from(SEAT))))
            .name(SEAT)
            .kind(Kind::Child)
            .orchestrator(BOSS)
            .loadout(Loadout {
                role: "worker".into(),
                program: "claude".into(),
                place: "host".into(),
                prompts_on: true,
                ways: vec![Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt],
                ..Loadout::default()
            })
            .task(Text {
                id: "t1".into(),
                text: "hello".into(),
                way: Way::Wake,
                from: BOSS.into(),
                retry: false,
            })
            .run(run)
            .title("a task")
            .worktree(Worktree {
                record: WorktreeRecord::Made(Made {
                    folder: "/work".into(),
                    branch: "seat/x".into(),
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
            .expect("the seat opens");
        assert!(sent.accepted().is_some(), "the seat refused to open");
    }

    #[allow(dead_code)]
    fn moments(&self) -> TestMoments {
        TestMoments::open(&self.test_home()).expect("the moments of the test home")
    }

    /// What the daemon says to a runner's run: the stop.
    async fn stop_run(&self, run: &str) {
        RunClient::new(Arc::clone(&self.seat_app))
            .stop_run(ids::run_root(&RunId::from(run)))
            .send(ids::command_id(&RunId::from(run), "stop"), WITHIN)
            .await
            .expect("the stop is sent");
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
        if let Some(fire) = self.fire.take() {
            fire.fire();
        }
        if let Some(receiving) = self.receiving.take() {
            let _ = receiving.await;
        }
        if let Some(serving) = self.serving.take() {
            serving.stop().await;
        }
        self.seat_app.shutdown(WITHIN).await;
    }
}

/// The run's whole life, with a real bus and a real agent: the agent is asked for, started, given the text of the order, its
/// turn is reported to the seat, a stop from the daemon ends it, and the process ends with every report told.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_starts_feeds_and_reports_its_run_and_ends_when_stopped() {
    let mut world = World::start("runner-e2e").await;
    world
        .agent()
        .configure(&json!({}))
        .expect("the stand-in's config");
    world.texts("brisk-copper-moth.1", &[("t1", "hello")]);
    world.open_seat("brisk-copper-moth.1").await;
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
    let told = world.seat_events().await;
    assert!(told.contains(&"RunnerConnected".to_owned()), "{told:?}");
    assert!(told.contains(&"HandedOver".to_owned()), "{told:?}");
    assert!(told.contains(&"RunEnded".to_owned()), "{told:?}");
    world.end().await;
}
