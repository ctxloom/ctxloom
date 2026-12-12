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

use agent_feed_port::{Cause, Clearing, FeedError, Gate, Queued, Recorded};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, Uuid};
use angzarr_embedded::{CommandBookExt, Payload};
use run_launcher::fakes::{session_cover, TestEdge};
use run_ports::{ChildControl, ChildError, Edge, Token, TokenSource};
use runner_core::Written;
use runs::RunEvent;
use runs_application::Facts;
use sessions::Delivery;

use crate::{Daemon, Down, Ears, RunnerHosts, RunnerLaunch, RunnerStreams};

use crate::hosted::{
    ask_clear, message_to_child, owner_notices, queued_turns, Listening, World, CHILD,
};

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
    /// What the runners recorded and have not yet written, by run: their
    /// outboxes.
    outbox: Mutex<Vec<(String, runner_core::Fact)>>,
    /// What the runners sent up as `Refused` and the daemon has not asked
    /// for: each refused id, by run.
    refused: Mutex<Vec<(String, String)>>,
    /// Each turn whose engine refused a message, by run and turn page: the
    /// message refused, which every later one of the turn waits behind
    /// until the engine takes it.
    refusing: Mutex<BTreeMap<(String, u64), String>>,
    /// Each thing the runners were told, by run, in order.
    told: Mutex<Vec<(String, Down)>>,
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

/// The run's root, from its UUID text.
fn root_of(run: &str) -> Uuid {
    let run = uuid::Uuid::parse_str(run).expect("a run's UUID");
    Uuid::from_bytes(*run.as_bytes())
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
        self.told
            .lock()
            .unwrap()
            .push((run.to_string(), down.clone()));
        // What came of it is the runner's to answer up its streams and to
        // record: the daemon waits for none of it.
        match down {
            Down::Feed {
                cause,
                turn: into_turn,
                message,
                delivery,
            } => {
                let id = message.id.clone();
                // A message the engine took, or that its conversation already
                // holds, is fed: the runner records it, each on its own. One
                // the engine only holds its own turn start records.
                // One the engine refuses goes back up, and so does each
                // later one of its turn until it is taken, so none overtakes
                // it.
                let turn = (run.to_string(), cause.sequence);
                let mut refusing = self.refusing.lock().unwrap();
                let behind = refusing.get(&turn).is_some_and(|first| first != &id);
                if behind {
                    self.refused.lock().unwrap().push((run.to_string(), id));
                    return Ok(());
                }
                let queueing = agent_feed_port::Queueing {
                    cause: cause.clone(),
                    turn: into_turn,
                };
                match control.send(cited(Gate::TurnQueued), &queueing, message, delivery) {
                    Ok(Queued::Written | Queued::Interrupting | Queued::Already) => {
                        refusing.remove(&turn);
                        let fed = runner_core::Fact::TurnFed {
                            cause: runner_core::Cause {
                                stream: cause.stream.clone(),
                                sequence: cause.sequence,
                            },
                            message_ids: vec![id],
                        };
                        self.outbox.lock().unwrap().push((run.to_string(), fed));
                    }
                    Ok(Queued::Held) => {
                        refusing.remove(&turn);
                    }
                    Err(_) => {
                        refusing.insert(turn, id.clone());
                        self.refused.lock().unwrap().push((run.to_string(), id));
                    }
                }
            }
            Down::Clear { clearing } => {
                let _ = control.clear(cited(Gate::ClearHanded), &clearing);
            }
            Down::Interrupt { cause } => {
                let _ = control.interrupt(&cause);
            }
            Down::Close { grace, cause } => {
                let _ = control.end(grace, cause.as_ref());
            }
        }
        Ok(())
    }

    fn refused(&self, run: &str) -> Vec<String> {
        let mut refused = self.refused.lock().unwrap();
        let (theirs, rest) = std::mem::take(&mut *refused)
            .into_iter()
            .partition(|(of, _)| of == run);
        *refused = rest;
        theirs
            .into_iter()
            .map(|(_, id): (String, String)| id)
            .collect()
    }
}

/// Whether this test is of the runner suite, which hosts its children on the
/// engine a runner hosts, from the start of its world.
pub(crate) fn runner_suite() -> bool {
    UNDER_RUNNER.with(std::cell::Cell::get)
}

/// Whether this test's daemon hosts its children under runners.
pub(crate) fn under_runner() -> bool {
    RUNNERS.with(|runners| runners.borrow().is_some())
}

