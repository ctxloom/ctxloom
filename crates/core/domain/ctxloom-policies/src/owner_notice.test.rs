//! The owner-notice policy: unit tests of what an ended incarnation owes, and
//! one end-to-end run over an in-memory store.

use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{
    command_page, event_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid,
};
use angzarr_embedded::{
    Any, CommandBookExt as _, Kernel, OnRetryable, Payload, Registry, StreamRef,
};
use runs::{
    run_root, CredentialEvidence, EnqueueRun, QueueTurn, RecordTurnCompleted, RunAggregate,
    RunCommand, RunEvent, RunMode, TurnCompletedRecorded, TurnDelivery, TurnFailedRecorded,
    TurnFailureClass, TurnInterrupted, RUN_DOMAIN,
};
use sessions::{
    Delivery, IncarnationEnded, MintSession, Origin, RecordIncarnationEnded, SendMessage,
    SessionAggregate, SessionCommand, SessionEvent, SessionRef, SESSION_DOMAIN,
};

const CHILD_BYTES: [u8; 16] = [7; 16];
const OWNER_BYTES: [u8; 16] = [9; 16];

fn root(bytes: [u8; 16]) -> Uuid {
    Uuid::from_bytes(bytes)
}

fn cover(bytes: [u8; 16]) -> Cover {
    Cover {
        domain: SESSION_DOMAIN.to_string(),
        root: Some(root(bytes)),
        edition: None,
    }
}

fn owner_ref() -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: root(OWNER_BYTES).to_string(),
    }
}

fn ended(cause: &str, notice_parent: bool, owner: Option<SessionRef>) -> IncarnationEnded {
    IncarnationEnded {
        incarnation: 2,
        cause: cause.to_string(),
        notice_parent,
        harp: "amber-swift-owl".to_string(),
        owner,
        engine: "claude-code".to_string(),
        closed_by: None,
    }
}

/// An owned child's ended run owes its owner a wake, keyed by the child and
/// the incarnation, worded as the daemon's own notice was.
#[test]
fn test_ended_run_of_owned_child_owes_the_owner_a_keyed_wake() {
    let (to, message) =
        super::notice("child-1", &ended("exited", true, Some(owner_ref()))).unwrap();
    assert_eq!(to, root(OWNER_BYTES));
    assert_eq!(message.message_id, "notice:child-1:2");
    assert_eq!(
        message.text,
        "child amber-swift-owl ended its run 2: exited"
    );
    assert_eq!(message.delivery, Delivery::Wake);
    assert!(message.record_unwakeable);
    assert!(message.requester.is_none());
}

/// The notice is a function of the event alone, so a replay builds the same
/// message id, which the session dedupes.
#[test]
fn test_notice_is_deterministic_for_the_same_event() {
    let event = ended("exited", true, Some(owner_ref()));
    assert_eq!(
        super::notice("child-1", &event).unwrap().1.message_id,
        super::notice("child-1", &event).unwrap().1.message_id
    );
}

/// A top-level session, a reaped end (`notice_parent` false) and the causes a
/// re-host continues tell no owner anything.
#[test]
fn test_ends_that_tell_the_owner_nothing_owe_no_notice() {
    assert!(super::notice("c", &ended("exited", true, None)).is_none());
    assert!(super::notice("c", &ended("exited", false, Some(owner_ref()))).is_none());
    for cause in ["orphaned", "drained", "restarted"] {
        assert!(super::notice("c", &ended(cause, true, Some(owner_ref()))).is_none());
    }
}

/// A child its own owner closed tells that owner nothing; one closed by
/// someone else, or by the user, still does.
#[test]
fn test_close_by_the_owner_itself_owes_no_notice() {
    let closed_by = |by: Option<SessionRef>| IncarnationEnded {
        closed_by: by,
        ..ended("closed", true, Some(owner_ref()))
    };
    assert!(super::notice("c", &closed_by(Some(owner_ref()))).is_none());
    assert!(super::notice("c", &closed_by(None)).is_some());
    let other = SessionRef {
        project_id: "calm-otter".to_string(),
        session: root([3; 16]).to_string(),
    };
    assert!(super::notice("c", &closed_by(Some(other))).is_some());
}

/// An owner that is not a session id has no stream to address.
#[test]
fn test_owner_with_a_malformed_id_owes_no_notice() {
    let bad = SessionRef {
        project_id: "p".to_string(),
        session: "not-a-uuid".to_string(),
    };
    assert!(super::notice("c", &ended("exited", true, Some(bad))).is_none());
}

/// `register` puts the owner-notice policy on the registry.
#[test]
fn test_register_adds_the_owner_notice_policy() {
    let mut registry = Registry::new();
    super::register(&mut registry);
    assert!(registry
        .catalog()
        .policy_names()
        .any(|name| name == "ctxloom-policies::owner_notice"));
}

