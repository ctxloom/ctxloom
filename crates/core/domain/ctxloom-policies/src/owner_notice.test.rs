//! The owner-notice policy: unit tests of what an ended incarnation owes, and
//! one end-to-end run over an in-memory store.

use crate::testing::{accepted, fact_book, RunAdapter, SessionAdapter};
use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, Uuid};
use angzarr_embedded::Driven;
use angzarr_embedded::{CommandBookExt as _, Kernel, OnRetryable, Payload, Registry, StreamRef};
use runs::{
    run_root, CredentialEvidence, EnqueueRun, QueueTurn, RecordTurnConcluded, RunAggregate,
    RunCommand, RunEvent, RunMode, TurnConcluded, TurnConcludedCompleted, TurnConcludedFailed,
    TurnConcludedInterrupted, TurnConcludedLost, TurnConcludedOutcome, TurnDelivery,
    TurnFailureClass, RUN_DOMAIN,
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
        aggregate: SESSION_DOMAIN.to_string(),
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
        close_cause: None,
        failure: None,
        requeued: Vec::new(),
    }
}

/// R-run-end-signal: the owner of a child whose engine a signal killed is told
/// so, with the signal's number and name (a number with no name shows alone).
#[test]
fn test_the_owner_is_told_of_an_engine_killed_by_a_signal() {
    let text = |cause: &str| {
        super::notice("child-1", &ended(cause, true, Some(owner_ref())))
            .unwrap()
            .1
            .text
    };
    assert_eq!(
        text("engine-killed:9"),
        "child amber-swift-owl ended its run 2: its engine was killed by signal 9 (SIGKILL)"
    );
    assert_eq!(
        text("engine-killed:200"),
        "child amber-swift-owl ended its run 2: its engine was killed by signal 200"
    );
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

/// A child the session gave up re-hosting owes its owner a wake, keyed by the child and the
/// incarnation it was lost at, saying why it is not coming back.
#[test]
fn test_a_child_given_up_owes_its_owner_a_keyed_wake() {
    let given_up = sessions::RehostGivenUp {
        streak_seconds: None,
        harp: "amber-swift-owl".to_string(),
        limit: 60,
        recent: 60,
        incarnation: 61,
        owner: Some(owner_ref()),
    };
    let (to, message) = super::rehost_notice("child-1", &given_up).unwrap();
    assert_eq!(to, root(OWNER_BYTES));
    assert_eq!(message.message_id, "notice:child-1:61:rehost-budget");
    assert_eq!(
        message.text,
        "child amber-swift-owl ended and will not be started again by itself: it was restarted \
         60 times in the last hour, its limit 60. Send it a message to try again."
    );
    // The time limit's words name the limit in force as the project's duration text writes it,
    // and its message id is its own: the two notices never share a key.
    let told = |seconds: u64| {
        let by_time = sessions::RehostGivenUp {
            streak_seconds: Some(seconds),
            ..given_up.clone()
        };
        super::rehost_notice("child-1", &by_time).unwrap().1
    };
    for (seconds, time) in [(24 * 3600, "24h"), (90 * 60, "1h 30m"), (3600, "1h")] {
        assert_eq!(
            told(seconds).text,
            format!(
                "child amber-swift-owl ended and will not be started again by itself: it kept \
                 failing for {time}. Send it a message to try again."
            )
        );
    }
    assert_eq!(told(3600).message_id, "notice:child-1:61:retry-time-limit");
    assert_eq!(message.delivery, Delivery::Wake);
    assert!(message.record_unwakeable);
    let ownerless = sessions::RehostGivenUp {
        streak_seconds: None,
        owner: None,
        ..given_up
    };
    assert!(super::rehost_notice("child-1", &ownerless).is_none());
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
    crate::register(&mut registry);
    assert!(registry
        .catalog()
        .policy_names()
        .any(|name| name == "policy-owner-notice"));
}

struct World {
    registry: Registry,
    store: MemoryStore,
    samples: Samples,
}

impl World {
    fn new() -> World {
        let mut registry = Registry::new();
        sessions::register_session(&mut registry, SessionAggregate::default).unwrap();
        runs::register_run(&mut registry, RunAggregate::default).unwrap();
        crate::register(&mut registry);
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
        let kernel = Driven::new(Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        }));
        accepted(ready(kernel.handle::<SessionAdapter, _>(
            &self.store,
            book,
            &sampled,
        )));
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn record_session(&mut self, book: angzarr_embedded::v1::ReferenceBook) {
        let sampled = self.samples.next_sample();
        let kernel = Driven::new(Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        }));
        ready(kernel.record::<SessionAdapter, _>(&self.store, book, &sampled))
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

            unfinished_messages: Vec::new(),
            failure: None,
        };
        self.record_session(fact_book(cover(CHILD_BYTES), fact, "inc:1:end"));
    }

    fn owner_events(&self) -> Vec<SessionEvent> {
        self.events_of(OWNER_BYTES)
    }

    fn events_of(&self, bytes: [u8; 16]) -> Vec<SessionEvent> {
        let cover = cover(bytes);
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
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(run_root(&child(), 1)),
        edition: None,
    }
}

