//! The hosted suite's children hosted by a RUNNER (`hosting: runner`): the
//! daemon's control of each child a [`crate::RunnerChild`] over the streams
//! of a runner in this process. The runner starts the child's engine, tells
//! it what comes down its streams, and records what the engine says as the
//! daemon's recorder records it.
//!
//! The tests here run under the runner always: the one difference from the
//! rest of the hosted suite is the daemon their world is built with
//! ([`hosting_of`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use agent_feed_port::{Cause, FeedError};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, Uuid};
use angzarr_embedded::{CommandBookExt, Payload};
use run_launcher::fakes::{session_cover, TestEdge};
use run_ports::{ChildControl, ChildError, Edge, Token, TokenSource};
use runner_core::Written;
use runs::RunEvent;
use runs_application::Facts;

use crate::{Daemon, Down, Ears, RunnerHosts, RunnerLaunch, RunnerStreams};

use crate::hosted::{owner_notices, Listening, World, CHILD};

thread_local! {
    /// The runners of this test thread's daemon.
    static RUNNERS: RefCell<Option<Arc<Runners>>> = const { RefCell::new(None) };
    /// This test thread's daemon hosts under runners: the tests of this file.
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
    /// Each thing the runners were told, by run, in order.
    told: Mutex<Vec<(String, Down)>>,
}

impl Runners {
    fn of_this_test() -> Arc<Runners> {
        RUNNERS.with(|runners| runners.borrow().clone().expect("runners"))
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
            Down::Interrupt { cause } => {
                let _ = control.interrupt(&cause);
            }
            Down::Close { grace, cause } => {
                let _ = control.end(grace, cause.as_ref());
            }
        }
        Ok(())
    }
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
            expected: None,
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
/// process when this thread's test asks, else as it is.
pub(crate) fn hosting_of(daemon: Daemon<TestEdge>, edge: &Arc<TestEdge>) -> Daemon<TestEdge> {
    if !UNDER_RUNNER.with(std::cell::Cell::get) {
        return daemon;
    }
    let runners = Arc::new(Runners {
        edge: Arc::clone(edge),
        children: Mutex::new(BTreeMap::new()),
        detached: Mutex::new(BTreeSet::new()),
        spawned: Mutex::new(Vec::new()),
        outbox: Mutex::new(Vec::new()),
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

/// The run's lease is the RUNNER's (`runner:<run>`), taken before the runner is spawned and
/// before its start is recorded: it is the launcher's record of its intent to spawn. A daemon
/// killed after it gives a child that may be running the grace to call in (a restart ends no
/// run), and one killed before it spawned nothing. No lease of the daemon's own is taken.
#[tokio::test]
async fn a_runner_hosted_childs_lease_is_its_runners_taken_before_the_spawn() {
    UNDER_RUNNER.with(|under| under.set(true));
    let world = World::hosting().await;
    let held: Vec<String> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::RunEnqueued(_) => Some("enqueued".to_string()),
            RunEvent::LeaseTaken(taken) => Some(format!("taken {}", taken.holder)),
            RunEvent::RunnerStartedRecorded(_) => Some("started".to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        held,
        [
            "enqueued".to_string(),
            format!("taken runner:{}", child_run()),
            "started".to_string()
        ]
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
            Some(event_page::Body::Event(any)) if matches(any) => {
                Some(page.sequence.as_ref().map_or(0, |at| at.sequence))
            }
            _ => None,
        })
        .expect("the page");
    Cause::on(&cover.aggregate, &root.to_string(), sequence)
}

fn run_cover() -> Cover {
    Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(CHILD, 1)),
        edition: None,
    }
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

/// The child's runner is not attached (`attached`: it is, again): a tell to it is refused,
/// `runner-detached`, until it redials.
fn attach(attached: bool) {
    let runners = Runners::of_this_test();
    let mut detached = runners.detached.lock().unwrap();
    match attached {
        true => detached.remove(&child_run()),
        false => detached.insert(child_run()),
    };
}

/// How many times the child's runner was told to close.
fn closes() -> usize {
    told(&Runners::of_this_test())
        .iter()
        .filter(|down| matches!(down, Down::Close { .. }))
        .count()
}

/// A restart owed of an idle child whose runner is not attached is not lost: the tell is refused,
/// the restart stays owed, and the runner is told to close once, when it redials.
#[tokio::test]
async fn a_restart_owed_before_the_runner_redials_is_applied_when_it_attaches() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    world.say(run_ports::ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    attach(false);
    world
        .handle(
            CHILD,
            sessions::RequestRestart {
                reason: sessions::RestartReason::Operator,
                note: String::new(),
            },
        )
        .await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(closes(), 0, "no runner to tell yet");
    attach(true);
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(closes(), 1, "told to close, once, when it attached");
}

/// The hand-over of an idle child whose runner is not attached is not lost either: it is told to
/// close, once, when it redials.
#[tokio::test]
async fn a_drain_of_an_idle_child_before_the_runner_redials_is_applied_when_it_attaches() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    world.say(run_ports::ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    attach(false);
    world.hand_over();
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(closes(), 0, "no runner to tell yet");
    attach(true);
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(closes(), 1, "told to close, once, when it attached");
}

/// The hand-over of a busy child past its period, whose runner is not attached, is told when it
/// redials, once.
#[tokio::test]
async fn a_drain_of_an_overdue_child_before_the_runner_redials_is_applied_when_it_attaches() {
    UNDER_RUNNER.with(|under| under.set(true));
    let mut world = World::hosting().await;
    crate::hosted::busy_child(&mut world).await;
    attach(false);
    world.hand_over();
    world.tick().await;
    world.pass(daemon_api_contract::HAND_OVER_PERIOD);
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(closes(), 0, "no runner to tell yet");
    attach(true);
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(closes(), 1, "told to close, once, when it attached");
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
        retry: false,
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
        .record(sessions::fact_book(
            run_cover(),
            &started,
            "turn:t:1:started",
        ))
        .await
        .unwrap();
    let completed = runs::RecordTurnConcluded {
        turn,
        message_ids: vec!["m1".to_string()],
        outcome: runs::RecordTurnConcludedOutcome::Completed(runs::RecordTurnConcludedCompleted {
            answer: "done".to_string(),
            ..Default::default()
        }),
    };
    for _ in 0..2 {
        world
            .edge
            .record(sessions::fact_book(
                run_cover(),
                &completed,
                "turn:t:1:concluded",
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