struct World {
    registry: Registry,
    store: MemoryStore,
    samples: Samples,
}

impl World {
    fn new() -> World {
        let mut registry = Registry::new();
        registry
            .aggregate::<SessionAggregate>(SessionAggregate::default)
            .unwrap()
            .aggregate::<RunAggregate>(RunAggregate::default)
            .unwrap();
        super::register(&mut registry);
        World {
            registry,
            store: MemoryStore::new(),
            samples: Samples::starting_at(100),
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn handle(&mut self, book: CommandBook) {
        let sampled = self.samples.next_sample();
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        ready(kernel.handle::<SessionAggregate, _>(&self.store, book, &sampled))
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    fn mint(&mut self, bytes: [u8; 16], owner: Option<SessionRef>) {
        let command = MintSession {
            harp: "amber-swift-owl".to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work/proj".to_string(),
            output_dir: "/home/Documents/ctxloom/proj/amber-swift-owl".to_string(),
            engine: "claude-code".to_string(),
            origin: Origin::Session,
            started_at: None,
            depth: u32::from(owner.is_some()),
            owner,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        };
        self.handle(CommandBook::command_of(
            cover(bytes),
            &SessionCommand::from(command),
        ));
    }

    fn end_child_run(&mut self) {
        let fact = RecordIncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
            unfinished: Vec::new(),

            unfinished_messages: Vec::new(),
        };
        self.handle(CommandBook {
            cover: Some(cover(CHILD_BYTES)),
            page: Some(CommandPage {
                body: Some(command_page::Body::Fact(Fact {
                    payload: Some(Any::from_msg(&fact.to_wire()).unwrap()),
                    origin: Some(FactOrigin {
                        external_id: "inc:1:end".to_string(),
                        description: String::new(),
                    }),
                })),
                ..CommandPage::default()
            }),
        });
    }

    fn owner_events(&self) -> Vec<SessionEvent> {
        let cover = cover(OWNER_BYTES);
        let stream = StreamRef::try_from(&cover).unwrap();
        ready(angzarr_embedded::EventStore::read(
            &self.store,
            stream,
            0,
            None,
        ))
        .unwrap()
        .pages
        .iter()
        .map(|page| match &page.body {
            Some(event_page::Body::Event(event)) => SessionEvent::from_any(event).unwrap(),
            other => panic!("not a domain event: {other:?}"),
        })
        .collect()
    }

    fn notices(&self) -> Vec<sessions::MessageSent> {
        self.owner_events()
            .into_iter()
            .filter_map(|event| match event {
                SessionEvent::MessageSent(sent) => Some(sent),
                _ => None,
            })
            .collect()
    }
}

/// A child's run ending records one `MessageSent` on its owner's stream, and
/// sending the same notice again under another command id records no second:
/// a replay never tells the owner's LLM twice.
#[test]
fn test_child_run_end_tells_the_owner_once_even_when_resent() {
    let mut world = World::new();
    world.mint(OWNER_BYTES, None);
    world.mint(CHILD_BYTES, Some(owner_ref()));
    world.end_child_run();
    let sent = world.notices();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let id = format!("notice:{}:1", root(CHILD_BYTES));
    assert_eq!(sent[0].message_id, id);
    assert!(sent[0]
        .text
        .starts_with("child amber-swift-owl ended its run 1"));

    world.handle(CommandBook::command_of(
        cover(OWNER_BYTES),
        &SessionCommand::from(SendMessage {
            message_id: id,
            delivery: Delivery::Wake,
            text: sent[0].text.clone(),
            requester: None,
            in_reply_to: None,
            record_unwakeable: true,
            sender_turn: None,
            notice_of: None,
        }),
    ));
    assert_eq!(world.notices().len(), 1);
}

const HARP: &str = "amber-swift-owl";

/// The owner as the run's events name it: the runs domain's type for the
/// shared session reference.
fn run_owner() -> runs::Requester {
    runs::Requester {
        project_id: "calm-otter".to_string(),
        session: root(OWNER_BYTES).to_string(),
    }
}

fn child() -> String {
    root(CHILD_BYTES).to_string()
}

fn run_cover() -> Cover {
    Cover {
        domain: RUN_DOMAIN.to_string(),
        root: Some(run_root(&child(), 1)),
        edition: None,
    }
}

fn completed(owner: Option<runs::Requester>, ids: &[&str]) -> RunEvent {
    RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
        turn: 4,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        session: child(),
        owner,
        harp: HARP.to_string(),
        incarnation: 2,
        ..Default::default()
    })
}