fn concluded(
    owner: Option<runs::Requester>,
    ids: &[&str],
    incarnation: u32,
    outcome: TurnConcludedOutcome,
) -> RunEvent {
    RunEvent::TurnConcluded(TurnConcluded {
        turn: 4,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        session: child(),
        owner,
        harp: HARP.to_string(),
        incarnation,
        outcome,
    })
}

fn completed(owner: Option<runs::Requester>, ids: &[&str]) -> RunEvent {
    concluded(
        owner,
        ids,
        2,
        TurnConcludedOutcome::Completed(TurnConcludedCompleted::default()),
    )
}

fn interrupted(cause: &str, requester: Option<runs::Requester>) -> RunEvent {
    concluded(
        Some(run_owner()),
        &["m1"],
        0,
        TurnConcludedOutcome::Interrupted(TurnConcludedInterrupted {
            requester,
            cause: cause.to_string(),
            output: String::new(),
        }),
    )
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
    let RunEvent::TurnConcluded(mut cut) = cut else {
        unreachable!()
    };
    cut.incarnation = 2;
    let (_, told) = super::turn_notice("run-1", &RunEvent::TurnConcluded(cut)).unwrap();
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
    let failed = failed_turn(2, TurnFailureClass::EngineError);
    let (_, message) = super::turn_notice("run-1", &failed).unwrap();
    assert_eq!(message.text, "child amber-swift-owl failed its turn for m1");
    assert_eq!(message.message_id, format!("notice:{}:run-1:2", child()));
}

/// A turn lost with its run's host is told as failed, the same way.
#[test]
fn test_a_lost_turn_tells_the_owner_it_failed() {
    let lost = concluded(
        Some(run_owner()),
        &["m1"],
        0,
        TurnConcludedOutcome::Lost(TurnConcludedLost {}),
    );
    let (_, message) = super::turn_notice("run-1", &lost).unwrap();
    assert_eq!(message.text, "child amber-swift-owl failed its turn for m1");
}

fn failed_turn(turn: u64, class: TurnFailureClass) -> RunEvent {
    RunEvent::TurnConcluded(TurnConcluded {
        turn,
        message_ids: vec!["m1".to_string()],
        session: child(),
        owner: Some(run_owner()),
        harp: HARP.to_string(),
        incarnation: 0,
        outcome: TurnConcludedOutcome::Failed(TurnConcludedFailed {
            class,
            detail: String::new(),
        }),
    })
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
        let kernel = Driven::new(Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        }));
        let book = CommandBook::command_of(run_cover(), &command.into());
        accepted(ready(kernel.handle::<RunAdapter, _>(
            &self.store,
            book,
            &sampled,
        )));
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn run_fact(&mut self, fact: impl DomainMessage, external_id: &str) {
        let sampled = self.samples.next_sample();
        let kernel = Driven::new(Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        }));
        let book = fact_book(run_cover(), fact, external_id);
        ready(kernel.record::<RunAdapter, _>(&self.store, book, &sampled))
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

