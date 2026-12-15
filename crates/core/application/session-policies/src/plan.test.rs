//! The daemon's plan (D28 S-d, S-e): from owed state, each step keyed, none
//! twice in one process.

use std::collections::BTreeSet;

use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage};
use angzarr_embedded::{Any, Payload, Timestamp};
use daemon_board::{run_text, Board};
use pending_messages::Pending;
use runs::{
    run_root, RunEnqueued, RunEvent, RunMode, TurnCompletedRecorded, TurnDelivery,
    TurnFailedRecorded, TurnFailureClass, TurnQueued, RUN_DOMAIN,
};
use sessions::{
    AgentLaunch, AgentLaunched, ChildAdmitted, Delivery, EndChild, IncarnationOwed, MessageSent,
    Origin, SendMessage, SessionClosed, SessionEvent, SessionMinted, SessionRef, StopOrdered,
    SESSION_DOMAIN,
};

use crate::{plan, RunAt, Scene, Step, StuckLetter};

/// The engine the tests' children run on.
const ENGINE: &str = "claude-code";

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
            sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
            body: Some(event_page::Body::Event(any)),
            meta: None,
        })
        .collect();
    EventBook {
        cover: Some(Cover {
            aggregate: domain.to_string(),
            root: Some(root),
            edition: None,
        }),
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(pages.len() as u64)),
        pages,
        snapshot: None,
    }
}

fn minted(harp: &str, owner: Option<&str>) -> Vec<SessionEvent> {
    vec![
        SessionEvent::SessionMinted(SessionMinted {
            harp: harp.to_string(),
            project_id: PROJECT.to_string(),
            project_dir: "/work".to_string(),
            output_dir: "/work/out".to_string(),
            engine: ENGINE.to_string(),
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
        engine: ENGINE.to_string(),
        message_id: id.to_string(),
        delivery,
        text: text.to_string(),
        sender: None,
        in_reply_to: None,
        sender_turn: None,
        settled: false,
        requested: None,
    })
}

fn closed() -> SessionEvent {
    SessionEvent::SessionClosed(SessionClosed {
        cause: "done".to_string(),
        requester: None,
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
    /// The dead letters the store keeps.
    letters: Vec<StuckLetter>,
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
                    engine: ENGINE.to_string(),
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
        let (board, _) = self.projections();
        let hosted: BTreeSet<String> = match self.hosted {
            true => [run_text(CHILD, 1)].into(),
            false => BTreeSet::new(),
        };
        plan(&Scene {
            project_id: project,
            board: &board,
            hosted: &hosted,
            done: &self.done,
            now: Timestamp::default(),
            letters: &self.letters,
        })
    }
}

/// A watch of the session opened: it can be woken (the terminal wake).
fn watched() -> SessionEvent {
    SessionEvent::WatchOpened(sessions::WatchOpened {
        watcher: "mcp".to_string(),
    })
}

fn keys(steps: &[Step]) -> Vec<&str> {
    steps.iter().map(Step::key).collect()
}

fn command_book(sent: &crate::Sent) -> &angzarr_embedded::v1::CommandBook {
    let run_ports::Book::Command(book) = &sent.book else {
        panic!("not a command: {sent:?}");
    };
    book
}

fn command<
    M: angzarr_embedded::markup::DomainMessage + TryFrom<M::Wire, Error = angzarr_embedded::WireError>,
>(
    step: &Step,
) -> M {
    let Step::Send(sent) = step else {
        panic!("not a send: {step:?}");
    };
    let run_ports::Book::Command(book) = &sent.book else {
        panic!("not a command: {step:?}");
    };
    let payload = book
        .page
        .as_ref()
        .and_then(|page| page.payload.as_ref())
        .unwrap();
    angzarr_embedded::decode_as::<M::Wire, M>(payload).unwrap()
}

fn child_run() -> RunAt {
    RunAt {
        session: CHILD.to_string(),
        incarnation: 1,
    }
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
        command_book(sent).page.as_ref().unwrap().command_id,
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
        ("kid", ENGINE, "/work")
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
    assert_eq!(
        command_book(sent).cover.as_ref().unwrap().root,
        Some(root(OWNER))
    );
    let end: EndChild = command(steps.iter().find(|s| s.key() == key).unwrap());
    assert_eq!(end.child, Some(far(CHILD)));
    assert!(!keys(&world.plan()).contains(&key.as_str()));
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
        engine: ENGINE.to_string(),
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        sender: sender.map(at),
        in_reply_to: None,
        sender_turn: None,
        settled: false,
        requested: None,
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
    format!(
        "{}{CHILD}:{}:{turn}",
        crate::NOTICE_PREFIX,
        run_text(CHILD, 1)
    )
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
        incarnation: 0,
    });
    let mut world =
        World::with_child().hosting(vec![enqueued(), queued(&["m1"], TurnDelivery::Wake), cut]);
    world.owner.push(report("r1", Delivery::Wake, Some(CHILD)));
    assert_eq!(delivered_to_owner(&world), ids_of(&["r1"]));
}

