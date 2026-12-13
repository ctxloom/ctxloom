//! The daemon's plan (D28 S-d, S-e): from owed state, each step keyed, none
//! twice in one process.

use std::collections::BTreeSet;

use angzarr_embedded::v1::{command_page, event_page, Cover, EventBook, EventPage};
use angzarr_embedded::{Any, Payload, Timestamp};
use daemon_board::{run_text, Board};
use pending_messages::Pending;
use runs::{
    run_root, QueueTurn, RunEnqueued, RunEvent, RunMode, TurnCompletedRecorded, TurnDelivery,
    TurnFailedRecorded, TurnFailureClass, TurnQueued, RUN_DOMAIN,
};
use sessions::{
    AgentLaunch, AgentLaunched, ChildAdmitted, ClearRequested, CloseSession, Delivery, EndChild,
    IncarnationOwed, MessageSent, Origin, SendMessage, SessionClosed, SessionEvent, SessionMinted,
    SessionRef, StopOrdered, SESSION_DOMAIN,
};

use pending_messages::{PendingMessage, Unfed};

use crate::{plan, RunAt, Scene, Step, CHILD_ENGINE};

/// The engine the tests of the daemon loop's own steps run children on: one no runner hosts.
const LOOP_ENGINE: &str = "opencode";

const PROJECT: &str = "calm-otter";
const OWNER: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
const CHILD: &str = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";
const OTHER: &str = "0d0d0d0d-0d0d-0d0d-0d0d-0d0d0d0d0d0d";

fn at(session: &str) -> SessionRef {
    SessionRef {
        project_id: PROJECT.to_string(),
        session: session.to_string(),
    }
}

/// Another project, the one a cross-project child works in.
const FAR: &str = "far-heron";

fn far(session: &str) -> SessionRef {
    SessionRef {
        project_id: FAR.to_string(),
        session: session.to_string(),
    }
}

fn root(session: &str) -> angzarr_embedded::v1::Uuid {
    let id = uuid::Uuid::parse_str(session).unwrap();
    angzarr_embedded::v1::Uuid::from_bytes(*id.as_bytes())
}

fn book(domain: &str, root: angzarr_embedded::v1::Uuid, events: Vec<Any>) -> EventBook {
    let pages: Vec<EventPage> = (0..)
        .zip(events)
        .map(|(sequence, any)| EventPage {
            sequence,
            body: Some(event_page::Body::Event(any)),
            meta: None,
        })
        .collect();
    EventBook {
        cover: Some(Cover {
            domain: domain.to_string(),
            root: Some(root),
            edition: None,
        }),
        next_sequence: pages.len() as u64,
        pages,
        snapshot: None,
        ..Default::default()
    }
}

fn minted(harp: &str, owner: Option<&str>) -> Vec<SessionEvent> {
    vec![
        SessionEvent::SessionMinted(SessionMinted {
            harp: harp.to_string(),
            project_id: PROJECT.to_string(),
            project_dir: "/work".to_string(),
            output_dir: "/work/out".to_string(),
            engine: LOOP_ENGINE.to_string(),
            origin: Origin::Agent,
            started_at: None,
            depth: u32::from(owner.is_some()),
            owner: owner.map(at),
            workspace: "none".to_string(),
            title: None,
            runtime: String::new(),
        }),
        SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 1,
            reason: "first".to_string(),
            runtime: String::new(),
        }),
    ]
}

fn sent(id: &str, delivery: Delivery, text: &str) -> SessionEvent {
    SessionEvent::MessageSent(MessageSent {
        run: 0,
        face: sessions::Face::Driven,
        engine: LOOP_ENGINE.to_string(),
        message_id: id.to_string(),
        delivery,
        text: text.to_string(),
        sender: None,
        in_reply_to: None,
        sender_turn: None,
    })
}

fn closed() -> SessionEvent {
    SessionEvent::SessionClosed(SessionClosed {
        cause: "done".to_string(),
        requester: None,
        ..Default::default()
    })
}

/// The child's close, asked for by its owner.
fn closed_by_owner() -> SessionEvent {
    SessionEvent::SessionClosed(SessionClosed {
        cause: "done".to_string(),
        requester: Some(at(OWNER)),
        ..Default::default()
    })
}

fn enqueued() -> RunEvent {
    RunEvent::RunEnqueued(RunEnqueued {
        face: None,
        session: CHILD.to_string(),
        incarnation: 1,
        mode: RunMode::Structured,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    })
}

fn queued(ids: &[&str], delivery: TurnDelivery) -> RunEvent {
    RunEvent::TurnQueued(TurnQueued {
        session: String::new(),
        prompt_ref: String::new(),
        resume: true,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        delivery,

        requester: None,
    })
}

/// A world: the owner's and the child's streams, the child's run's, and
/// what the daemon hosts and has done.
#[derive(Default)]
struct World {
    owner: Vec<SessionEvent>,
    child: Vec<SessionEvent>,
    /// A third session's stream, to which the child may send.
    other: Vec<SessionEvent>,
    run: Vec<RunEvent>,
    /// The owner's first run's events: what its hooks observed is the run's.
    owner_run: Vec<RunEvent>,
    hosted: bool,
    done: BTreeSet<String>,
}

impl World {
    /// A child its owner ADMITTED, whose own stream holds its launch (and no
    /// mint yet): what the daemon records at the hand-off, the owner's
    /// admission following.
    fn launched(prompt: &str) -> World {
        let mut owner = minted("boss", None);
        owner.push(SessionEvent::ChildAdmitted(ChildAdmitted {
            child: Some(at(CHILD)),
            child_root: "/work".to_string(),
            depth: 1,
            ..Default::default()
        }));
        World {
            owner,
            child: vec![SessionEvent::AgentLaunched(AgentLaunched {
                launch: Some(AgentLaunch {
                    owner: Some(at(OWNER)),
                    harp: "kid".to_string(),
                    engine: LOOP_ENGINE.to_string(),
                    prompt: prompt.to_string(),
                    ..AgentLaunch::default()
                }),
            })],
            ..World::default()
        }
    }

    /// [`World::launched`], the child's launch titled.
    fn admitted(prompt: &str) -> World {
        let mut world = World::launched(prompt);
        if let Some(SessionEvent::AgentLaunched(AgentLaunched {
            launch: Some(launch),
        })) = world.child.first_mut()
        {
            launch.title = Some("a title".to_string());
        }
        world
    }

    /// The owner holding the child, the child minted for it.
    /// A child of a primary owner whose ctxloom MCP server watches it: the
    /// owner takes a wake, so its child's reports reach it.
    fn with_child() -> World {
        let mut world = World::launched("");
        world.child.extend(minted("kid", Some(OWNER)));
        world.owner.push(watched());
        world
    }

    /// The same world with every child of it on the engine a runner hosts.
    fn on_runner(mut self) -> World {
        for event in self.owner.iter_mut().chain(self.child.iter_mut()) {
            match event {
                SessionEvent::SessionMinted(minted) => minted.engine = CHILD_ENGINE.to_string(),
                SessionEvent::AgentLaunched(AgentLaunched {
                    launch: Some(launch),
                }) => launch.engine = CHILD_ENGINE.to_string(),
                _ => {}
            }
        }
        self
    }

    fn hosting(mut self, run: Vec<RunEvent>) -> World {
        self.run = run;
        self.hosted = true;
        self
    }

    fn plan(&self) -> Vec<Step> {
        self.plan_for(PROJECT)
    }

    /// The child in [`FAR`], the owner here: the owner's launch of it and
    /// the child's mint name that project (step 8 Q1).
    fn across(mut self) -> World {
        for event in self.owner.iter_mut() {
            if let SessionEvent::ChildAdmitted(admitted) = event {
                admitted.child = Some(far(CHILD));
                admitted.child_root = "/far".to_string();
            }
        }
        if let Some(minted) = self.child.iter_mut().find_map(|event| match event {
            SessionEvent::SessionMinted(minted) => Some(minted),
            _ => None,
        }) {
            minted.project_id = FAR.to_string();
            minted.project_dir = "/far".to_string();
        }
        self
    }

    /// The board and the pending messages folded from the world's streams.
    fn projections(&self) -> (Board, Pending) {
        let mut board = Board::new();
        let mut pending = Pending::new();
        let streams = [
            (OWNER, &self.owner),
            (CHILD, &self.child),
            (OTHER, &self.other),
        ];
        for (id, events) in streams {
            if events.is_empty() {
                continue;
            }
            let b = book(
                SESSION_DOMAIN,
                root(id),
                events.iter().map(Payload::to_any).collect(),
            );
            board.project(&b).unwrap();
            pending.project(&b).unwrap();
        }
        if !self.run.is_empty() {
            let b = book(
                RUN_DOMAIN,
                run_root(CHILD, 1),
                self.run.iter().map(Payload::to_any).collect(),
            );
            board.project(&b).unwrap();
            pending.project(&b).unwrap();
        }
        if !self.owner_run.is_empty() {
            let b = book(
                RUN_DOMAIN,
                run_root(OWNER, 1),
                self.owner_run.iter().map(Payload::to_any).collect(),
            );
            board.project(&b).unwrap();
        }
        (board, pending)
    }