/// A child's turn that FAILS on its run is told to its owner through the whole chain (the run's
/// fact, the one conclusion event, the policy, the owner's session): the owner hears of every
/// outcome, not only of an answer.
#[test]
fn test_a_child_turn_that_fails_is_heard_by_its_owner() {
    let mut world = World::new();
    world.mint(OWNER_BYTES, None);
    world.mint(CHILD_BYTES, Some(owner_ref()));
    world.run_cmd(enqueue());
    world.run_cmd(QueueTurn {
        resume: false,
        message_ids: vec!["m1".to_string()],
        delivery: TurnDelivery::Wake,
        requester: None,
        retry: false,
    });
    world.run_fact(
        RecordTurnConcluded {
            turn: 0,
            message_ids: vec!["m1".to_string()],
            outcome: runs::RecordTurnConcludedOutcome::Failed(runs::RecordTurnConcludedFailed {
                class: TurnFailureClass::RateLimited,
                detail: "429".to_string(),
            }),
        },
        "failed:m1",
    );
    let sent = world.notices();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].text, "child amber-swift-owl failed its turn for m1");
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
        resume: false,
        message_ids: vec!["m1".to_string()],
        delivery: TurnDelivery::Wake,
        requester: None,
        retry: false,
    });
    world.run_fact(
        RecordTurnConcluded {
            turn: 0,
            message_ids: vec!["m1".to_string()],
            outcome: runs::RecordTurnConcludedOutcome::Completed(Default::default()),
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

/// An opencode child's end is told to its owner by the policy, as a claude-code child's is.
#[test]
fn test_end_of_an_opencode_child_tells_its_owner() {
    let mut other = ended("runner-exit", true, Some(owner_ref()));
    other.engine = "opencode".to_string();
    assert!(super::notice("child-1", &other).is_some());
}

/// A turn end on a run is told to the owner by the policy, whatever the engine (the events carry
/// none): completed, failed or cut.
#[test]
fn a_turn_end_of_any_outcome_gets_a_policy_notice() {
    let other = runs::Requester {
        project_id: "calm-otter".to_string(),
        session: "0e0e0e0e-0e0e-0e0e-0e0e-0e0e0e0e0e0e".to_string(),
    };
    let events = [
        completed(Some(run_owner()), &["m1"]),
        failed_turn(4, TurnFailureClass::EngineError),
        interrupted("interrupted", Some(other)),
    ];
    for event in events {
        assert!(super::turn_notice("r", &event).is_some(), "{event:?}");
    }
}

/// A child closed for sitting idle is told to its owner as such, still in the
/// one keyed notice of its run's end.
#[test]
fn test_an_idle_closed_childs_notice_names_idle() {
    let idle = IncarnationEnded {
        close_cause: Some(sessions::CAUSE_IDLE.to_string()),
        ..ended("closed", true, Some(owner_ref()))
    };
    let (_, message) = super::notice("child-1", &idle).unwrap();
    assert_eq!(message.message_id, "notice:child-1:2");
    assert_eq!(
        message.text,
        "child amber-swift-owl ended its run 2: closed (idle)"
    );
}

/// A close for another reason, or an end that closed nothing, reads as before.
#[test]
fn test_a_close_for_another_reason_is_worded_as_before() {
    let by_user = IncarnationEnded {
        close_cause: Some("closed by the user".to_string()),
        ..ended("closed", true, Some(owner_ref()))
    };
    let (_, message) = super::notice("child-1", &by_user).unwrap();
    assert_eq!(
        message.text,
        "child amber-swift-owl ended its run 2: closed"
    );
}

/// The owner was closed before the child's run ended (an idle owner and its
/// idle child are closed in one round, the child first, its run ending after):
/// the notice finds a closed owner. That
/// is no one's bug and owes nothing: the refusal is answered with no send, so
/// it does not dead-letter.
#[test]
fn test_a_notice_to_a_closed_owner_is_dropped_not_dead_lettered() {
    let mut world = World::new();
    world.mint(OWNER_BYTES, None);
    world.mint(CHILD_BYTES, Some(owner_ref()));
    for bytes in [CHILD_BYTES, OWNER_BYTES] {
        world.handle(CommandBook::command_of(
            cover(bytes),
            &SessionCommand::from(sessions::CloseSession {
                cause: "idle".to_string(),
                requester: None,
                idle: None,
            }),
        ));
    }
    world.end_child_run();
    assert!(world.notices().is_empty());
}

/// D8: the owner was purged (its stream holds no session) before the child's run ended: the notice
/// finds no session. That too is no one's bug and owes nothing, so it does not dead-letter.
#[test]
fn test_a_notice_to_a_purged_owner_is_dropped_not_dead_lettered() {
    let mut world = World::new();
    world.mint(CHILD_BYTES, Some(owner_ref()));
    world.end_child_run();
    assert!(world.notices().is_empty());
    assert!(world.owner_events().is_empty());
    let lettered = ready(angzarr_embedded::DeadLetterStore::dead_lettered(
        &world.store,
        sessions::SESSION_DOMAIN,
    ))
    .unwrap();
    assert!(lettered.is_empty(), "{lettered:?}");
}

fn observed(requester: Option<runs::Requester>, merged: bool) -> RunEvent {
    RunEvent::InterruptObserved(runs::InterruptObserved {
        turn: 3,
        message_ids: vec!["m3".to_string()],
        requester,
        merged,
    })
}

/// An interrupt the engine merged into a pending one is told to the session that sent it, as a
/// wake keyed by the run and the message, so a replay tells it once.
#[test]
fn test_a_merged_interrupt_is_told_to_its_sender() {
    let (to, message) = super::merged_notice("run-1", &observed(Some(run_owner()), true)).unwrap();
    assert_eq!(to, root(OWNER_BYTES));
    assert_eq!(message.message_id, "notice:merged:run-1:m3");
    assert_eq!(
        message.text,
        "your interrupt m3 was merged into the interrupt already pending on the turn in flight"
    );
    assert_eq!(message.delivery, Delivery::Wake);
    assert!(message.record_unwakeable);
}

/// An interrupt that asked its own cut, one the user sent (no session to tell), and an event
/// that is no interrupt's observation are told to nobody.
#[test]
fn test_an_unmerged_or_the_users_interrupt_is_told_to_nobody() {
    assert!(super::merged_notice("r", &observed(Some(run_owner()), false)).is_none());
    assert!(super::merged_notice("r", &observed(None, true)).is_none());
    assert!(super::merged_notice("r", &RunEvent::TurnFed(runs::TurnFed::default())).is_none());
}

/// Through the kernel: the second interrupt of a turn in flight, merged into the first, tells
/// its sender once, and the observation redelivered tells nobody twice.
#[test]
fn test_a_merged_interrupt_tells_its_sender_once_even_when_resent() {
    let mut world = World::new();
    world.mint(OWNER_BYTES, None);
    world.mint(CHILD_BYTES, Some(owner_ref()));
    world.run_cmd(enqueue());
    let queue = |id: &str, delivery, requester| QueueTurn {
        resume: false,
        message_ids: vec![id.to_string()],
        delivery,
        requester,
        retry: false,
    };
    let third = runs::Requester {
        project_id: "calm-otter".to_string(),
        session: root([3; 16]).to_string(),
    };
    world.run_cmd(queue("m1", TurnDelivery::Wake, None)); // seq 1
    world.run_cmd(queue("m2", TurnDelivery::Interrupt, Some(third))); // seq 2
    world.run_cmd(queue("m3", TurnDelivery::Interrupt, Some(run_owner()))); // seq 3
    for (turn, id) in [(2, "m2"), (3, "m3")] {
        world.run_fact(
            runs::RecordTurnFed {
                turn,
                message_ids: vec![id.to_string()],
            },
            &format!("fed:{turn}"),
        );
        for _ in 0..2 {
            world.run_fact(
                runs::RecordInterruptObserved {
                    turn,
                    message_ids: vec![id.to_string()],
                },
                &format!("interrupt-observed:{turn}"),
            );
        }
    }
    let told = world.notices();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].message_id.ends_with(":m3"), "{told:?}");
}