fn interrupted(cause: &str, requester: Option<runs::Requester>) -> RunEvent {
    RunEvent::TurnInterrupted(TurnInterrupted {
        turn: 4,
        message_ids: vec!["m1".to_string()],
        requester,
        cause: cause.to_string(),
        output: String::new(),
        session: child(),
        owner: Some(run_owner()),
        harp: HARP.to_string(),
        engine: "claude-code".to_string(),
        incarnation: 0,
    })
}

/// A completed turn tells the owner the messages it finished, keyed by the
/// child, the run and the turn, worded as the daemon's turn notice was.
#[test]
fn test_completed_turn_tells_the_owner_what_it_finished() {
    let (to, message) =
        super::turn_notice("run-1", &completed(Some(run_owner()), &["m1", "m2"])).unwrap();
    assert_eq!(to, root(OWNER_BYTES));
    assert_eq!(message.message_id, format!("notice:{}:run-1:4", child()));
    assert_eq!(
        message.text,
        "child amber-swift-owl finished its turn for m1, m2"
    );
    assert_eq!(message.delivery, Delivery::Wake);
    assert!(message.record_unwakeable);
}

/// A turn's notice names the turn it tells of (the child, its run's
/// incarnation and the turn), whether the turn completed, failed or was cut,
/// so the owner's session can record it as nothing when that turn already
/// sent it a message.
#[test]
fn test_a_turns_notice_names_the_turn_it_tells_of() {
    let named = sessions::ChildTurn {
        session: child(),
        incarnation: 2,
        turn: 4,
    };
    let (_, done) = super::turn_notice("run-1", &completed(Some(run_owner()), &["m1"])).unwrap();
    assert_eq!(done.notice_of, Some(named.clone()));
    let cut = interrupted("interrupted", None);
    let RunEvent::TurnInterrupted(mut cut) = cut else {
        unreachable!()
    };
    cut.incarnation = 2;
    let (_, told) = super::turn_notice("run-1", &RunEvent::TurnInterrupted(cut)).unwrap();
    assert_eq!(told.notice_of, Some(named));
}

/// A run's end names no turn.
#[test]
fn test_a_runs_end_names_no_turn() {
    let ended = ended("closed", true, Some(owner_ref()));
    let (_, told) = super::notice(&child(), &ended).unwrap();
    assert_eq!(told.notice_of, None);
}

/// A failed turn is told as failed.
#[test]
fn test_failed_turn_tells_the_owner_it_failed() {
    let failed = RunEvent::TurnFailedRecorded(TurnFailedRecorded {
        turn: 2,
        class: TurnFailureClass::EngineError,
        detail: String::new(),
        message_ids: vec!["m1".to_string()],
        session: child(),
        owner: Some(run_owner()),
        harp: HARP.to_string(),
        engine: "claude-code".to_string(),
        incarnation: 0,
    });
    let (_, message) = super::turn_notice("run-1", &failed).unwrap();
    assert_eq!(message.text, "child amber-swift-owl failed its turn for m1");
    assert_eq!(message.message_id, format!("notice:{}:run-1:2", child()));
}

/// A turn with no owner (a top-level session) or no message it was given tells
/// nobody anything, and an event that is no turn's end owes nothing.
#[test]
fn test_turns_that_tell_the_owner_nothing_owe_no_notice() {
    assert!(super::turn_notice("r", &completed(None, &["m1"])).is_none());
    assert!(super::turn_notice("r", &completed(Some(run_owner()), &[])).is_none());
    let queued = RunEvent::TurnFed(runs::TurnFed::default());
    assert!(super::turn_notice("r", &queued).is_none());
}

/// Someone else's interrupt is told, naming who; the user's is told as the
/// user's; the owner's own interrupt and the run's stop tell nothing.
#[test]
fn test_interrupted_turn_is_told_only_when_someone_else_cut_it() {
    let other = runs::Requester {
        project_id: "calm-otter".to_string(),
        session: root([3; 16]).to_string(),
    };
    let (_, by_other) =
        super::turn_notice("r", &interrupted("interrupted", Some(other.clone()))).unwrap();
    assert_eq!(
        by_other.text,
        format!(
            "child amber-swift-owl's turn was interrupted by {}",
            other.session
        )
    );
    let (_, by_user) = super::turn_notice("r", &interrupted("interrupted", None)).unwrap();
    assert_eq!(
        by_user.text,
        "child amber-swift-owl's turn was interrupted by the user"
    );
    assert!(super::turn_notice("r", &interrupted("interrupted", Some(run_owner()))).is_none());
    for cause in ["closed", "stopped", "drained"] {
        assert!(super::turn_notice("r", &interrupted(cause, None)).is_none());
    }
}