    /// The plan of `project`, over the one board.
    fn plan_for(&self, project: &str) -> Vec<Step> {
        let (board, pending) = self.projections();
        let hosted: BTreeSet<String> = match self.hosted {
            true => [run_text(CHILD, 1)].into(),
            false => BTreeSet::new(),
        };
        let told = board
            .sessions()
            .flat_map(|(id, _)| {
                crate::awaited_notices(&board, id)
                    .into_iter()
                    .filter(|key| pending.has_sent(id, key))
                    .collect::<Vec<_>>()
            })
            .collect();
        plan(&Scene {
            project_id: project,
            board: &board,
            pending: &pending.owed().into_iter().collect(),
            unfed: &pending.unfed_runs(),
            told: &told,
            hosted: &hosted,
            done: &self.done,
            now: Timestamp::default(),
        })
    }
}

/// A watch of the session opened: it can be woken (the terminal wake).
fn watched() -> SessionEvent {
    SessionEvent::WatchOpened(sessions::WatchOpened {
        watcher: "mcp".to_string(),
    })
}

/// The key of the delivery step of the child's run of `incarnation` that
/// `trigger` starts: the run's, so a message given back by it is planned
/// again for the next run.
fn deliver_key(incarnation: u32, trigger: &str) -> String {
    format!("{}/send:{trigger}", run_text(CHILD, incarnation))
}

fn keys(steps: &[Step]) -> Vec<&str> {
    steps.iter().map(Step::key).collect()
}

fn command<M: angzarr_embedded::markup::DomainMessage>(step: &Step) -> M {
    let (Step::Send(sent) | Step::Deliver { queue: sent, .. }) = step else {
        panic!("not a send: {step:?}");
    };
    let Some(command_page::Body::Command(command)) =
        sent.book.page.as_ref().and_then(|p| p.body.as_ref())
    else {
        panic!("not a command: {step:?}");
    };
    let wire = command
        .payload
        .as_ref()
        .unwrap()
        .to_msg::<M::Wire>()
        .unwrap();
    M::from_wire(wire).unwrap()
}

fn child_run() -> RunAt {
    RunAt {
        session: CHILD.to_string(),
        incarnation: 1,
    }
}

/// A child its owner holds but that is not yet minted is claimed and minted for its owner with its
/// own output folder left to the daemon, and a failure falls to the owner's launch-failed fact.
#[test]
fn a_launched_child_not_yet_minted_is_launched() {
    let steps = World::launched("port it").plan();
    assert_eq!(keys(&steps), [format!("mint:{OWNER}:{CHILD}")]);
    let Step::Launch { mint, failed, .. } = &steps[0] else {
        panic!("{steps:?}");
    };
    assert_eq!(mint.claim.key, format!("claim:{OWNER}:{CHILD}"));
    assert_eq!(mint.mint.command.owner, Some(at(OWNER)));
    // Its own folder, never its owner's (`/work/out`, owner ruling
    // 2026-11-16): the daemon reads it from its project's config.
    assert_eq!(mint.mint.command.output_dir, "");
    assert_eq!(failed.key, format!("launch-failed:{OWNER}:{CHILD}"));
    assert_eq!(failed.project_id, PROJECT);
}

/// A child the owner no longer holds because its launch failed is not launched.
#[test]
fn a_child_the_owner_no_longer_holds_is_not_launched() {
    let mut world = World::launched("port it");
    world.owner.push(SessionEvent::ChildLaunchFailed(
        sessions::ChildLaunchFailed {
            child: Some(at(CHILD)),
            reason: "x".to_string(),
        },
    ));
    assert!(world.plan().is_empty());
}

/// A child launched into another project is claimed and minted in that project at its own root by
/// its owner's plan, while a launch failure is told in the owner's own project.
#[test]
fn a_child_in_another_project_is_minted_there_by_its_owners_plan() {
    let mut world = World::launched("port it");
    world.owner[2] = SessionEvent::ChildAdmitted(ChildAdmitted {
        child: Some(SessionRef {
            project_id: "far-heron".to_string(),
            session: CHILD.to_string(),
        }),
        child_root: "/far".to_string(),
        depth: 1,
        ..Default::default()
    });
    let steps = world.plan();
    assert_eq!(keys(&steps), [format!("mint:{OWNER}:{CHILD}")]);
    let Step::Launch { mint, failed, .. } = &steps[0] else {
        panic!("{steps:?}");
    };
    assert_eq!(mint.mint.project_id, "far-heron");
    assert_eq!(mint.claim.project_id, "far-heron");
    assert_eq!(mint.mint.command.project_id, "far-heron");
    assert_eq!(mint.mint.command.project_dir, "/far");
    assert_eq!(mint.mint.command.owner, Some(at(OWNER)));
    // The owner is told, in its own project, if it fails.
    assert_eq!(failed.project_id, PROJECT);
}

/// A minted child is sent its launch prompt as a keyed wake from the owner, and once done it is not
/// planned again.
#[test]
fn a_minted_child_is_sent_its_launch_prompt_as_a_wake() {
    let mut world = World::launched("port the parser");
    world.child.extend(minted("kid", Some(OWNER)));
    let steps = world.plan();
    let key = format!("launch:{CHILD}");
    assert_eq!(keys(&steps)[0], key);
    let send: SendMessage = command(&steps[0]);
    assert_eq!(send.message_id, key);
    assert_eq!(send.delivery, Delivery::Wake);
    assert_eq!(send.text, "port the parser");
    let Step::Send(sent) = &steps[0] else {
        unreachable!()
    };
    assert_eq!(
        sent.book.page.as_ref().unwrap().command_id,
        Some(sessions::command_id(&key))
    );
    world.done.insert(key.clone());
    assert!(
        !keys(&world.plan()).contains(&key.as_str()),
        "done: not again"
    );
}

/// A child owed an incarnation with no run is started, while a closed child is not, a retired stop
/// order does not hold a child back, and a primary is never started.
#[test]
fn a_child_owed_an_incarnation_is_started_and_a_primary_is_not() {
    let steps = World::with_child().plan();
    assert_eq!(keys(&steps), [format!("start:{}", run_text(CHILD, 1))]);
    let Step::Start {
        at,
        harp,
        engine,
        project_dir,
        ..
    } = &steps[0]
    else {
        panic!("{steps:?}");
    };
    assert_eq!(at, &child_run());
    assert_eq!(
        (harp.as_str(), engine.as_str(), project_dir.as_str()),
        ("kid", LOOP_ENGINE, "/work")
    );
    let mut closed_child = World::with_child();
    closed_child.child.push(closed());
    assert!(
        !keys(&closed_child.plan())
            .iter()
            .any(|k| k.starts_with("start:")),
        "a closed child is not started"
    );
    // Owner 2026-11-15: no stop latch; a child whose stream holds a retired
    // stop order is started like any other.
    let mut stopped = World::with_child();
    stopped.child.push(SessionEvent::StopOrdered(StopOrdered {
        reason: "x".to_string(),
    }));
    assert!(
        keys(&stopped.plan())
            .iter()
            .any(|k| k.starts_with("start:")),
        "a retired stop order keeps no child from its start"
    );
}

/// A run already enqueued that this daemon does not host is not started again.
#[test]
fn a_run_enqueued_elsewhere_is_not_started_again() {
    let mut world = World::with_child();
    world.run = vec![enqueued()];
    assert!(world.plan().is_empty());
}

/// A runner-hosted child's turns are the run feed's: with a wake pending and a turn recorded and
/// never fed, the plan feeds and delivers nothing to it.
#[test]
fn a_runner_hosted_child_is_planned_no_feed_and_no_delivery() {
    let mut world = World::with_child()
        .on_runner()
        .hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)]);
    world.child.push(sent("m1", Delivery::Wake, "one"));
    world.child.push(sent("m2", Delivery::Wake, "two"));
    assert!(world.plan().is_empty(), "{:?}", world.plan());
}

/// A hosted child with a wake pending is given a turn keyed by that message on its own run,
/// carrying the message and its text, and nothing is planned while nothing is pending.
#[test]
fn a_hosted_child_with_a_wake_pending_is_given_its_turn() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    assert!(world.plan().is_empty(), "nothing pending, nothing given");
    world.child.push(sent("m1", Delivery::Wake, "go"));
    let steps = world.plan();
    assert_eq!(keys(&steps), [deliver_key(1, "m1").as_str()]);
    let turn: QueueTurn = command(&steps[0]);
    assert_eq!(turn.message_ids, ["m1"]);
    assert_eq!(turn.delivery, TurnDelivery::Wake);
    let Step::Deliver {
        queue,
        messages,
        at,
        ..
    } = &steps[0]
    else {
        panic!("a delivery: {steps:?}");
    };
    assert_eq!(at, &child_run());
    assert_eq!(
        queue.book.cover.as_ref().unwrap().root,
        Some(run_root(CHILD, 1))
    );
    // What the turn carries, with its text, for the child to be handed once
    // the turn is recorded.
    assert_eq!(messages, &[pending_message("m1", Delivery::Wake, "go")]);
}

/// A message sent to a runner-hosted child while NO run of it is open (`MessageSent.run == 0`) is
/// not the plan's to deliver, before its next run is hosted or after: the session hands it to that
/// run when it is owed (`PendingHanded`, pinned in the sessions domain and the hand-over policy),
/// and the run feed serves it.
#[test]
fn a_message_sent_while_no_run_is_open_is_left_to_the_session_for_a_runner_hosted_child() {
    let mut world = World::with_child().on_runner();
    let mut waiting = sent("m1", Delivery::Wake, "while nothing ran");
    if let SessionEvent::MessageSent(held) = &mut waiting {
        held.engine = CHILD_ENGINE.to_string();
        assert_eq!(held.run, 0, "no run was open when it was sent");
    }
    world.child.push(waiting);
    assert!(
        world.plan().iter().all(|step| !step.delivers()),
        "no run is hosted yet: nothing is delivered"
    );

    let world = world.hosting(vec![enqueued()]);
    let steps = world.plan();
    assert!(steps.iter().all(|step| !step.delivers()), "{steps:?}");
}