fn gave_up(requester: Option<runs::Requester>) -> runs::FeedGaveUp {
    runs::FeedGaveUp {
        turn: 3,
        message_ids: vec!["m3".to_string(), "m4".to_string()],
        session: child(),
        messages: vec![
            runs::OwedMessage {
                message_id: "m3".to_string(),
                delivery: TurnDelivery::Wake,
                requester,
                retry: false,
            },
            runs::OwedMessage {
                message_id: "m4".to_string(),
                delivery: TurnDelivery::Wake,
                requester: None,
                retry: false,
            },
        ],
    }
}

/// A message the feed gave up on is told to the session that sent it, as a wake keyed by the run
/// and the message; one the user sent has no session to tell.
#[test]
fn test_an_undeliverable_message_is_told_to_its_sender() {
    let told = super::undeliverable_notices("run-1", &gave_up(Some(run_owner())));
    assert_eq!(told.len(), 1, "the user's message tells nobody: {told:?}");
    let (to, message) = &told[0];
    assert_eq!(*to, root(OWNER_BYTES));
    assert_eq!(message.message_id, "notice:undeliverable:run-1:m3");
    assert!(message.text.contains("m3"), "{}", message.text);
    assert!(message.text.contains("undeliverable"), "{}", message.text);
    assert_eq!(message.delivery, Delivery::Wake);
    assert!(message.record_unwakeable);
}