// ------------------------------------------------- notices of a turn that replied

/// A child's finished turn 1, the owner's stream holding what the child sent
/// it `sent`.
fn finished_having_sent(sent: Vec<SessionEvent>) -> World {
    let mut world = child_finished();
    world.owner.extend(sent);
    world
}

/// A turn that sent its owner a message owes it no notice (its session
/// records none), so the hold on the child's reports does not wait for one.
#[test]
fn the_hold_does_not_wait_for_the_notice_of_a_turn_that_replied() {
    let world = finished_having_sent(vec![report_in_turn("r1", Some(1))]);
    assert_eq!(delivered_to_owner(&world), ids_of(&["r1"]));
}

/// A message of another turn, or one recorded before turns were stamped, does
/// not show this turn replied: its report still waits for the turn's notice.
#[test]
fn the_hold_still_waits_when_the_reply_is_of_another_turn_or_unstamped() {
    for sent in [report_in_turn("r1", Some(7)), report_in_turn("r1", None)] {
        let world = finished_having_sent(vec![sent]);
        assert_eq!(delivered_to_owner(&world), Vec::<String>::new());
    }
}

/// A turn that sent only to another session told its owner nothing: the
/// owner's held report is the child's and stamped for no turn of it.
#[test]
fn a_message_to_another_session_does_not_release_the_hold() {
    let mut world = finished_having_sent(vec![report_in_turn("r0", None)]);
    world.other.push(report_in_turn("o1", Some(1)));
    assert_eq!(delivered_to_owner(&world), Vec::<String>::new());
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
        incarnation: 0,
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

/// A dead letter about a session stream.
fn letter_on(aggregate: &str, root: &str) -> StuckLetter {
    StuckLetter {
        aggregate: aggregate.to_string(),
        root: root.to_string(),
        at: "seq:3".to_string(),
        component: "session-index".to_string(),
        why: "ANGZARR_REASON_UNHANDLED_HANDLER_ERROR".to_string(),
    }
}

/// A dead letter on a child's session stream is told to its owner as a keyed wake from the
/// daemon (a `notice:` id, so the model is told it is not the user's), naming the child, the
/// component and the reason, and once taken it is not planned again.
#[test]
fn a_dead_letter_on_a_child_is_told_to_its_owner_once() {
    let mut world = World::with_child();
    world.letters = vec![letter_on(SESSION_DOMAIN, CHILD)];
    let steps = world.plan();
    let key = format!("notice:stuck:letter:sessions/{CHILD}:seq:3:session-index");
    let told: Vec<&Step> = steps.iter().filter(|s| s.key() == key).collect();
    assert_eq!(told.len(), 1, "{:?}", keys(&steps));
    assert!(crate::is_daemon_message(&key));
    let notice: SendMessage = command(told[0]);
    assert_eq!(notice.message_id, key);
    assert_eq!(notice.delivery, Delivery::Wake);
    for said in [
        "kid",
        "session-index",
        "ANGZARR_REASON_UNHANDLED_HANDLER_ERROR",
    ] {
        assert!(notice.text.contains(said), "{said}: {}", notice.text);
    }
    let Step::Send(sent) = told[0] else { panic!() };
    assert_eq!(
        sent.message(),
        Some((OWNER.to_string(), key.clone())),
        "it is sent to the owner's stream"
    );
    world.done.insert(key.clone());
    assert!(!keys(&world.plan()).contains(&key.as_str()));
}

/// A dead letter on a child's run stream is told to the owner of the run's session.
#[test]
fn a_dead_letter_on_a_childs_run_is_told_to_the_owner() {
    let mut world = World::with_child().hosting(vec![enqueued()]);
    let run = run_text(CHILD, 1);
    world.letters = vec![letter_on(RUN_DOMAIN, &run)];
    let steps = world.plan();
    let key = format!("notice:stuck:letter:runs/{run}:seq:3:session-index");
    assert!(keys(&steps).contains(&key.as_str()), "{:?}", keys(&steps));
}

/// A session with no owner has no one to tell (doctor reports it), and neither has a letter of
/// another aggregate or of a stream the board does not hold.
#[test]
fn a_dead_letter_with_no_owner_to_tell_plans_nothing() {
    let mut world = World::with_child();
    world.letters = vec![
        letter_on(SESSION_DOMAIN, OWNER),
        letter_on("trust", CHILD),
        letter_on(SESSION_DOMAIN, OTHER),
    ];
    assert!(
        !keys(&world.plan()).iter().any(|k| k.contains("stuck")),
        "{:?}",
        keys(&world.plan())
    );
}

/// A closed owner is told nothing, as for the other notices.
#[test]
fn a_closed_owner_is_not_told_of_a_dead_letter() {
    let mut world = World::with_child();
    world.owner.push(closed());
    world.letters = vec![letter_on(SESSION_DOMAIN, CHILD)];
    assert!(!keys(&world.plan()).iter().any(|k| k.contains("stuck")));
}