fn pending_message(id: &str, delivery: Delivery, text: &str) -> PendingMessage {
    PendingMessage {
        message_id: id.to_string(),
        delivery,
        text: text.to_string(),
        sender: None,
        in_reply_to: None,
    }
}

/// The key of the fed record of `ids` queued by the page `turn` of the
/// child's run.
fn fed_key(turn: u64, ids: &[&str]) -> String {
    let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
    runs::turn_fed_key(&run_text(CHILD, 1), turn, &ids)
}

/// A turn recorded on a hosted run and not yet recorded fed is handed to the child with its message
/// texts in order, and once fed in this process it is not planned again.
#[test]
fn a_recorded_turn_not_yet_fed_is_handed_to_the_hosted_child_once() {
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1", "m2"], TurnDelivery::Wake)]);
    world.child.push(sent("m1", Delivery::Steer, "fyi"));
    world.child.push(sent("m2", Delivery::Wake, "go"));
    let steps = world.plan();
    let key = fed_key(1, &["m1", "m2"]);
    assert_eq!(keys(&steps), [key.as_str()]);
    assert_eq!(
        steps[0],
        Step::Feed {
            key: key.clone(),
            at: child_run(),
            entries: vec![Unfed {
                turn: 1,
                into_turn: 1,
                messages: vec![
                    pending_message("m1", Delivery::Steer, "fyi"),
                    pending_message("m2", Delivery::Wake, "go"),
                ],
                steers: false,
            }],
        }
    );
    world.done.insert(key);
    assert!(world.plan().is_empty());
}

/// Turn entries are handed in the order the run recorded them, one already fed in this process is
/// left out, and the step is keyed by the first entry still to feed.
#[test]
fn an_entry_fed_in_this_process_is_left_out_and_the_next_is_planned() {
    let mut world = World::with_child().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        RunEvent::MessagesJoined(runs::MessagesJoined {
            turn: 1,
            message_ids: vec!["m2".to_string()],

            requester: None,
        }),
    ]);
    world.child.push(sent("m1", Delivery::Wake, "one"));
    world.child.push(sent("m2", Delivery::Steer, "two"));
    let steps = world.plan();
    let [Step::Feed { entries, .. }] = steps.as_slice() else {
        panic!("one feed: {steps:?}");
    };
    assert_eq!(
        entries
            .iter()
            .map(|e| (e.turn, e.steers, e.messages.len()))
            .collect::<Vec<_>>(),
        [(1, false, 1), (2, true, 1)]
    );
    world.done.insert(fed_key(1, &["m1"]));
    let steps = world.plan();
    assert_eq!(keys(&steps), [fed_key(2, &["m2"])]);
}

/// While a turn is in flight a pending wake waits for it to end, but a steer is delivered.
#[test]
fn a_wake_waits_for_the_turn_in_flight_and_a_steer_does_not() {
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)]);
    world.child.push(sent("m1", Delivery::Wake, "one"));
    world.done.insert(fed_key(1, &["m1"]));
    world.child.push(sent("m2", Delivery::Wake, "two"));
    assert!(world.plan().is_empty());
    world.child.push(sent("m3", Delivery::Steer, "stop"));
    assert_eq!(keys(&world.plan()), [deliver_key(1, "m3").as_str()]);
}

/// A turn whose message has not been folded yet is not handed to the child, since no message is
/// guessed, and it is fed once the message is known.
#[test]
fn a_recorded_turn_whose_message_is_not_folded_yet_is_not_fed() {
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Steer)]);
    assert!(world.plan().is_empty());
    world.child.push(sent("m1", Delivery::Steer, "now known"));
    assert_eq!(keys(&world.plan()), [fed_key(1, &["m1"])]);
}

/// A clear asked of a hosted child is handed to it once under a key naming the child and the clear.
#[test]
fn a_clear_is_handed_to_the_hosted_child() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    world
        .child
        .push(SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        }));
    let steps = world.plan();
    assert_eq!(keys(&steps), [format!("clear-child:{CHILD}:c1")]);
    assert_eq!(
        steps[0],
        Step::Clear {
            key: format!("clear-child:{CHILD}:c1"),
            at: child_run(),
            clear_id: "c1".to_string(),
        }
    );
}

/// A task sent right after a clear reaches the new conversation: the clear is planned before the
/// message's turn in the same plan.
#[test]
fn a_clear_is_planned_before_the_message_sent_after_it() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    world
        .child
        .push(SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        }));
    world.child.push(sent("m1", Delivery::Wake, "new task"));
    let steps = world.plan();
    assert_eq!(
        keys(&steps),
        [
            &format!("clear-child:{CHILD}:c1")[..],
            deliver_key(1, "m1").as_str()
        ]
    );
}

/// A message sent to a child no runner hosts while a clear is owed is recorded with no run
/// (`run == 0`: the session holds it behind the clear), and the daemon loop still delivers it, after
/// the clear: the loop keys on what is pending, never on the run a message names.
#[test]
fn test_a_message_held_behind_a_clear_is_still_delivered_by_the_loop_after_it() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    world
        .child
        .push(SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        }));
    let mut held = sent("m1", Delivery::Wake, "behind the clear");
    if let SessionEvent::MessageSent(message) = &mut held {
        message.run = 0;
    }
    world.child.push(held);
    let steps = world.plan();
    assert_eq!(
        keys(&steps),
        [
            &format!("clear-child:{CHILD}:c1")[..],
            deliver_key(1, "m1").as_str()
        ]
    );
}

/// A clear asked of a runner-hosted child is not the plan's to hand: its run feed carries it.
#[test]
fn test_a_clear_asked_of_a_runner_hosted_child_is_planned_no_step() {
    let mut world = World::with_child().on_runner().hosting(vec![enqueued()]);
    world
        .child
        .push(SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        }));
    assert!(world.plan().is_empty(), "{:?}", world.plan());
}

/// A clear is planned before any queued turn is fed, so the engine's one ordered queue holds the
/// clear ahead of the task.
#[test]
fn a_clear_is_planned_before_a_turn_is_fed() {
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)]);
    world
        .child
        .push(SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        }));
    world.child.push(sent("m1", Delivery::Wake, "new task"));
    let steps = world.plan();
    let order = keys(&steps);
    let clear = order
        .iter()
        .position(|k| k.starts_with("clear-child:"))
        .unwrap();
    let feed = order.iter().position(|k| k.starts_with("fed:")).unwrap();
    assert!(clear < feed, "{order:?}");
}

/// In one plan what the run recorded is handed before what is delivered now: the clear, then the
/// buffered turns, then the new turn.
#[test]
fn a_clear_then_the_buffer_then_a_new_delivery_is_the_order_of_a_plan() {
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)]);
    world.child.push(sent("m1", Delivery::Wake, "old"));
    world
        .child
        .push(SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        }));
    world.child.push(sent("m2", Delivery::Steer, "new"));
    let steps = world.plan();
    assert_eq!(
        keys(&steps),
        [
            format!("clear-child:{CHILD}:c1").as_str(),
            fed_key(1, &["m1"]).as_str(),
            deliver_key(1, "m2").as_str()
        ]
    );
}

/// A hosted child whose session closed is ended and nothing else is delivered to it, and an already
/// ended run has nothing to end.
#[test]
fn a_closed_hosted_child_is_ended() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    world.child.push(sent("m1", Delivery::Wake, "go"));
    world.child.push(closed());
    let steps = world.plan();
    let end = format!("end:{}", run_text(CHILD, 1));
    assert!(keys(&steps).contains(&end.as_str()), "{steps:?}");
    assert!(!keys(&steps).iter().any(|k| k.contains("send:")));
    // An ended run is nothing to end.
    let mut ended = World::with_child().hosting(vec![
        enqueued(),
        RunEvent::RunEnded(runs::RunEnded {
            cause: runs::EndCause::RunnerExit,
            exit_code: Some(0),
            detail: String::new(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            exit_status: 0,
            session: String::new(),
            stop_cause: String::new(),
            native_bound: false,
            incarnation: 1,
            unfinished: Vec::new(),
            viewed_trees: Vec::new(),

            unfinished_messages: Vec::new(),
        }),
    ]);
    ended.child.push(closed());
    assert!(!keys(&ended.plan()).iter().any(|k| k.starts_with("end:")));
}

/// A hosted child's run asked to stop is stopped once while the child stays open, and a run asked
/// nothing is not stopped.
#[test]
fn a_hosted_childs_run_asked_to_stop_is_stopped() {
    let world = World::with_child().hosting(vec![
        enqueued(),
        RunEvent::StopRequested(runs::StopRequested {
            reason: "stop".to_string(),
            requester: None,
            cause: String::new(),
        }),
    ]);
    let steps = world.plan();
    let stop = format!("stop:{}", run_text(CHILD, 1));
    assert!(
        steps
            .iter()
            .any(|s| matches!(s, Step::Stop { key, at } if *key == stop && *at == child_run())),
        "{steps:?}"
    );
    assert!(
        !keys(&steps).iter().any(|k| k.starts_with("end:")),
        "{steps:?}"
    );
    let asked_nothing = World::with_child().hosting(vec![enqueued()]);
    assert!(!keys(&asked_nothing.plan())
        .iter()
        .any(|k| k.starts_with("stop:")));
}