/// Through the kernel: a give-up tells the sender once, and the event redelivered tells nobody
/// twice.
#[test]
fn test_an_undeliverable_message_tells_its_sender_once_even_when_resent() {
    let mut world = World::new();
    world.mint(OWNER_BYTES, None);
    world.mint(CHILD_BYTES, Some(owner_ref()));
    world.run_cmd(enqueue());
    world.run_cmd(QueueTurn {
        resume: false,
        message_ids: vec!["m3".to_string()],
        delivery: TurnDelivery::Wake,
        requester: Some(run_owner()),
        retry: false,
    });
    for attempt in 0..runs::FEED_GIVE_UP_AFTER {
        for _ in 0..2 {
            world.run_fact(
                runs::RecordFeedRefused {
                    turn: 1,
                    message_ids: vec!["m3".to_string()],
                    held_lost: false,
                },
                &format!("refused:{attempt}"),
            );
        }
    }
    let told = world.notices();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0].message_id,
        format!("notice:undeliverable:{}:m3", runs::run_text(&child(), 1))
    );
}

/// A kill between the feed's fed record and the engine being told: the run is lost with its turn
/// recorded fed and never answered. The turn fails (lost), its message is owed again to the
/// child's next run, once and however often the loss is reported, and the owner is told.
#[test]
fn test_a_kill_between_the_fed_record_and_the_tell_refeeds_once_and_tells_the_owner() {
    let mut world = World::new();
    world.mint(OWNER_BYTES, None);
    world.mint(CHILD_BYTES, Some(owner_ref()));
    world.run_cmd(enqueue());
    world.run_cmd(QueueTurn {
        resume: false,
        message_ids: vec!["m1".to_string()],
        delivery: TurnDelivery::Wake,
        requester: None,
        retry: false,
    });
    world.run_fact(
        runs::RecordTurnFed {
            turn: 1,
            message_ids: vec!["m1".to_string()],
        },
        "fed:1",
    );
    // The runner is killed here: the engine was never told.
    for external in ["runner-lost:1", "runner-lost:again"] {
        world.run_fact(runs::RecordRunLost::runner_lost(Vec::new()), external);
    }

    let told: Vec<String> = world.notices().into_iter().map(|n| n.text).collect();
    assert_eq!(
        told,
        ["child amber-swift-owl failed its turn for m1"],
        "the owner hears of the lost turn, once"
    );
    let owed: Vec<String> = world
        .events_of(CHILD_BYTES)
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(_) => Some("ended".to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(owed, ["ended"], "the incarnation ends once");
    let mut state = sessions::SessionState::default();
    for event in world.events_of(CHILD_BYTES) {
        sessions::apply(&mut state, &event, Default::default());
    }
    let held: Vec<&str> = state
        .unhanded
        .iter()
        .map(|m| m.message_id.as_str())
        .collect();
    assert_eq!(
        held,
        ["m1"],
        "re-fed once, as a new delivery to the next run"
    );
}