/// Write what this test's runners recorded and have not written. Whether
/// there was any.
pub(crate) async fn drain() -> bool {
    let Some(runners) = RUNNERS.with(|runners| runners.borrow().clone()) else {
        return false;
    };
    let held = std::mem::take(&mut *runners.outbox.lock().unwrap());
    let drained = !held.is_empty();
    let facts = Facts::new(Arc::clone(&runners.edge));
    // As a runner's records are written: what runner-core writes each fact as.
    for (run, fact) in held {
        for record in runner_core::written(&fact, None) {
            let Written::Fed(fed) = record else {
                panic!("a runner's fed record, not {record:?}");
            };
            facts
                .turn_fed(&root_of(&run), fed.turn, &fed.message_ids)
                .await
                .expect("a runner's fed record");
        }
    }
    drained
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
        outbox: Mutex::new(Vec::new()),
        refused: Mutex::new(Vec::new()),
        refusing: Mutex::new(BTreeMap::new()),
        told: Mutex::new(Vec::new()),
    });
    RUNNERS.with(|kept| *kept.borrow_mut() = Some(Arc::clone(&runners)));
    daemon.hosting_runners(Arc::new(Hosts(runners)), Arc::new(Counted::default()))
}

/// The child's first run, as UUID text.
fn child_run() -> String {
    let root = runs::run_root(CHILD, 1);
    uuid::Uuid::from_slice(&root.value).unwrap().to_string()
}

/// The daemon starts a runner, not the engine: the runner is spawned for the
/// child's run with a bootstrap token minted for it, whose digest is on the
/// run's record before the runner can dial, so the runner gate admits its
/// exchange.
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

/// What the child's runner was told, in order.
fn told(runners: &Runners) -> Vec<Down> {
    let run = child_run();
    runners
        .told
        .lock()
        .unwrap()
        .iter()
        .filter(|(of, _)| of == &run)
        .map(|(_, down)| down.clone())
        .collect()
}

/// The risk of a synchronous feed over an asynchronous link: a turn owed a
/// child whose runner is not attached is not lost and does not hold the
/// daemon. Each round returns with the turn still owed; once the runner is
/// attached, the next round feeds it.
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

/// A message the engine refuses goes back up as the runner's `Refused`, and
/// so does every later message of its turn, so none overtakes it. The daemon,
/// whose plan it is, un-holds them and sends them again on a later round; the
/// runner retries nothing of its own. The message fed before the refusal is
/// not sent again.
#[tokio::test]
async fn a_message_its_runner_refuses_is_sent_again_on_a_later_round() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    world.engine.asked.lock().unwrap().send_refused = Some("m2".to_string());
    for (id, delivery) in [
        ("m1", Delivery::Wake),
        ("m2", Delivery::Steer),
        ("m3", Delivery::Steer),
    ] {
        world.handle(CHILD, message_to_child(id, delivery)).await;
    }
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(sent(&world), ["m1"], "nothing overtakes the refused m2");
    world.engine.asked.lock().unwrap().send_refused = None;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(sent(&world), ["m1", "m2", "m3"]);
}

/// The ids the engine took, in order.
fn sent(world: &World) -> Vec<String> {
    world
        .engine
        .asked
        .lock()
        .unwrap()
        .sent
        .iter()
        .map(|(id, _)| id.clone())
        .collect()
}

/// The last page of `cover`'s stream whose event `matches`, as a cause.
async fn last_page(
    world: &World,
    cover: Cover,
    matches: impl Fn(&angzarr_embedded::Any) -> bool,
) -> Cause {
    let root = uuid::Uuid::from_slice(&cover.root.as_ref().unwrap().value).unwrap();
    let sequence = world
        .edge
        .events(&cover, 0)
        .await
        .unwrap()
        .into_iter()
        .rev()
        .find_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) if matches(any) => Some(page.sequence),
            _ => None,
        })
        .expect("the page");
    Cause::on(&cover.domain, &root.to_string(), sequence)
}

fn run_cover() -> Cover {
    Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(CHILD, 1)),
        edition: None,
    }
}

/// A clear cites its id and the `ClearHanded` page that handed it.
#[tokio::test]
async fn a_clear_cites_its_id_and_the_page_that_handed_it() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    ask_clear(&world, "c1").await;
    for _ in 0..2 {
        world.tick().await;
    }
    let handed = last_page(&world, session_cover(CHILD), |any| {
        matches!(
            sessions::SessionEvent::from_any(any),
            Ok(sessions::SessionEvent::ClearHanded(handed)) if handed.clear_id == "c1"
        )
    })
    .await;
    let clears: Vec<Clearing> = told(&Runners::of_this_test())
        .into_iter()
        .filter_map(|down| match down {
            Down::Clear { clearing } => Some(clearing),
            _ => None,
        })
        .collect();
    assert_eq!(
        clears,
        [Clearing {
            clear_id: "c1".to_string(),
            cause: handed
        }]
    );
}

/// A stop asked of the run closes its engine citing the `StopRequested` page.
#[tokio::test]
async fn a_stop_closes_the_engine_citing_the_page_that_asked_it() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    world
        .edge
        .handle(CommandBook::command_of(
            run_cover(),
            &runs::RunCommand::from(runs::RequestStop {
                reason: "stop".to_string(),
                requester: None,
                cause: String::new(),
            }),
        ))
        .await
        .unwrap();
    for _ in 0..2 {
        world.tick().await;
    }
    let asked = last_page(&world, run_cover(), |any| {
        matches!(RunEvent::from_any(any), Ok(RunEvent::StopRequested(_)))
    })
    .await;
    let closes: Vec<Option<Cause>> = told(&Runners::of_this_test())
        .into_iter()
        .filter_map(|down| match down {
            Down::Close { cause, .. } => Some(cause),
            _ => None,
        })
        .collect();
    assert_eq!(closes, [Some(asked)]);
}