/// A closed owner closes the child it holds with an owner-closed cause, and a closed child is ended
/// on its owner with its own cause.
#[test]
fn a_closed_owner_cascades_and_a_closed_child_is_ended_on_its_owner() {
    let mut world = World::with_child();
    world.owner.push(closed());
    world.child.clear();
    let steps = world.plan();
    let cascade = format!("cascade:{OWNER}:{CHILD}");
    assert!(keys(&steps).contains(&cascade.as_str()), "{steps:?}");
    let close: CloseSession = command(steps.iter().find(|s| s.key() == cascade).unwrap());
    assert_eq!(close.cause, "owner-closed");
    let mut child_closed = World::with_child();
    child_closed.child.push(closed());
    let steps = child_closed.plan();
    let ended = format!("child-ended:{OWNER}:{CHILD}");
    let end: EndChild = command(steps.iter().find(|s| s.key() == ended).unwrap());
    assert_eq!(end.child, Some(at(CHILD)));
    assert_eq!(end.cause, "done");
}

/// A closed child whose owner has already released it is told nothing more.
#[test]
fn a_closed_child_its_owner_released_is_not_ended_again() {
    let mut world = World::with_child();
    world.child.push(closed());
    world
        .owner
        .push(SessionEvent::ChildEnded(sessions::ChildEnded {
            child: Some(at(CHILD)),
            cause: "done".to_string(),
        }));
    assert!(world.plan().is_empty());
}

/// Each turn a child ends, completed or failed, is told to its open owner as a wake keyed by child,
/// run and turn, and a closed owner is told nothing.
#[test]
fn each_turn_a_child_ended_is_told_to_its_owner() {
    let world = World::with_child().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 1,
            native_key: String::new(),
            exit_code: 0,
            message_ids: vec!["m1".to_string()],
            answer: String::new(),
            ..Default::default()
        }),
        queued(&["m2"], TurnDelivery::Wake),
        RunEvent::TurnFailedRecorded(TurnFailedRecorded {
            turn: 3,
            class: TurnFailureClass::EngineError,
            detail: String::new(),
            message_ids: vec!["m2".to_string()],
            harp: String::new(),
            owner: None,
            session: String::new(),
            engine: String::new(),
        }),
    ]);
    let steps = world.plan();
    let first = format!("notice:{CHILD}:1:1");
    let second = format!("notice:{CHILD}:1:3");
    let notice: SendMessage = command(steps.iter().find(|s| s.key() == first).unwrap());
    assert_eq!(notice.message_id, first);
    assert_eq!(notice.delivery, Delivery::Wake);
    assert_eq!(notice.text, "child kid finished its turn for m1");
    let Step::Send(sent) = steps.iter().find(|s| s.key() == first).unwrap() else {
        unreachable!()
    };
    assert_eq!(sent.book.cover.as_ref().unwrap().root, Some(root(OWNER)));
    let failed: SendMessage = command(steps.iter().find(|s| s.key() == second).unwrap());
    assert_eq!(failed.text, "child kid failed its turn for m2");
    let mut owner_closed = World::with_child().hosting(world.run.clone());
    owner_closed.owner.push(closed());
    assert!(
        !keys(&owner_closed.plan())
            .iter()
            .any(|k| k.starts_with("notice:")),
        "a closed owner is told nothing"
    );
}

/// A run whose first turn ended after a second (a steer) queued: failed with
/// `class`, or cut (`TurnInterrupted`) for `cause` by `requester`.
fn failed_run(class: TurnFailureClass) -> Vec<RunEvent> {
    let mut run = vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)];
    run.push(queued(&["m2"], TurnDelivery::Steer));
    run.push(RunEvent::TurnFailedRecorded(TurnFailedRecorded {
        turn: 1,
        class,
        detail: "boom".to_string(),
        message_ids: vec!["m1".to_string()],
        harp: String::new(),
        owner: None,
        session: String::new(),
        engine: String::new(),
    }));
    run
}

fn cut_run(cause: &str, requester: Option<&str>) -> Vec<RunEvent> {
    let mut run = vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)];
    run.push(RunEvent::TurnInterrupted(runs::TurnInterrupted {
        turn: 1,
        message_ids: vec!["m1".to_string()],
        requester: requester.map(|session| runs::Requester {
            project_id: "calm-otter".to_string(),
            session: session.to_string(),
        }),
        cause: cause.to_string(),
        output: "[Request interrupted by user]".to_string(),
        harp: String::new(),
        owner: None,
        session: String::new(),
        engine: String::new(),
    }));
    run
}

fn notice_texts(run: Vec<RunEvent>) -> Vec<String> {
    World::with_child()
        .hosting(run)
        .plan()
        .iter()
        .filter(|s| s.key().starts_with("notice:"))
        .map(|s| command::<SendMessage>(s).text)
        .collect()
}

/// A child whose titler failed has its owner told once, keyed to the attempt and naming the reason,
/// and a child whose titler did not fail says nothing of titles.
#[test]
fn a_childs_failed_titler_is_told_to_its_owner_once() {
    let mut world = World::with_child();
    world
        .child
        .push(SessionEvent::TitleFailed(sessions::TitleFailed {
            retitle: String::new(),
            reason: "run-credential-refused".to_string(),
            attempt: 1,
            kind: sessions::TitleFailureKind::NeedsChange,
            inputs: String::new(),
        }));
    let steps = world.plan();
    let key = format!("notice:{CHILD}:title:");
    let told: Vec<&Step> = steps.iter().filter(|s| s.key() == key).collect();
    assert_eq!(told.len(), 1, "{:?}", keys(&steps));
    let notice: SendMessage = command(told[0]);
    assert_eq!(notice.delivery, Delivery::Wake);
    assert!(
        notice.text.contains("run-credential-refused"),
        "{}",
        notice.text
    );
    // Taken once in this process, it is not planned again.
    world.done.insert(key.clone());
    assert!(!keys(&world.plan()).contains(&key.as_str()));
    // A child whose titler did not fail says nothing of titles.
    assert!(!keys(&World::with_child().plan())
        .iter()
        .any(|k| k.contains(":title:")));
}

/// A turn its own owner interrupted was cut on purpose, so the owner is told nothing.
#[test]
fn a_turn_its_owner_interrupted_is_not_told_to_its_owner() {
    let told = notice_texts(cut_run("interrupted", Some(OWNER)));
    assert!(told.is_empty(), "told: {told:?}");
}

/// A turn cut by anyone but its owner is told once as the one line saying who interrupted it,
/// without the engine's output.
#[test]
fn a_turn_the_user_interrupted_is_told_once_as_one_line() {
    let told = notice_texts(cut_run("interrupted", None));
    assert_eq!(
        told,
        vec!["child kid's turn was interrupted by the user".to_string()]
    );
}

/// A turn cut by a close, stop or drain is not told as a turn, since it is told as the run's end.
#[test]
fn a_turn_a_close_a_stop_or_a_drain_cut_is_not_told_as_a_turn() {
    for cause in ["closed", "stopped", "drained"] {
        let told = notice_texts(cut_run(cause, None));
        assert!(told.is_empty(), "{cause}: {told:?}");
    }
}

/// A turn that failed is told to the owner as failed.
#[test]
fn a_turn_that_failed_is_told_as_failed() {
    let told = notice_texts(failed_run(TurnFailureClass::EngineError));
    assert!(
        told.iter().any(|t| t == "child kid failed its turn for m1"),
        "told: {told:?}"
    );
}

/// A turn that failed for another reason, such as a rate limit, is still told as failed even though
/// its child was since closed.
#[test]
fn a_turn_that_failed_for_another_reason_is_told_though_its_child_was_closed() {
    let mut world = World::with_child().hosting(failed_run(TurnFailureClass::RateLimited));
    world.child.push(closed());
    let told = texts_of(&world);
    assert!(
        told.iter().any(|t| t == "child kid failed its turn for m1"),
        "told: {told:?}"
    );
}

/// When the owner closed its own child it is told nothing of the run's end, but a close by anyone
/// else is told once as the run ending closed.
#[test]
fn a_run_end_its_owner_closed_is_not_told_but_the_users_close_is() {
    let key = format!("notice:{CHILD}:1");
    let mut by_owner = ended_child("closed");
    by_owner.child.push(closed_by_owner());
    assert!(
        !keys(&by_owner.plan()).contains(&key.as_str()),
        "{:?}",
        keys(&by_owner.plan())
    );
    let mut by_user = ended_child("closed");
    by_user.child.push(closed());
    let steps = by_user.plan();
    let Some(found) = steps.iter().find(|s| s.key() == key) else {
        panic!("no notice in {:?}", keys(&steps));
    };
    let notice: SendMessage = command(found);
    assert_eq!(notice.text, "child kid ended its run 1: closed");
}

/// The texts of the notices `world`'s plan sends its owner.
fn texts_of(world: &World) -> Vec<String> {
    world
        .plan()
        .iter()
        .filter(|s| s.key().starts_with("notice:"))
        .map(|s| command::<SendMessage>(s).text)
        .collect()
}

