//! The hosted suite's children hosted by a RUNNER (`hosting: runner`): the
//! daemon's control of each child a [`crate::RunnerChild`] over the streams
//! of a runner in this process. The runner starts the child's engine, tells
//! it what comes down its streams, and records what the engine says as the
//! daemon's recorder records it.
//!
//! The tests here run under the runner always. The whole hosted suite runs
//! under it when [`HOSTING_VARIABLE`] says `runner`, unchanged: the one
//! difference is the daemon its world is built with ([`hosting_of`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use agent_feed_port::{FeedError, Gate, Recorded};
use run_launcher::fakes::TestEdge;
use run_ports::{ChildControl, ChildError, Token, TokenSource};
use runs::RunEvent;
use sessions::Delivery;

use crate::{Daemon, Down, Ears, RunnerHosts, RunnerLaunch, RunnerStreams};

use crate::hosted::{message_to_child, Listening, World, CHILD};

/// What the hosted suite's daemon hosts its children with: `runner`, under
/// runners in this process; unset or anything else, the daemon itself.
const HOSTING_VARIABLE: &str = "CTXLOOM_TEST_HOSTING";
const HOSTING_RUNNER: &str = "runner";

thread_local! {
    /// The runners of this test thread's daemon.
    static RUNNERS: RefCell<Option<Arc<Runners>>> = const { RefCell::new(None) };
    /// This test thread's daemon hosts under runners, whatever the variable
    /// says: the tests of this file.
    static UNDER_RUNNER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The runners in this process: each child's engine control, by run, and
/// the runs whose runner is not attached.
struct Runners {
    edge: Arc<TestEdge>,
    children: Mutex<BTreeMap<String, Box<dyn ChildControl>>>,
    detached: Mutex<BTreeSet<String>>,
    /// Each runner spawned: its run and its bootstrap token.
    spawned: Mutex<Vec<(String, Token)>>,
}

impl Runners {
    fn of_this_test() -> Arc<Runners> {
        RUNNERS.with(|runners| runners.borrow().clone().expect("runners"))
    }

    fn detach(&self, run: &str) {
        self.detached.lock().unwrap().insert(run.to_string());
    }

    fn attach(&self, run: &str) {
        self.detached.lock().unwrap().remove(run);
    }

    fn spawned(&self) -> Vec<(String, Token)> {
        self.spawned
            .lock()
            .unwrap()
            .iter()
            .map(|(run, token)| (run.clone(), Token::from_bytes(*token.as_bytes())))
            .collect()
    }
}

/// A runner's right to feed: minted from the cause the daemon cited.
fn cited(gate: Gate) -> Recorded {
    Recorded::applied(gate, true).expect("a recorded cause")
}

impl RunnerStreams for Runners {
    fn tell(&self, run: &str, down: Down) -> Result<(), FeedError> {
        let detached = || FeedError::RunnerDetached {
            run: run.to_string(),
        };
        if self.detached.lock().unwrap().contains(run) {
            return Err(detached());
        }
        let children = self.children.lock().unwrap();
        let control = children.get(run).ok_or_else(detached)?;
        // What came of it is the runner's to answer up its streams and to
        // record: the daemon waits for none of it.
        match down {
            Down::Feed { message, delivery } => {
                let _ = control.send(cited(Gate::TurnQueued), message, delivery);
            }
            Down::Clear => {
                let _ = control.clear(cited(Gate::ClearHanded));
            }
            Down::Interrupt => {
                let _ = control.interrupt();
            }
            Down::Close { grace } => {
                let _ = control.end(grace);
            }
        }
        Ok(())
    }
}

struct Hosts(Arc<Runners>);

impl RunnerHosts for Hosts {
    fn spawn(&self, launch: RunnerLaunch<'_>) -> Result<u32, ChildError> {
        let started = launch
            .child
            .start(launch.spec, launch.launch, launch.launcher)?;
        let pid = started.control.pid();
        let recording = crate::recorder::Recorder {
            edge: Arc::clone(&self.0.edge),
            who: launch.who.clone(),
            transcripts: launch.transcripts,
        };
        Listening.listen(
            launch.run.to_string(),
            started.observations,
            Box::new(recording),
        );
        self.0
            .children
            .lock()
            .unwrap()
            .insert(launch.run.to_string(), started.control);
        self.0
            .spawned
            .lock()
            .unwrap()
            .push((launch.run.to_string(), launch.bootstrap));
        Ok(pid)
    }

    fn streams(&self) -> Arc<dyn RunnerStreams> {
        Arc::clone(&self.0) as Arc<dyn RunnerStreams>
    }
}

/// Bootstrap tokens counted up from one.
#[derive(Default)]
struct Counted(Mutex<u8>);

impl TokenSource for Counted {
    fn mint(&self) -> Token {
        let mut next = self.0.lock().unwrap();
        *next += 1;
        Token::from_bytes([*next; 32])
    }
}

/// The hosted suite's daemon: hosting its children under runners in this
/// process when this thread's test or [`HOSTING_VARIABLE`] asks, else as it
/// is.
pub(crate) fn hosting_of(daemon: Daemon<TestEdge>, edge: &Arc<TestEdge>) -> Daemon<TestEdge> {
    let asked =
        process_env::EnvSnapshot::from_process().utf8(HOSTING_VARIABLE) == Some(HOSTING_RUNNER);
    if !(asked || UNDER_RUNNER.with(std::cell::Cell::get)) {
        return daemon;
    }
    let runners = Arc::new(Runners {
        edge: Arc::clone(edge),
        children: Mutex::new(BTreeMap::new()),
        detached: Mutex::new(BTreeSet::new()),
        spawned: Mutex::new(Vec::new()),
    });
    RUNNERS.with(|kept| *kept.borrow_mut() = Some(Arc::clone(&runners)));
    daemon.hosting_runners(Arc::new(Hosts(runners)), Arc::new(Counted::default()))
}

/// The child's first run, as UUID text.
fn child_run() -> String {
    let root = runs::run_root(CHILD, 1);
    uuid::Uuid::from_slice(&root.value).unwrap().to_string()
}

// The daemon starts a runner, not the engine: the runner is spawned for the
// child's run with a bootstrap token minted for it, whose digest is on the
// run's record before the runner can dial, so the runner gate admits its
// exchange.
#[tokio::test]
async fn a_runner_is_spawned_with_a_bootstrap_token_whose_digest_is_recorded() {
    UNDER_RUNNER.with(|under| under.set(true));
    let world = World::hosting().await;
    let spawned = Runners::of_this_test().spawned();
    assert_eq!(spawned.len(), 1, "one runner");
    let (run, bootstrap) = &spawned[0];
    assert_eq!(run, &child_run());
    let digests: Vec<(runs::CredentialKind, Vec<u8>)> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::RunCredentialIssued(issued) => Some((issued.kind, issued.digest)),
            _ => None,
        })
        .collect();
    assert_eq!(
        digests,
        [(
            runs::CredentialKind::Bootstrap,
            bootstrap.digest().as_bytes().to_vec()
        )]
    );
}

// The risk of a synchronous feed over an asynchronous link: a turn owed a
// child whose runner is not attached is not lost and does not hold the
// daemon. Each round returns with the turn still owed; once the runner is
// attached, the next round feeds it.
#[tokio::test]
async fn a_turn_for_a_detached_runner_stays_owed_and_the_rounds_go_on() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    let runners = Runners::of_this_test();
    runners.detach(&child_run());
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert!(world.engine.asked.lock().unwrap().sent.is_empty());
    runners.attach(&child_run());
    for _ in 0..2 {
        world.tick().await;
    }
    let sent: Vec<String> = world
        .engine
        .asked
        .lock()
        .unwrap()
        .sent
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    assert_eq!(sent, ["m1"]);
}