/// A restart owed of an idle child closes its engine citing the session's
/// `RestartOwed` page, the decision its end carries out.
#[tokio::test]
async fn a_restart_closes_the_engine_citing_the_page_that_owed_it() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    world.say(run_ports::ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    world
        .handle(
            CHILD,
            sessions::RequestRestart {
                reason: sessions::RestartReason::Operator,
                note: String::new(),
            },
        )
        .await;
    for _ in 0..2 {
        world.tick().await;
    }
    let owed = last_page(&world, session_cover(CHILD), |any| {
        matches!(
            sessions::SessionEvent::from_any(any),
            Ok(sessions::SessionEvent::RestartOwed(_))
        )
    })
    .await;
    let closes: Vec<Option<Cause>> = told(&Runners::of_this_test())
        .into_iter()
        .filter_map(|down| match down {
            Down::Close { cause, .. } => Some(cause),
            _ => None,
        })
        .collect();
    assert_eq!(closes, [Some(owed)]);
}

/// A claude-code child's turn ending on its run tells its owner once: the enqueue the daemon made
/// carried the session's owner and its own name from its fold, so the owner-notice policy
/// records exactly one `MessageSent` on the owner's stream, and the same end told again records
/// no second.
#[tokio::test]
async fn a_claude_code_childs_turn_end_tells_its_owner_once() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    assert!(owner_notices(&world).await.is_empty(), "nothing told yet");
    let queue = runs::QueueTurn {
        session: CHILD.to_string(),
        prompt_ref: String::new(),
        resume: false,
        message_ids: vec!["m1".to_string()],
        delivery: runs::TurnDelivery::Wake,
        requester: None,
    };
    world
        .edge
        .handle(CommandBook::command_of(
            run_cover(),
            &runs::RunCommand::from(queue),
        ))
        .await
        .unwrap();
    // The engine took the turn, as the runner records it, then finished it.
    let turn = last_page(&world, run_cover(), |event| {
        event.type_url.ends_with("TurnQueued")
    })
    .await
    .sequence;
    let started = runs::RecordTurnStarted {
        turn,
        message_ids: vec!["m1".to_string()],
    };
    world
        .edge
        .handle(sessions::fact_book(
            run_cover(),
            &started,
            "turn:t:1:started",
        ))
        .await
        .unwrap();
    let completed = runs::RecordTurnCompleted {
        turn,
        message_ids: vec!["m1".to_string()],
        answer: "done".to_string(),
        ..Default::default()
    };
    for _ in 0..2 {
        world
            .edge
            .handle(sessions::fact_book(
                run_cover(),
                &completed,
                "turn:t:1:completed",
            ))
            .await
            .unwrap();
    }
    // The daemon's own rounds add none: a runner-hosted child's turn ends are the policy's.
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        owner_notices(&world).await,
        ["child kid finished its turn for m1"]
    );
}

/// Every message down cites what the runner's record of it answers to: a
/// feed, the page that queued its turn.
#[tokio::test]
async fn a_feed_cites_the_page_that_queued_its_turn() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    world.tick().await;
    let queued = queued_turns(&world).await;
    let feeds: Vec<Cause> = told(&Runners::of_this_test())
        .into_iter()
        .filter_map(|down| match down {
            Down::Feed { cause, .. } => Some(cause),
            _ => None,
        })
        .collect();
    assert_eq!(
        feeds,
        [Cause::on(runs::RUN_DOMAIN, &child_run(), queued[0])]
    );
}

/// One Turn stream per turn (design 3.3): a steer the run joined to the turn
/// in flight goes down that turn, in the round its joining is recorded,
/// citing the `MessagesJoined` page that recorded it, never a turn of its
/// own.
#[tokio::test]
async fn a_steer_joined_to_the_turn_in_flight_goes_down_that_turn() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    world.tick().await;
    world.say(run_ports::ChildObservation::TurnStarted {
        message_ids: vec!["m1".to_string()],
    });
    world.tick().await;
    world
        .handle(CHILD, message_to_child("m2", Delivery::Steer))
        .await;
    world.tick().await;
    let queued = queued_turns(&world).await;
    let joined = last_page(&world, run_cover(), |any| {
        matches!(RunEvent::from_any(any), Ok(RunEvent::MessagesJoined(_)))
    })
    .await;
    let feeds: Vec<(String, u64, Cause)> = told(&Runners::of_this_test())
        .into_iter()
        .filter_map(|down| match down {
            Down::Feed {
                cause,
                turn,
                message,
                ..
            } => Some((message.id, turn, cause)),
            _ => None,
        })
        .collect();
    let first = Cause::on(runs::RUN_DOMAIN, &child_run(), queued[0]);
    assert_eq!(
        feeds,
        [
            ("m1".to_string(), queued[0], first),
            ("m2".to_string(), queued[0], joined),
        ]
    );
}