/// A child's turn end is told to a primary owner that its MCP server watches as a wake, so the
/// owner is woken.
#[test]
fn a_watched_primary_owner_is_woken_by_its_childs_notice() {
    let mut world = World::with_child().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 1,
            native_key: String::new(),
            exit_code: 0,
            message_ids: vec!["m1".to_string()],
            answer: String::new(),
            ..Default::default()
        }),
    ]);
    world.owner.push(watched());
    let key = format!("notice:{CHILD}:1:1");
    let steps = world.plan();
    let notice: SendMessage = command(
        steps
            .iter()
            .find(|s| s.key() == key)
            .unwrap_or_else(|| panic!("{:?}", keys(&steps))),
    );
    assert_eq!(notice.delivery, Delivery::Wake);
}

/// An owner that is itself a re-hosted opencode child is woken by its child's notice, as one on
/// claude-code is.
#[test]
fn a_rehosted_opencode_owner_is_woken_by_its_childs_notice() {
    let mut world = World::with_child().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 1,
            native_key: String::new(),
            exit_code: 0,
            message_ids: vec!["m1".to_string()],
            answer: String::new(),
            ..Default::default()
        }),
    ]);
    let grand = "0b0b0b0b-0b0b-0b0b-0b0b-0b0b0b0b0b0b";
    if let SessionEvent::SessionMinted(owner) = &mut world.owner[0] {
        owner.engine = "opencode".to_string();
        owner.depth = 1;
        owner.owner = Some(at(grand));
    }
    world.owner.extend([
        incarnation_ended(1, "orphaned"),
        SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: sessions::REHOSTED.to_string(),
            runtime: String::new(),
        }),
    ]);
    let key = format!("notice:{CHILD}:1:1");
    let steps = world.plan();
    let notice: SendMessage = command(
        steps
            .iter()
            .find(|s| s.key() == key)
            .unwrap_or_else(|| panic!("{:?}", keys(&steps))),
    );
    assert_eq!(notice.delivery, Delivery::Wake);
}

/// A plan covers only its own project's sessions, so another project's closed owner and child on
/// the shared board are planned nothing here.
#[test]
fn another_projects_sessions_on_the_one_board_are_not_planned_here() {
    let mut world = World::with_child();
    for events in [&mut world.owner, &mut world.child] {
        for event in events.iter_mut() {
            if let SessionEvent::SessionMinted(minted) = event {
                minted.project_id = "far-heron".to_string();
            }
        }
    }
    world.owner.push(closed());
    assert!(world.plan().is_empty(), "{:?}", keys(&world.plan()));
}

/// The child's engine bound its native session `native-1`.
fn bound() -> SessionEvent {
    SessionEvent::EngineSessionBound(sessions::EngineSessionBound {
        native_id: "native-1".to_string(),
        transcript_path: String::new(),
        engine_version: String::new(),
        displaced: None,
    })
}

/// The child's `incarnation` ended for `cause`.
fn incarnation_ended(incarnation: u32, cause: &str) -> SessionEvent {
    SessionEvent::IncarnationEnded(sessions::IncarnationEnded {
        incarnation,
        cause: cause.to_string(),
        notice_parent: true,
        ..Default::default()
    })
}

/// A child bound to its engine's session whose first incarnation ended
/// `cause`, its run started and ended elsewhere.
fn ended_child(cause: &str) -> World {
    let mut world = World::with_child();
    world.child.push(bound());
    world.child.push(incarnation_ended(1, cause));
    world.run = vec![
        enqueued(),
        RunEvent::RunEnded(runs::RunEnded {
            cause: runs::EndCause::RunnerLoss,
            exit_code: None,
            detail: String::new(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            exit_status: 0,
            session: String::new(),
            stop_cause: String::new(),
            native_bound: false,
            incarnation: 1,
            unfinished: Vec::new(),
            viewed_trees: Vec::new(),

            unfinished_messages: Vec::new(),
        }),
    ];
    world
}

/// The notice of an ended run is recorded on its owner even when no watch is open, as a wake
/// recorded without waking, to be delivered by the owner's next prompt.
#[test]
fn an_ended_run_is_told_to_an_owner_nobody_watches() {
    let mut world = ended_child("closed");
    world
        .owner
        .retain(|event| !matches!(event, SessionEvent::WatchOpened(_)));
    let told = format!("notice:{CHILD}:1");
    let steps = world.plan();
    let notice: SendMessage = command(steps.iter().find(|s| s.key() == told).unwrap());
    assert_eq!(notice.delivery, Delivery::Wake);
    assert!(notice.record_unwakeable, "recorded without a wake");
}

/// A child whose last incarnation was lost (orphaned) is re-hosted as its next incarnation, keyed
/// by it, with its owner named for a refusal's notice.
#[test]
fn a_child_whose_host_was_lost_is_rehosted_as_its_next_incarnation() {
    let steps = ended_child("orphaned").plan();
    assert_eq!(keys(&steps), [format!("rehost:{CHILD}:2")]);
    let Step::Rehost {
        at, harp, owner, ..
    } = &steps[0]
    else {
        panic!("{steps:?}");
    };
    assert_eq!(
        at,
        &RunAt {
            session: CHILD.to_string(),
            incarnation: 2
        }
    );
    assert_eq!(harp, "kid");
    assert_eq!(owner, &at_owner());
}

/// A child a draining daemon handed over is re-hosted for the cause drain, which the re-host budget
/// never counts, while a lost one's cause is rehost.
#[test]
fn a_child_a_draining_daemon_handed_over_is_rehosted_for_the_cause_drain() {
    let cause_of = |steps: &[Step]| match steps {
        [Step::Rehost { cause, at, .. }] if at.incarnation == 2 => cause.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        cause_of(&ended_child(crate::ENDED_DRAINED).plan()),
        sessions::DRAINED
    );
    assert_eq!(
        cause_of(&ended_child("orphaned").plan()),
        sessions::REHOSTED
    );
    assert_eq!(crate::ENDED_DRAINED, "drained");
}

fn at_owner() -> SessionRef {
    at(OWNER)
}

/// Each incarnation a child's run ended with a real end (exit, failed start, stop) is told once to
/// its open owner, while a re-host continuation or a closed owner is told nothing.
#[test]
fn each_incarnation_a_child_ended_is_told_to_its_owner() {
    for cause in ["runner-exit", "launch-failed", "stopped"] {
        let steps = ended_child(cause).plan();
        let key = format!("notice:{CHILD}:1");
        let Some(found) = steps.iter().find(|s| s.key() == key) else {
            panic!("{cause}: no notice in {:?}", keys(&steps));
        };
        let notice: SendMessage = command(found);
        assert_eq!(notice.text, format!("child kid ended its run 1: {cause}"));
        assert_eq!(notice.delivery, Delivery::Wake, "a watched primary owner");
        let Step::Send(sent) = found else {
            unreachable!()
        };
        assert_eq!(sent.book.cover.as_ref().unwrap().root, Some(root(OWNER)));
    }
    for cause in ["orphaned", "drained", "restarted"] {
        let steps = ended_child(cause).plan();
        assert!(
            !keys(&steps).contains(&format!("notice:{CHILD}:1").as_str()),
            "{cause}: {:?}",
            keys(&steps)
        );
    }
    let mut owner_closed = ended_child("runner-exit");
    owner_closed.owner.push(closed());
    assert!(
        !keys(&owner_closed.plan()).contains(&format!("notice:{CHILD}:1").as_str()),
        "a closed owner is told nothing"
    );
}

/// An unbound child lost with its fresh-start budget spent (its end says to notice the owner) is
/// reported to its owner once, though its cause is `orphaned`; one started fresh (its end does not
/// notice the owner) reports nothing.
#[test]
fn a_spent_budget_unbound_loss_reaches_the_owner_and_a_fresh_start_does_not() {
    let mut spent = World::with_child();
    spent.child.push(incarnation_ended(1, "orphaned"));
    let steps = spent.plan();
    let found = steps
        .iter()
        .find(|s| s.key() == format!("notice:{CHILD}:1"))
        .unwrap_or_else(|| panic!("{:?}", keys(&steps)));
    let notice: SendMessage = command(found);
    assert_eq!(notice.text, "child kid ended its run 1: orphaned");

    let mut fresh = World::with_child();
    fresh
        .child
        .push(SessionEvent::IncarnationEnded(sessions::IncarnationEnded {
            incarnation: 1,
            cause: "orphaned".to_string(),
            notice_parent: false,
            ..Default::default()
        }));
    assert!(
        !keys(&fresh.plan()).contains(&format!("notice:{CHILD}:1").as_str()),
        "a fresh start is no news"
    );
}

/// A child that exited, closed, never bound a native session, owes its next incarnation already, or
/// is a primary is not re-hosted, but a retired stop order does not stop a lost child's re-host.
#[test]
fn a_child_that_exited_closed_or_owes_its_next_is_not_rehosted() {
    let rehosted = |world: World| keys(&world.plan()).iter().any(|k| k.starts_with("rehost:"));
    assert!(!rehosted(ended_child("runner-exit")), "it exited");
    let mut closed_child = ended_child("orphaned");
    closed_child.child.push(closed());
    assert!(!rehosted(closed_child), "closed");
    // Owner 2026-11-15: no stop latch; a retired stop order keeps no lost
    // child from its re-host.
    let mut stopped = ended_child("orphaned");
    stopped.child.push(SessionEvent::StopOrdered(StopOrdered {
        reason: "x".to_string(),
    }));
    assert!(rehosted(stopped), "a retired stop order");
    let mut unbound = World::with_child();
    unbound.child.push(incarnation_ended(1, "orphaned"));
    assert!(!rehosted(unbound), "no native session");
    let mut owed = ended_child("orphaned");
    owed.child
        .push(SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "rehost".to_string(),
            runtime: String::new(),
        }));
    assert!(!rehosted(owed), "its next is owed already");
    let mut primary = World {
        owner: minted("boss", None),
        ..World::default()
    };
    primary.owner.push(bound());
    primary.owner.push(incarnation_ended(1, "orphaned"));
    assert!(!rehosted(primary), "a primary is never re-hosted");
}