impl World {
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn run_cmd(&mut self, command: impl Into<RunCommand>) {
        let sampled = self.samples.next_sample();
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let book = CommandBook::command_of(run_cover(), &command.into());
        ready(kernel.handle::<RunAggregate, _>(&self.store, book, &sampled))
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn run_fact(&mut self, fact: impl DomainMessage, external_id: &str) {
        let sampled = self.samples.next_sample();
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let book = CommandBook {
            cover: Some(run_cover()),
            page: Some(CommandPage {
                body: Some(command_page::Body::Fact(Fact {
                    payload: Some(Any::from_msg(&fact.to_wire()).unwrap()),
                    origin: Some(FactOrigin {
                        external_id: external_id.to_string(),
                        description: String::new(),
                    }),
                })),
                ..CommandPage::default()
            }),
        };
        ready(kernel.handle::<RunAggregate, _>(&self.store, book, &sampled))
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }
}

fn enqueue() -> EnqueueRun {
    EnqueueRun {
        session: child(),
        incarnation: 1,
        mode: RunMode::Interactive,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: CredentialEvidence {
            file_only: false,
            builtin_variables: Vec::new(),
            accepted_variables: Vec::new(),
            accepted_set: false,
        },
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: None,
        session_runtime: String::new(),
        face: None,
        owner: Some(run_owner()),
        harp: HARP.to_string(),
        open_incarnation: None,
        location: None,
    }
}

/// A child's turn ending on its run records one `MessageSent` on the owner's
/// stream, and the same notice sent again records no second: a replay never
/// tells the owner's LLM twice.
#[test]
fn test_child_turn_end_tells_the_owner_once_even_when_resent() {
    let mut world = World::new();
    world.mint(OWNER_BYTES, None);
    world.mint(CHILD_BYTES, Some(owner_ref()));
    world.run_cmd(enqueue());
    world.run_cmd(QueueTurn {
        prompt_ref: String::new(),
        resume: false,
        message_ids: vec!["m1".to_string()],
        delivery: TurnDelivery::Wake,
        requester: None,
        session: child(),
    });
    world.run_fact(
        RecordTurnCompleted {
            turn: 0,
            message_ids: vec!["m1".to_string()],
            ..Default::default()
        },
        "done:m1",
    );
    let sent = world.notices();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        sent[0].text,
        "child amber-swift-owl finished its turn for m1"
    );

    world.handle(CommandBook::command_of(
        cover(OWNER_BYTES),
        &SessionCommand::from(SendMessage {
            message_id: sent[0].message_id.clone(),
            delivery: Delivery::Wake,
            text: sent[0].text.clone(),
            requester: None,
            in_reply_to: None,
            record_unwakeable: true,
            sender_turn: None,
            notice_of: None,
        }),
    ));
    assert_eq!(world.notices().len(), 1);
}

/// A child on an engine no runner hosts is told to its owner by the daemon loop, not the policy.
#[test]
fn test_end_of_a_child_no_runner_hosts_tells_nobody() {
    let mut other = ended("runner-exit", true, Some(owner_ref()));
    other.engine = "opencode".to_string();
    assert!(super::notice("child-1", &other).is_none());
}

/// A turn end on a run of an engine the daemon loop hosts is told by the loop, so the policy tells
/// the owner nothing of it: completed, failed or cut, for opencode; a runner-hosted engine is told.
#[test]
fn an_opencode_childs_turn_end_gets_no_policy_notice() {
    let on = |engine: &str, event: RunEvent| match event {
        RunEvent::TurnCompletedRecorded(done) => {
            RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
                engine: engine.to_string(),
                ..done
            })
        }
        RunEvent::TurnFailedRecorded(failed) => RunEvent::TurnFailedRecorded(TurnFailedRecorded {
            engine: engine.to_string(),
            ..failed
        }),
        RunEvent::TurnInterrupted(cut) => RunEvent::TurnInterrupted(TurnInterrupted {
            engine: engine.to_string(),
            ..cut
        }),
        other => other,
    };
    let other = runs::Requester {
        project_id: "calm-otter".to_string(),
        session: "0e0e0e0e-0e0e-0e0e-0e0e-0e0e0e0e0e0e".to_string(),
    };
    let events = [
        completed(Some(run_owner()), &["m1"]),
        RunEvent::TurnFailedRecorded(TurnFailedRecorded {
            turn: 4,
            class: TurnFailureClass::EngineError,
            detail: String::new(),
            message_ids: vec!["m1".to_string()],
            session: child(),
            owner: Some(run_owner()),
            harp: HARP.to_string(),
            engine: "claude-code".to_string(),
            incarnation: 0,
        }),
        interrupted("interrupted", Some(other)),
    ];
    for event in events {
        assert!(
            super::turn_notice("r", &on("opencode", event.clone())).is_none(),
            "opencode: {event:?}"
        );
        assert!(
            super::turn_notice("r", &on("claude-code", event.clone())).is_some(),
            "claude-code: {event:?}"
        );
    }
}