/// A run asked to stop stays stopped: a host lost after the request leaves the child ended, neither
/// re-hosted nor restarted.
#[test]
fn a_child_whose_run_was_asked_to_stop_is_not_rehosted_when_its_host_is_lost() {
    let mut stopped = ended_child("orphaned");
    stopped.run.insert(
        1,
        RunEvent::StopRequested(runs::StopRequested {
            reason: "stop".to_string(),
            requester: None,
            cause: String::new(),
        }),
    );
    let steps = stopped.plan();
    assert!(
        !keys(&steps).iter().any(|k| k.starts_with("rehost:")),
        "{steps:?}"
    );
    assert!(
        !keys(&steps).iter().any(|k| k.starts_with("start:")),
        "{steps:?}"
    );
}

/// A stop the daemon recorded to hand a run over or to restart it is no wish for the child to stay
/// ended: its host lost after one, the child is still re-hosted.
#[test]
fn a_run_stopped_to_be_handed_over_or_restarted_is_still_rehosted() {
    for cause in ["drained", "restarted"] {
        let mut handed = ended_child("orphaned");
        handed.run.insert(
            1,
            RunEvent::StopRequested(runs::StopRequested {
                reason: "handed over".to_string(),
                requester: None,
                cause: cause.to_string(),
            }),
        );
        let steps = handed.plan();
        assert!(
            keys(&steps).iter().any(|k| k.starts_with("rehost:")),
            "{cause}: {steps:?}"
        );
    }
}

/// A re-hosted later incarnation starts resuming its own native conversation, while a first start
/// resumes nothing.
#[test]
fn a_later_incarnation_is_started_resuming_its_native_session() {
    let first = World::with_child().plan();
    assert!(matches!(&first[0], Step::Start { resume: None, .. }));
    let mut owed = ended_child("orphaned");
    owed.child
        .push(SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "rehost".to_string(),
            runtime: String::new(),
        }));
    owed.run.clear();
    let steps = owed.plan();
    let Some(Step::Start { at, resume, .. }) =
        steps.iter().find(|s| matches!(s, Step::Start { .. }))
    else {
        panic!("{steps:?}");
    };
    assert_eq!(at.incarnation, 2);
    assert_eq!(resume.as_deref(), Some("native-1"));
}

/// The send of `steps` keyed `key`, or a panic naming every key.
fn sent_keyed<'a>(steps: &'a [Step], key: &str) -> &'a crate::Sent {
    match steps.iter().find(|s| s.key() == key) {
        Some(Step::Send(sent)) => sent,
        _ => panic!("no send {key}: {:?}", keys(steps)),
    }
}

/// A closed owner closes a child in another project through that project's store, planned once by
/// the owner's project.
#[test]
fn a_closed_owner_closes_its_child_in_another_project() {
    let mut world = World::with_child().across();
    world.owner.push(closed());
    let steps = world.plan();
    let key = format!("cascade:{OWNER}:{CHILD}");
    let sent = sent_keyed(&steps, &key);
    assert_eq!(sent.project_id, FAR);
    assert_eq!(sent.book.cover.as_ref().unwrap().root, Some(root(CHILD)));
    let close: CloseSession = command(steps.iter().find(|s| s.key() == key).unwrap());
    assert_eq!(close.cause, "owner-closed");
    assert!(
        !keys(&world.plan_for(FAR)).contains(&key.as_str()),
        "planned once, by the owner's project"
    );
}

/// A closed child in another project is ended on its owner through the owner's project's store, by
/// the child's project's plan alone.
#[test]
fn a_closed_child_in_another_project_is_ended_on_its_owner() {
    let mut world = World::with_child().across();
    world.child.push(closed());
    let key = format!("child-ended:{OWNER}:{CHILD}");
    let steps = world.plan_for(FAR);
    let sent = sent_keyed(&steps, &key);
    assert_eq!(sent.project_id, PROJECT);
    assert_eq!(sent.book.cover.as_ref().unwrap().root, Some(root(OWNER)));
    let end: EndChild = command(steps.iter().find(|s| s.key() == key).unwrap());
    assert_eq!(end.child, Some(far(CHILD)));
    assert!(!keys(&world.plan()).contains(&key.as_str()));
}

/// Each turn a child in another project ended is told to its owner in the owner's project's store
/// by the child's project's plan.
#[test]
fn each_turn_a_child_in_another_project_ended_is_told_to_its_owner() {
    let world = World::with_child().across().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 1,
            native_key: String::new(),
            exit_code: 0,
            message_ids: vec!["m1".to_string()],
            answer: String::new(),
            ..Default::default()
        }),
    ]);
    let key = format!("notice:{CHILD}:1:1");
    let steps = world.plan_for(FAR);
    let sent = sent_keyed(&steps, &key);
    assert_eq!(sent.project_id, PROJECT);
    assert_eq!(sent.book.cover.as_ref().unwrap().root, Some(root(OWNER)));
    let notice: SendMessage = command(steps.iter().find(|s| s.key() == key).unwrap());
    assert_eq!(notice.text, "child kid finished its turn for m1");
    assert_eq!(notice.delivery, Delivery::Wake);
    assert!(!keys(&world.plan()).contains(&key.as_str()));
}

/// A child minted in another project gets no output folder from its owner, since that folder is its
/// own project's to say.
#[test]
fn a_child_in_another_project_is_minted_with_its_output_folder_left_to_its_project() {
    let world = World::launched("port it").across();
    let steps = world.plan();
    let Some(Step::Launch { mint, .. }) = steps.first() else {
        panic!("{:?}", keys(&steps));
    };
    assert_eq!(mint.mint.command.project_id, FAR);
    assert_eq!(mint.mint.command.output_dir, "");
}

// ------------------------------------------ a restart owed (step 10e 2a)
//
// The session decided a restart is owed (`RestartOwed`); the plan holds the
// agent's deliveries while it waits for the Active to Idle edge, and owes the
// resume once the incarnation has ended, however it ended.

/// The child's open incarnation 1 owes a restart, the operator's.
fn restart_owed() -> SessionEvent {
    SessionEvent::RestartOwed(sessions::RestartOwed {
        reason: sessions::RestartReason::Operator,
        incarnation: 1,
        note: String::new(),
    })
}

/// An incarnation the daemon ended for a restart is re-hosted for the cause restart, which the re-
/// host budget never counts.
#[test]
fn a_child_ended_for_a_restart_is_rehosted_for_the_cause_restart() {
    let mut world = ended_child(crate::ENDED_RESTARTED);
    world.child.insert(world.child.len() - 1, restart_owed());
    let steps = world.plan();
    let [Step::Rehost { cause, at, .. }] = &steps[..] else {
        panic!("{:?}", keys(&steps));
    };
    assert_eq!((cause.as_str(), at.incarnation), (sessions::RESTARTED, 2));
    assert_eq!(crate::ENDED_RESTARTED, "restarted");
}

/// An engine exiting on its own with a restart owed does not cancel the restart, which still
/// proceeds beside the exit's notice.
#[test]
fn a_restart_owed_proceeds_when_the_engine_exited_on_its_own() {
    for cause in ["runner-exit", "orphaned", "stopped"] {
        let mut world = ended_child(cause);
        world.child.insert(world.child.len() - 1, restart_owed());
        // The engine's own exit is told to the owner as any exit is; the
        // restart proceeds beside it.
        let steps = world.plan();
        let rehosts: Vec<&Step> = steps
            .iter()
            .filter(|s| matches!(s, Step::Rehost { .. }))
            .collect();
        assert!(
            matches!(&rehosts[..], [Step::Rehost { cause, .. }] if cause == sessions::RESTARTED),
            "{cause}: {:?}",
            keys(&steps)
        );
    }
}

/// An incarnation ended for a restart is not an end to tell the owner, since it continues.
#[test]
fn a_restart_is_no_end_to_tell_the_owner() {
    let mut world = ended_child(crate::ENDED_RESTARTED);
    world.child.insert(world.child.len() - 1, restart_owed());
    assert!(
        !keys(&world.plan()).contains(&format!("notice:{CHILD}:1").as_str()),
        "{:?}",
        keys(&world.plan())
    );
}

/// A restart whose next incarnation is already owed is not re-hosted again and the next incarnation
/// is started resuming.
#[test]
fn a_restart_closed_by_the_next_incarnation_is_not_rehosted_again() {
    let mut world = ended_child(crate::ENDED_RESTARTED);
    world.child.insert(world.child.len() - 1, restart_owed());
    world
        .child
        .push(SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "restart".to_string(),
            runtime: String::new(),
        }));
    world.run.clear();
    let steps = world.plan();
    assert!(
        !keys(&steps).iter().any(|k| k.starts_with("rehost:")),
        "{:?}",
        keys(&steps)
    );
    assert!(steps.iter().any(|s| matches!(
        s,
        Step::Start {
            resume: Some(_),
            ..
        }
    )));
}

/// While a restart waits for the turn in flight a steer still reaches the turn and a wake stays
/// pending for the resumed session.
#[test]
fn a_restart_waiting_for_the_turn_lets_a_steer_through_and_holds_the_rest() {
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)]);
    world.child.push(bound());
    world.child.push(sent("m1", Delivery::Wake, "one"));
    world.child.push(restart_owed());
    world.done.insert(fed_key(1, &["m1"]));
    world.child.push(sent("m2", Delivery::Wake, "two"));
    assert!(world.plan().is_empty(), "{:?}", keys(&world.plan()));
    world.child.push(sent("m3", Delivery::Steer, "stop"));
    assert_eq!(keys(&world.plan()), [deliver_key(1, "m3").as_str()]);
}

/// An idle agent with a restart owed is given no turn for a wake, since the wake goes to the
/// resumed session, and without the restart it is.
#[test]
fn an_idle_agent_with_a_restart_owed_is_given_no_turn() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    world.child.push(bound());
    world.child.push(sent("m1", Delivery::Wake, "go"));
    assert_eq!(keys(&world.plan()), [deliver_key(1, "m1").as_str()]);
    world.child.push(restart_owed());
    assert!(world.plan().is_empty(), "{:?}", keys(&world.plan()));
}

/// Only the end of the current incarnation brings a child back: a lost earlier incarnation with a
/// later one owed is not re-hosted.
#[test]
fn an_end_of_an_earlier_incarnation_does_not_rehost_the_child() {
    let mut world = ended_child("orphaned");
    world
        .child
        .push(SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "rehost".to_string(),
            runtime: String::new(),
        }));
    // The older incarnation's end is told after the later one was owed.
    world.child.push(incarnation_ended(1, "orphaned"));
    assert!(
        keys(&world.plan())
            .iter()
            .all(|k| !k.starts_with("rehost:")),
        "{:?}",
        keys(&world.plan())
    );
}

/// Only a turn queued for a pending message counts as a delivery a draining daemon holds back, not
/// the launch prompt's send and not a re-host.
#[test]
fn only_a_turn_for_a_pending_message_delivers() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    world.child.push(sent("m2", Delivery::Wake, "go"));
    let steps = world.plan();
    assert!(steps[0].delivers(), "send:m2");

    let mut launched = World::launched("port the parser");
    launched.child.extend(minted("kid", Some(OWNER)));
    let steps = launched.plan();
    assert_eq!(keys(&steps)[0], format!("launch:{CHILD}"));
    assert!(!steps[0].delivers(), "the launch prompt is not a delivery");
    let rehost = ended_child("orphaned").plan();
    assert!(!rehost[0].delivers(), "a re-host");
}

/// Only the current incarnation's drain hand-over brings a child back, so a drained earlier
/// incarnation with a later one owed is not re-hosted.
#[test]
fn a_drain_of_an_earlier_incarnation_does_not_rehost_the_child() {
    let mut world = ended_child(crate::ENDED_DRAINED);
    world
        .child
        .push(SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "rehost".to_string(),
            runtime: String::new(),
        }));
    world.child.push(incarnation_ended(1, crate::ENDED_DRAINED));
    assert!(
        keys(&world.plan())
            .iter()
            .all(|k| !k.starts_with("rehost:")),
        "{:?}",
        keys(&world.plan())
    );
}

// ---------------------------------------------------------------- titles

fn prompted_owner() -> World {
    let owner = minted("boss", None);
    let owner_run = vec![
        RunEvent::RunEnqueued(RunEnqueued {
            session: OWNER.to_string(),
            ..match enqueued() {
                RunEvent::RunEnqueued(enqueued) => enqueued,
                _ => unreachable!("an enqueue"),
            }
        }),
        RunEvent::PromptSubmitted(runs::PromptSubmitted {
            prompt_id: "p1".to_string(),
            prompt: "fix the build".to_string(),
            extra: Default::default(),
        }),
    ];
    World {
        owner,
        owner_run,
        ..World::default()
    }
}

/// A session with a prompt and no title gets one title step keyed by session, planned only by its
/// own project.
#[test]
fn plan_hosts_one_title_step_keyed_by_session() {
    let world = prompted_owner();
    let steps = world.plan();
    let [Step::Title { key, owed }] = steps.as_slice() else {
        panic!("one title step: {steps:?}");
    };
    assert_eq!(key, &format!("title-run:{OWNER}::1"));
    assert_eq!(owed.session, OWNER);
    assert_eq!(owed.prompt, "fix the build");
    // Another project's plan does not host it.
    assert!(world.plan_for("far-heron").is_empty());
}

/// A requested retitle is planned under its own key.
#[test]
fn a_retitle_is_planned_under_its_own_key() {
    let mut world = prompted_owner();
    world
        .owner
        .push(SessionEvent::RetitleRequested(sessions::RetitleRequested {
            id: "q1".to_string(),
        }));
    let steps = world.plan();
    assert_eq!(keys(&steps), [format!("title-run:{OWNER}:q1:1")]);
}

/// A title step already taken in this process is not planned again.
#[test]
fn a_title_step_taken_is_not_planned_again() {
    let mut world = prompted_owner();
    world.done.insert(format!("title-run:{OWNER}::1"));
    assert!(world.plan().is_empty());
}

/// A session that has no prompt plans no title step.
#[test]
fn a_session_with_no_prompt_plans_no_title_step() {
    let world = World {
        owner: minted("boss", None),
        ..World::default()
    };
    assert!(world.plan().is_empty());
}

// ------------------------------------------------------- report coalescing

/// A message the child sent its owner, `delivery`, id `id`.
fn report(id: &str, delivery: Delivery, sender: Option<&str>) -> SessionEvent {
    SessionEvent::MessageSent(MessageSent {
        run: 0,
        face: sessions::Face::Driven,
        engine: LOOP_ENGINE.to_string(),
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        sender: sender.map(at),
        in_reply_to: None,
        sender_turn: None,
    })
}

/// A message the child sent in its first incarnation's `turn`, as the daemon
/// stamps it; `None`, as one recorded before the stamp existed.
fn report_in_turn(id: &str, turn: Option<u64>) -> SessionEvent {
    let SessionEvent::MessageSent(sent) = report(id, Delivery::Wake, Some(CHILD)) else {
        unreachable!()
    };
    SessionEvent::MessageSent(MessageSent {
        sender_turn: turn.map(|turn| sessions::SenderTurn {
            incarnation: 1,
            turn,
        }),
        ..sent
    })
}

/// The ids of the owner's pending messages `world` leaves it, after the hold.
fn delivered_to_owner(world: &World) -> Vec<String> {
    let (board, pending) = world.projections();
    let owed = pending.pending(OWNER);
    // As the daemon reads it: the notices the hold waits on, from the board,
    // then which of them the owner's stream holds, from the pending messages.
    let told = crate::awaited_notices(&board, OWNER)
        .into_iter()
        .filter(|key| pending.has_sent(OWNER, key))
        .collect();
    crate::unheld(&board, OWNER, &owed, &told)
        .into_iter()
        .map(|message| message.message_id)
        .collect()
}

fn ids_of(of: &[&str]) -> Vec<String> {
    of.iter().map(ToString::to_string).collect()
}

fn child_working(events: Vec<SessionEvent>) -> World {
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake)]);
    world.owner.extend(events);
    world
}

/// A child's wake to its owner is recorded at send but held back while the child's turn is in
/// flight, so the owner reads it with the turn's outcome.
#[test]
fn a_childs_wake_to_its_owner_is_held_while_its_turn_is_in_flight() {
    let world = child_working(vec![report("r1", Delivery::Wake, Some(CHILD))]);
    assert_eq!(delivered_to_owner(&world), Vec::<String>::new());
}

/// The child's turn 1, for `m1`, completed.
fn child_finished() -> World {
    World::with_child().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 1,
            message_ids: ids_of(&["m1"]),
            ..Default::default()
        }),
    ])
}

/// The key of the notice of the child's turn `turn` of its first run.
fn turn_notice_key(turn: u64) -> String {
    format!("{}{CHILD}:1:{turn}", crate::NOTICE_PREFIX)
}

/// The turn's end and its notice release the held reports to the owner in the order sent, with the
/// notice.
#[test]
fn the_turns_notice_releases_the_held_reports_in_the_order_sent() {
    let mut world = child_finished();
    world.owner.extend([
        report("r1", Delivery::Wake, Some(CHILD)),
        report("r2", Delivery::Wake, Some(CHILD)),
        report(&turn_notice_key(1), Delivery::Wake, None),
    ]);
    assert_eq!(
        delivered_to_owner(&world),
        ids_of(&["r1", "r2", &turn_notice_key(1)])
    );
}

/// A report stays held between its turn's end and the recording of that turn's notice, so the owner
/// is not woken twice for one child event.
#[test]
fn a_report_waits_for_its_turns_notice_after_the_turn_ends() {
    let mut world = child_finished();
    world.owner.push(report("r1", Delivery::Wake, Some(CHILD)));
    assert_eq!(delivered_to_owner(&world), Vec::<String>::new());
}

/// The hold waits only on a notice the plan owes, so a turn its own owner cut releases the report
/// at its end.
#[test]
fn a_turn_its_owner_interrupted_releases_the_report_at_its_end() {
    let cut = RunEvent::TurnInterrupted(runs::TurnInterrupted {
        turn: 1,
        message_ids: ids_of(&["m1"]),
        cause: crate::plan::INTERRUPTED.to_string(),
        requester: Some(runs::Requester {
            project_id: PROJECT.to_string(),
            session: OWNER.to_string(),
        }),
        output: String::new(),
        harp: String::new(),
        owner: None,
        session: String::new(),
        engine: String::new(),
    });
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake), cut]);
    world.owner.push(report("r1", Delivery::Wake, Some(CHILD)));
    assert_eq!(delivered_to_owner(&world), ids_of(&["r1"]));
}

/// The notice the hold waits on is exactly the one the plan sends, so the hold cannot wait on a key
/// nothing will record.
#[test]
fn the_awaited_notice_is_the_one_the_plan_sends() {
    let world = child_finished();
    let (board, _) = world.projections();
    let awaited = crate::awaited_notices(&board, OWNER);
    assert_eq!(awaited, [turn_notice_key(1)]);
    assert!(keys(&world.plan()).contains(&awaited[0].as_str()));
}

/// A failed turn, or a closed child with its turn open, delivers its held reports instead of
/// holding them.
#[test]
fn an_abnormal_end_still_delivers_the_held_reports() {
    let failed = RunEvent::TurnFailedRecorded(TurnFailedRecorded {
        turn: 1,
        class: TurnFailureClass::EngineError,
        detail: "boom".to_string(),
        message_ids: ids_of(&["m1"]),
        harp: String::new(),
        owner: None,
        session: String::new(),
        engine: String::new(),
    });
    let mut world = World::with_child().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        failed,
    ]);
    world.owner.extend([
        report("r1", Delivery::Wake, Some(CHILD)),
        report(&turn_notice_key(1), Delivery::Wake, None),
    ]);
    assert_eq!(
        delivered_to_owner(&world),
        ids_of(&["r1", &turn_notice_key(1)])
    );
    // The run was lost with its turn open.
    let mut lost = child_working(vec![report("r1", Delivery::Wake, Some(CHILD))]);
    lost.child.push(closed());
    assert_eq!(delivered_to_owner(&lost), ids_of(&["r1"]), "a closed child");
}

/// An urgent, steer or interrupt from the child is the escape and is delivered at once even mid-
/// turn, while a wake stays held.
#[test]
fn an_urgent_steer_or_interrupt_from_the_child_bypasses_the_hold() {
    let world = child_working(vec![
        report("u", Delivery::Urgent, Some(CHILD)),
        report("s", Delivery::Steer, Some(CHILD)),
        report("i", Delivery::Interrupt, Some(CHILD)),
        report("w", Delivery::Wake, Some(CHILD)),
    ]);
    assert_eq!(delivered_to_owner(&world), ids_of(&["u", "s", "i"]));
}

/// Only a child's wakes to its own owner are held; the user's and another session's reach the owner
/// at once.
#[test]
fn only_a_childs_wake_to_its_own_owner_is_held() {
    let world = child_working(vec![
        report("user", Delivery::Wake, None),
        report(
            "sibling",
            Delivery::Wake,
            Some("0d0d0d0d-0d0d-0d0d-0d0d-0d0d0d0d0d0d"),
        ),
        report("held", Delivery::Wake, Some(CHILD)),
    ]);
    assert_eq!(delivered_to_owner(&world), ids_of(&["user", "sibling"]));
}

/// An admitted child is minted from its own stream's launch, taking its root and depth from the
/// owner's admission and its name, engine and title from the launch.
#[test]
fn an_admitted_child_is_minted_from_its_own_launch() {
    let world = World::admitted("port it");
    let steps = world.plan();
    assert_eq!(keys(&steps), [format!("mint:{OWNER}:{CHILD}")]);
    let Step::Launch { mint, .. } = &steps[0] else {
        panic!("a launch step, got {steps:?}");
    };
    let command = &mint.mint.command;
    assert_eq!(command.harp, "kid");
    assert_eq!(command.project_dir, "/work");
    assert_eq!(command.depth, 1);
    assert_eq!(command.owner, Some(at(OWNER)));
    assert_eq!(command.title.as_deref(), Some("a title"));
}

/// An admission whose launch is not folded yet mints nothing.
#[test]
fn an_admitted_child_with_no_launch_folded_is_not_minted() {
    let mut world = World::admitted("port it");
    world.child.clear();
    assert!(world.plan().is_empty());
}

/// Once minted, an admitted child's first task is sent as its launch's prompt.
#[test]
fn a_minted_admitted_childs_first_task_is_its_launchs_prompt() {
    let mut world = World::admitted("port it");
    world.child.extend(minted("kid", Some(OWNER)));
    let steps = world.plan();
    let sent: Vec<_> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Send(sent) => Some(sent.key.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [format!("launch:{CHILD}")]);
}

/// A child on the engine a runner hosts is claimed and minted by the policies, not by the plan,
/// whether its launch rode its owner's stream or its own.
#[test]
fn a_runner_hosted_child_is_not_launched_by_the_plan() {
    assert!(World::launched("port it").on_runner().plan().is_empty());
    assert!(World::admitted("port it").on_runner().plan().is_empty());
}

/// A closed owner's close of a runner-hosted child is the cascade policy's: the plan sends none
/// (and tells the owner nothing of that child's end), while a child on another engine is closed
/// by the plan as ever.
#[test]
fn a_closed_owner_does_not_close_its_runner_hosted_child_by_the_plan() {
    let cascades = |world: &World| {
        keys(&world.plan())
            .iter()
            .filter(|key| key.starts_with("cascade:"))
            .count()
    };
    let mut loop_hosted = World::with_child();
    loop_hosted.owner.push(closed());
    assert_eq!(cascades(&loop_hosted), 1);
    let mut runner_hosted = World::with_child().on_runner();
    runner_hosted.owner.push(closed());
    assert_eq!(cascades(&runner_hosted), 0);
}

/// The turn ends of a runner-hosted child are told by the owner-notice policy: the plan sends none.
#[test]
fn a_runner_hosted_childs_turn_ends_are_not_told_by_the_plan() {
    let world = World::with_child().on_runner().hosting(vec![
        enqueued(),
        queued(&["m1"], TurnDelivery::Wake),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 1,
            message_ids: vec!["m1".to_string()],
            ..Default::default()
        }),
    ]);
    assert!(
        !keys(&world.plan())
            .iter()
            .any(|key| key.starts_with("notice:")),
        "{:?}",
        world.plan()
    );
}

// ------------------------------------------------- notices of a turn that replied

/// A child's finished turn 1, the owner's stream holding what the child sent
/// it `sent`.
fn finished_having_sent(sent: Vec<SessionEvent>) -> World {
    let mut world = child_finished();
    world.owner.extend(sent);
    world
}

/// The keys of the notices the plan sends the owner.
fn notice_keys(world: &World) -> Vec<String> {
    keys(&world.plan())
        .into_iter()
        .filter(|key| key.starts_with(crate::NOTICE_PREFIX))
        .map(ToString::to_string)
        .collect()
}

/// A turn that sent its owner a message tells it nothing more: no notice is
/// sent, and the hold on the child's reports does not wait for one.
#[test]
fn a_turn_that_replied_to_its_owner_gets_no_notice() {
    let world = finished_having_sent(vec![report_in_turn("r1", Some(1))]);
    assert_eq!(notice_keys(&world), Vec::<String>::new());
    let (board, _) = world.projections();
    assert_eq!(
        crate::awaited_notices(&board, OWNER),
        Vec::<String>::new(),
        "the hold waits on no notice that will never be sent"
    );
    assert_eq!(delivered_to_owner(&world), ids_of(&["r1"]));
}

/// A turn that sent its owner nothing is the silence the notice exists to
/// tell: it is sent as a wake, under the turn's key.
#[test]
fn a_silent_turn_gets_a_waking_notice() {
    let world = finished_having_sent(Vec::new());
    assert_eq!(notice_keys(&world), [turn_notice_key(1)]);
    let steps = world.plan();
    let notice: SendMessage = command(
        steps
            .iter()
            .find(|step| step.key() == turn_notice_key(1))
            .unwrap(),
    );
    assert_eq!(notice.delivery, Delivery::Wake);
    assert_eq!(notice.text, "child kid finished its turn for m1");
}

/// A message the child sent in an earlier turn does not speak for this one.
#[test]
fn a_reply_of_another_turn_does_not_silence_this_turns_notice() {
    let world = finished_having_sent(vec![report_in_turn("r0", Some(7))]);
    assert_eq!(notice_keys(&world), [turn_notice_key(1)]);
}

/// A turn whose messages went only to other sessions told its owner nothing.
#[test]
fn a_turn_that_sent_only_to_other_sessions_still_gets_a_notice() {
    let mut world = child_finished();
    world.other.push(report_in_turn("o1", Some(1)));
    assert_eq!(notice_keys(&world), [turn_notice_key(1)]);
}

/// A message recorded before the daemon stamped turns names none, so it
/// cannot show the turn replied: the notice wakes, as it always did.
#[test]
fn an_unstamped_message_leaves_the_notice_waking() {
    let world = finished_having_sent(vec![report_in_turn("old", None)]);
    assert_eq!(notice_keys(&world), [turn_notice_key(1)]);
    assert_eq!(
        crate::awaited_notices(&world.projections().0, OWNER),
        [turn_notice_key(1)]
    );
}

/// The notice a silent turn owes keeps its key across plans, so a resend of
/// it is one the owner's session records once.
#[test]
fn a_silent_turns_notice_keeps_its_key_when_planned_again() {
    let world = child_finished();
    assert_eq!(notice_keys(&world), notice_keys(&world));
    let mut done = child_finished();
    done.done.insert(turn_notice_key(1));
    assert_eq!(notice_keys(&done), Vec::<String>::new());
}
