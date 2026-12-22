//! A run on angzarr-embedded, driven through its kernel as the binary drives
//! it (`Harness`, over an in-memory store).

#![allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]

use std::collections::BTreeMap;

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook};
use angzarr_embedded::{
    Answer, Any, Failure, Handled, Kernel, OnRetryable, Payload, ReferenceBookExt, Registry,
};
use coded_diagnostic::{Arg, Diagnostic};

use crate::{
    run_root, CredentialEvidence, EndCause, EnqueueRun, Grant, QueueTurn, RecordLaunchFailed,
    RecordRunExited, RecordRunLost, RecordRunnerStarted, RecordTurnConcluded,
    RecordTurnConcludedCompleted, RecordTurnConcludedFailed, RecordTurnConcludedOutcome,
    RecordTurnFed, RecordTurnStarted, RequestStop, RunAggregate, RunCommand, RunEnded, RunEvent,
    RunMode, RunRejection, RunState, TurnConcludedOutcome, TurnFailureClass, RUN_DOMAIN,
};

pub(crate) const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";

pub(crate) type Said = (String, BTreeMap<String, String>);

/// The domain's rejection a typed refusal is, by its type.
/// The fact that turn `turn` (of no message) answered: its native key and its answer.
pub(crate) fn answered(turn: u64, native_key: &str, answer: &str) -> RecordTurnConcluded {
    RecordTurnConcluded {
        turn,
        message_ids: Vec::new(),
        outcome: RecordTurnConcludedOutcome::Completed(RecordTurnConcludedCompleted {
            native_key: native_key.to_string(),
            answer: answer.to_string(),
        }),
    }
}

/// The fact that turn `turn` (of no message) failed with `class` and `detail`.
pub(crate) fn failed_turn(turn: u64, class: TurnFailureClass, detail: &str) -> RecordTurnConcluded {
    RecordTurnConcluded {
        turn,
        message_ids: Vec::new(),
        outcome: RecordTurnConcludedOutcome::Failed(RecordTurnConcludedFailed {
            class,
            detail: detail.to_string(),
        }),
    }
}

fn refused(rejected: &angzarr_embedded::Rejected) -> RunRejection {
    let typed = rejected
        .rejection::<angzarr_embedded::markup::TypedRefusal>()
        .expect("a typed refusal");
    RunRejection::try_from(typed).expect("a refusal of this domain")
}

fn said(diagnostic: &dyn Diagnostic) -> Said {
    let args = diagnostic
        .args()
        .into_iter()
        .map(|(name, arg)| {
            let text = match arg {
                Arg::Int(n) => n.to_string(),
                Arg::Uint(n) => n.to_string(),
                Arg::Str(s) => s,
                Arg::Nested(cause) => cause.code().to_string(),
                Arg::List(errors) => format!("[{}]", errors.len()),
            };
            (name.to_string(), text)
        })
        .collect();
    (diagnostic.code().to_string(), args)
}

fn cover() -> Cover {
    Cover {
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(run_root(SESSION, 1)),
        edition: None,
    }
}

/// The run aggregate as the kernel runs it: its generated adapter.
pub(crate) type Adapter = crate::adapters::Run<RunAggregate>;

pub(crate) struct Run {
    harness: Harness<Adapter>,
    /// The one clock the stream's commands and facts are sampled from, in order: the
    /// harness is handed it before each of its steps.
    clock: Samples,
}

impl Run {
    pub(crate) fn new() -> Run {
        let mut registry = Registry::new();
        crate::register_run(&mut registry, RunAggregate::default).unwrap();
        Run {
            harness: Harness::new(registry, cover()).with_samples(Samples::starting_at(100)),
            clock: Samples::starting_at(100),
        }
    }

    pub(crate) fn enqueued() -> Run {
        let mut run = Run::new();
        run.command(enqueue()).unwrap();
        run
    }

    /// One step of the harness on the shared clock: it samples the clock's next instant,
    /// as a fact recorded between two commands does.
    fn step<R>(&mut self, step: impl FnOnce(&mut Harness<Adapter>) -> R) -> R {
        let idle = Harness::new(Registry::new(), cover());
        let harness = std::mem::replace(&mut self.harness, idle);
        self.harness = harness.with_samples(self.clock.clone());
        let done = step(&mut self.harness);
        self.clock.next_sample();
        done
    }

    /// The events of the pages stored after the first `before`.
    fn events_since(&self, before: usize) -> Vec<RunEvent> {
        self.harness.pages()[before..]
            .iter()
            .map(|page| match &page.body {
                Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                    RunEvent::from_any(event).expect("an event of ours")
                }
                other => panic!("not a domain event: {other:?}"),
            })
            .collect()
    }

    /// `book` recorded through the kernel at the next sample of the shared clock, the
    /// kernel's failure as it came.
    pub(crate) fn try_record(
        &mut self,
        book: ReferenceBook,
    ) -> Result<Handled, Box<Failure<std::convert::Infallible>>> {
        let sampled = self.clock.next_sample();
        let kernel = Kernel::new(self.harness.registry()).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        block_on_ready(kernel.record::<Adapter, _>(self.harness.store(), book, &sampled))
            .map_err(Box::new)
    }

    /// [`Run::try_record`] of a fact that is never refused.
    pub(crate) fn record(&mut self, book: ReferenceBook) -> Handled {
        self.try_record(book).expect("a fact is never refused")
    }

    /// The rejection a command is refused with, as the domain reads it back.
    fn rejection(&mut self, command: impl Into<RunCommand>) -> RunRejection {
        match self.step(|harness| harness.when(command).handled().map_err(Box::new)) {
            Ok(Answer::Refused(rejected)) => refused(&rejected),
            _ => panic!("not a rejection"),
        }
    }

    pub(crate) fn command(
        &mut self,
        command: impl Into<RunCommand>,
    ) -> Result<Vec<RunEvent>, Said> {
        let before = self.harness.pages().len();
        match self.step(|harness| harness.when(command).handled().map_err(Box::new)) {
            Ok(Answer::Accepted(Handled::Applied(_))) => Ok(self.events_since(before)),
            Ok(Answer::Refused(rejected)) => Err(said(&refused(&rejected))),
            _ => panic!("not a rejection"),
        }
    }

    /// A fact, delivered as the listener delivers one: a Fact body with its
    /// derived `external_id`.
    pub(crate) fn fact(&mut self, fact: impl DomainMessage, external_id: &str) -> Vec<RunEvent> {
        let before = self.harness.pages().len();
        match self.record(fact_book(fact, external_id)) {
            Handled::Applied(_) => self.events_since(before),
            _ => panic!("events, not an applied fact"),
        }
    }

    /// `fact` recorded on a stream no enqueue created: the `Bug` it is (no host of an engine can
    /// have started there), never a silent nothing.
    pub(crate) fn bug(&mut self, fact: impl DomainMessage, external_id: &str) {
        let failure = self
            .try_record(fact_book(fact, external_id))
            .err()
            .unwrap_or_else(|| panic!("a fact on no run is a bug"));
        assert!(
            format!("{failure:?}").contains("runs-fact-on-no-run"),
            "{failure:?}"
        );
    }

    /// Whether the kernel answers `fact` delivered again DUPLICATE.
    pub(crate) fn is_duplicate(&mut self, fact: impl DomainMessage, external_id: &str) -> bool {
        matches!(
            self.record(fact_book(fact, external_id)),
            Handled::Duplicate(..)
        )
    }

    /// Purge the stream as a session's destroy does.
    pub(crate) fn purge(&self) -> u64 {
        use angzarr_embedded::{EventStore, Purge, StreamRef};
        let cover = cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        let store = self.harness.store().inner();
        let head = angzarr_embedded::testing::block_on_ready(EventStore::head(store, stream))
            .unwrap()
            .next_sequence;
        angzarr_embedded::testing::block_on_ready(Purge::purge(store, stream, head)).unwrap()
    }

    pub(crate) fn state(&self) -> RunState {
        self.harness.state().state().clone()
    }

    fn event_count(&self) -> usize {
        self.harness.pages().len()
    }
}

/// A fact as the listener delivers one: a Fact body with its derived
/// `external_id`.
fn fact_book(fact: impl DomainMessage, external_id: &str) -> ReferenceBook {
    let any = Any::from_msg(&fact.to_wire()).unwrap();
    ReferenceBook::fact(
        cover(),
        any,
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

pub(crate) fn enqueue() -> EnqueueRun {
    EnqueueRun {
        session: SESSION.to_string(),
        incarnation: 1,
        mode: RunMode::Interactive,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string(), "opencode".to_string()],
        credential: not_asked(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: None,
        session_runtime: String::new(),
        face: None,
        owner: None,
        harp: String::new(),
        open_incarnation: None,
        location: None,
    }
}

/// What a child was given (step 9): two servers and its claude document.
fn grant() -> Grant {
    Grant {
        mcp_servers: vec!["ctxloom".to_string(), "fix-tools".to_string()],
        permissions: r#"{"defaultMode":"acceptEdits"}"#.to_string(),
        footprint: None,
        ..Default::default()
    }
}

/// No credential to judge: a session's, or an engine's that asks a child for
/// none.
fn not_asked() -> CredentialEvidence {
    CredentialEvidence {
        file_only: false,
        builtin_variables: Vec::new(),
        accepted_variables: Vec::new(),
        accepted_set: false,
    }
}

/// A child's credential: the variables it would be given one by, and whether
/// one of them is set.
fn accepting(set: bool) -> CredentialEvidence {
    CredentialEvidence {
        accepted_variables: vec![
            "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
            "ANTHROPIC_API_KEY".to_string(),
        ],
        accepted_set: set,
        ..not_asked()
    }
}

/// A child of an engine whose source is a file alone.
fn file_only() -> CredentialEvidence {
    CredentialEvidence {
        file_only: true,
        builtin_variables: vec![
            "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
            "ANTHROPIC_API_KEY".to_string(),
        ],
        ..accepting(true)
    }
}

/// A one-shot's enqueue, its checks passing.
fn one_shot() -> EnqueueRun {
    EnqueueRun {
        mode: RunMode::OneShot,
        credential: accepting(true),
        ..enqueue()
    }
}

fn queue_turn() -> QueueTurn {
    QueueTurn {
        prompt_ref: "prompt:1".to_string(),
        resume: false,
        message_ids: Vec::new(),
        delivery: crate::TurnDelivery::Wake,
        requester: None,
        session: String::new(),
        retry: false,
    }
}

fn exited(code: i32) -> RecordRunExited {
    RecordRunExited {
        detail: String::new(),
        code,
        signal: 0,
        diagnosis: Default::default(),
    }
}

/// Enqueueing records the session, its incarnation and the run mode on the event and in
/// the folded state, with no credential on the event.
#[test]
fn enqueue_records_the_session_incarnation_and_mode() {
    let mut run = Run::new();
    let events = run.command(enqueue()).unwrap();
    let [RunEvent::RunEnqueued(enqueued)] = events.as_slice() else {
        panic!("one RunEnqueued, got {events:?}");
    };
    assert_eq!(enqueued.session, SESSION);
    assert_eq!(enqueued.incarnation, 1);
    assert_eq!(enqueued.mode, RunMode::Interactive);
    let state = run.state();
    assert_eq!(
        (state.session.as_str(), state.incarnation, state.mode),
        (SESSION, 1, Some(RunMode::Interactive))
    );
    assert_eq!(state.ended, None);
}

/// The grant an enqueue carries is journaled on the event and kept in the state, so a
/// later edit of the agent leaves this run's record as it was.
#[test]
fn enqueue_journals_what_the_run_was_given() {
    let mut run = Run::new();
    let events = run
        .command(EnqueueRun {
            grant: Some(grant()),
            ..enqueue()
        })
        .unwrap();
    let [RunEvent::RunEnqueued(enqueued)] = events.as_slice() else {
        panic!("one RunEnqueued, got {events:?}");
    };
    assert_eq!(enqueued.grant, Some(grant()));
    assert_eq!(run.state().grant, Some(grant()));
}

/// The location an enqueue carries (the run's cwd, transcript and outputs folder) is journaled on the
/// event, so the session holds no path and `last_location` is folded from the runs (ruling D-locations).
#[test]
fn enqueue_journals_where_the_run_is() {
    let location = crate::RunLocation {
        project_dir: "/work/proj".to_string(),
        output_dir: "/work/proj/ctxloom/amber-swift-owl".to_string(),
    };
    let mut run = Run::new();
    let events = run
        .command(EnqueueRun {
            location: Some(location.clone()),
            ..enqueue()
        })
        .unwrap();
    let [RunEvent::RunEnqueued(enqueued)] = events.as_slice() else {
        panic!("one RunEnqueued, got {events:?}");
    };
    assert_eq!(enqueued.location, Some(location));
}

/// A run is enqueued once: enqueueing on a stream that already has history is refused.
#[test]
fn enqueue_on_a_stream_with_history_is_refused() {
    let mut run = Run::enqueued();
    let (code, _) = run.command(enqueue()).unwrap_err();
    assert_eq!(code, "runs-already-enqueued");
    assert_eq!(run.event_count(), 1);
}

/// The one-open-run rule reaches the enqueue: a run is enqueued only for the incarnation the
/// session has open, as the caller's fold of the session says. Another is refused naming both,
/// and records nothing; the open one, or none stated, is enqueued.
#[test]
fn enqueue_for_an_incarnation_the_session_does_not_have_open_is_refused() {
    let mut run = Run::new();
    let (code, args) = run
        .command(EnqueueRun {
            open_incarnation: Some(2),
            ..enqueue()
        })
        .unwrap_err();
    assert_eq!(code, "runs-not-the-open-incarnation");
    assert_eq!(
        (args["incarnation"].as_str(), args["open"].as_str()),
        ("1", "2")
    );
    assert_eq!(run.event_count(), 0);
    // A session with none open states 0: no incarnation is the open one.
    let (code, args) = run
        .command(EnqueueRun {
            open_incarnation: Some(0),
            ..enqueue()
        })
        .unwrap_err();
    assert_eq!(code, "runs-not-the-open-incarnation");
    assert_eq!(args["open"].as_str(), "0");
    assert_eq!(run.event_count(), 0);
    run.command(EnqueueRun {
        open_incarnation: Some(1),
        ..enqueue()
    })
    .unwrap();
    assert_eq!(run.event_count(), 1);
}

/// An enqueue whose session and incarnation derive a different root is refused, so a
/// stream can never hold a run that is not its own.
#[test]
fn enqueue_on_a_stream_that_is_not_the_runs_own_root_is_refused() {
    let mut run = Run::new();
    let wrong = EnqueueRun {
        incarnation: 2,
        ..enqueue()
    };
    let (code, _) = run.command(wrong).unwrap_err();
    assert_eq!(code, "runs-not-its-stream");
}

/// Queueing a turn while another is in flight queues it behind: the turn in flight stays the
/// oldest, named by the stream sequence of its `TurnQueued` event (plan 4.3).
#[test]
fn a_turn_queued_while_another_is_in_flight_waits_behind_it() {
    let mut run = Run::enqueued();
    run.command(queue_turn()).unwrap();
    run.command(queue_turn()).unwrap();
    assert_eq!(run.state().turns.len(), 2);
    assert_eq!(run.state().turn_in_flight, Some(1));
}

/// A turn's start naming only its messages is recorded under the turn those messages
/// queued, so the recorder needs no turn number.
#[test]
fn a_turn_started_naming_only_its_messages_resolves_the_turn_from_the_stream() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["m-1".to_string()],
        ..queue_turn()
    })
    .unwrap();
    let events = run.fact(
        RecordTurnStarted {
            turn: 0,
            message_ids: vec!["m-1".to_string()],
        },
        "turn:r:m-1:started",
    );
    let [RunEvent::TurnStartedRecorded(started)] = events.as_slice() else {
        panic!("one TurnStartedRecorded, got {events:?}");
    };
    assert_eq!(started.turn, 1, "the TurnQueued page's sequence");
}

/// A turn concluded naming messages is recorded under the open turn holding the first of them,
/// whatever number the runner named.
#[test]
fn a_turn_concluded_resolves_its_turn_by_the_first_message() {
    let mut run = Run::enqueued();
    for id in ["m-1", "m-2"] {
        run.command(QueueTurn {
            message_ids: vec![id.to_string()],
            ..queue_turn()
        })
        .unwrap();
    }
    let events = run.fact(
        RecordTurnConcluded {
            message_ids: vec!["m-2".to_string()],
            ..answered(99, "", "")
        },
        "turn:r:m-2:concluded",
    );
    let [RunEvent::TurnConcluded(done)] = events.as_slice() else {
        panic!("one TurnConcluded, got {events:?}");
    };
    assert_eq!(
        done.turn, 2,
        "the second TurnQueued's turn, not the runner's 99"
    );
}

/// A one-shot's turn names no messages: it is recorded under the number the fact names, the
/// runner's current turn.
#[test]
fn a_turn_with_no_messages_is_recorded_under_the_turn_the_fact_names() {
    let mut run = Run::enqueued();
    let events = run.fact(
        RecordTurnStarted {
            turn: 7,
            message_ids: Vec::new(),
        },
        "turn:r:7:started",
    );
    let [RunEvent::TurnStartedRecorded(started)] = events.as_slice() else {
        panic!("one TurnStartedRecorded, got {events:?}");
    };
    assert_eq!(started.turn, 7);
}

/// An engine-own turn names messages no queued turn holds: it keeps the number the fact names.
#[test]
fn an_engine_own_turn_keeps_the_turn_the_fact_names() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["m-1".to_string()],
        ..queue_turn()
    })
    .unwrap();
    let events = run.fact(
        RecordTurnStarted {
            turn: 5,
            message_ids: vec!["engine-own".to_string()],
        },
        "turn:r:engine-own:started",
    );
    let [RunEvent::TurnStartedRecorded(started)] = events.as_slice() else {
        panic!("one TurnStartedRecorded, got {events:?}");
    };
    assert_eq!(started.turn, 5);
}

/// A late report on an ended run finds no open turn for its messages (the loss concluded them
/// lost), so it is recorded under the number it names, never under a turn of the ended run.
#[test]
fn a_late_report_on_an_ended_run_keeps_the_turn_the_fact_names() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["m-1".to_string()],
        ..queue_turn()
    })
    .unwrap();
    run.fact(
        RecordRunnerStarted {
            runtime: "fake".to_string(),
            workspace: "/w".to_string(),
            pid: 7,
        },
        "started:r",
    );
    run.fact(RecordRunLost::runner_lost(Vec::new()), "runner-lost:r");
    assert!(run.state().ended.is_some());
    assert!(
        run.state().turns.is_empty(),
        "the loss concluded the open turn lost"
    );
    let events = run.fact(
        RecordTurnStarted {
            turn: 9,
            message_ids: vec!["m-1".to_string()],
        },
        "turn:r:m-1:late",
    );
    let [RunEvent::TurnStartedRecorded(started)] = events.as_slice() else {
        panic!("one TurnStartedRecorded, got {events:?}");
    };
    assert_eq!(started.turn, 9);
}

fn fed(turn: u64, ids: &[&str]) -> RecordTurnFed {
    RecordTurnFed {
        turn,
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
    }
}

/// The record that a turn's messages were fed is a fact of the run, and the only part of the
/// run's own state it moves is the fed set of the open turn that holds them.
#[test]
fn a_turn_fed_is_recorded_on_a_live_run_and_marks_its_messages_fed() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["m-1".to_string()],
        ..queue_turn()
    })
    .unwrap();
    let mut before = run.state();
    let events = run.fact(fed(1, &["m-1"]), "fed:r:1:m-1:1");
    let [RunEvent::TurnFed(recorded)] = events.as_slice() else {
        panic!("one TurnFed, got {events:?}");
    };
    assert_eq!(
        (recorded.turn, recorded.message_ids.clone()),
        (1, vec!["m-1".to_string()])
    );
    before.turns[0].fed = vec!["m-1".to_string()];
    assert_eq!(run.state(), before);
}

/// A fed record states the past, so a run that ended after the feed still takes it,
/// while a stream with no run takes none.
#[test]
fn a_turn_fed_is_recorded_on_an_ended_run_too_and_on_no_run_not() {
    let mut ended = Run::enqueued();
    ended.fact(exited(0), "exit:r");
    let events = ended.fact(fed(1, &["m-1"]), "fed:r:1:m-1:1");
    assert!(
        matches!(events.as_slice(), [RunEvent::TurnFed(_)]),
        "{events:?}"
    );
}

/// A feed fact for a run never enqueued names a run that cannot have fed anything: it is a
/// `Bug` (logged, dead-lettered), never a silent nothing.
#[test]
fn a_feed_fact_on_a_run_never_enqueued_is_a_bug() {
    let books = [
        (fact_book(fed(1, &["m-1"]), "fed:r:1:m-1:1"), "fed"),
        (
            fact_book(
                crate::RecordFeedRefused {
                    turn: 1,
                    message_ids: vec!["m-1".to_string()],
                    held_lost: false,
                },
                "refused:r:1:m-1:1:0",
            ),
            "refused",
        ),
        (
            fact_book(
                crate::RecordInterruptObserved {
                    turn: 1,
                    message_ids: vec!["m-1".to_string()],
                },
                "interrupt-observed:r:1:m-1",
            ),
            "interrupt-observed",
        ),
        (
            fact_book(answered(1, "", "reply"), "turn:r:1:concluded"),
            "concluded",
        ),
    ];
    for (book, name) in books {
        let mut run = Run::new();
        let failure = run
            .try_record(book)
            .err()
            .unwrap_or_else(|| panic!("{name} on no run is a bug"));
        assert!(
            format!("{failure:?}").contains("runs-fact-on-no-run"),
            "{name}: {failure:?}"
        );
    }
}

/// The same fed record sent again is a DUPLICATE.
#[test]
fn a_turn_fed_again_is_a_duplicate() {
    let mut run = Run::enqueued();
    run.fact(fed(1, &["m-1"]), "fed:r:1:m-1:1");
    let again = run.record(fact_book(fed(1, &["m-1"]), "fed:r:1:m-1:1"));
    assert!(matches!(again, Handled::Duplicate(..)));
}

/// One run spans every turn of its incarnation: two turns record one RunEnqueued and
/// one RunEnded.
#[test]
fn two_turns_of_one_runner_are_one_run_enqueued_and_one_run_ended() {
    let mut run = Run::enqueued();
    run.command(queue_turn()).unwrap();
    run.fact(
        RecordTurnStarted {
            turn: 1,
            message_ids: Vec::new(),
        },
        "turn:r:1:started",
    );
    run.fact(answered(1, "k", ""), "turn:r:1:concluded");
    run.command(queue_turn()).unwrap();
    run.fact(
        RecordTurnStarted {
            turn: 3,
            message_ids: Vec::new(),
        },
        "turn:r:3:started",
    );
    run.fact(answered(3, "k", ""), "turn:r:3:concluded");
    run.fact(exited(0), "exit:r");
    let all: Vec<RunEvent> = run
        .harness
        .pages()
        .iter()
        .map(|page| RunEvent::from_any(event_any(page)).unwrap())
        .collect();
    let enqueued = all
        .iter()
        .filter(|e| matches!(e, RunEvent::RunEnqueued(_)))
        .count();
    let ended = all
        .iter()
        .filter(|e| matches!(e, RunEvent::RunEnded(_)))
        .count();
    assert_eq!((enqueued, ended), (1, 1));
}

/// A completed turn clears the turn in flight so the next turn can be queued.
#[test]
fn a_completed_turn_frees_the_gate() {
    let mut run = Run::enqueued();
    run.command(queue_turn()).unwrap();
    run.fact(answered(1, "", ""), "turn:r:1:concluded");
    assert_eq!(run.state().turn_in_flight, None);
    run.command(queue_turn()).unwrap();
}

/// A failed turn is recorded with its failure class and clears the turn in flight.
#[test]
fn a_failed_turn_records_its_class_and_frees_the_gate() {
    let mut run = Run::enqueued();
    run.command(queue_turn()).unwrap();
    let events = run.fact(
        failed_turn(1, TurnFailureClass::RateLimited, "429"),
        "turn:r:1:concluded",
    );
    assert_eq!(events.len(), 1);
    assert_eq!(run.state().turn_in_flight, None);
}

/// An ended run refuses a new turn, so mail for an ended run waits for the resumed run.
#[test]
fn a_turn_queued_after_the_runs_end_is_refused() {
    let mut run = Run::enqueued();
    run.fact(exited(0), "exit:r");
    let (code, _) = run.command(queue_turn()).unwrap_err();
    assert_eq!(code, "runs-ended");
}

/// The run ends exactly once: the first terminal fact records RunEnded and any later
/// one records nothing.
#[test]
fn the_first_terminal_input_ends_the_run_and_a_second_records_nothing() {
    let mut run = Run::enqueued();
    let first = run.fact(exited(0), "exit:r");
    assert!(matches!(
        first.as_slice(),
        [RunEvent::RunEnded(RunEnded {
            cause: EndCause::RunnerExit,
            ..
        })]
    ));
    let before = run.event_count();
    let second = run.fact(
        RecordLaunchFailed {
            deterministic: true,
            detail: String::new(),
            diagnosis: Default::default(),
        },
        "launch:r:1",
    );
    assert!(second.is_empty());
    assert_eq!(run.event_count(), before);
}

/// The end of an engine a signal killed names the signal, beside the code its host reported; the
/// end of one that exited of its own names none.
#[test]
fn an_end_by_a_signal_names_the_signal() {
    let ended = |code: i32, signal: i32| {
        let mut run = Run::enqueued();
        let events = run.fact(
            RecordRunExited {
                detail: String::new(),
                code,
                signal,
                diagnosis: Default::default(),
            },
            "exit:r",
        );
        match events.as_slice() {
            [RunEvent::RunEnded(ended)] => (ended.exit_code, ended.exit_signal),
            other => panic!("one end: {other:?}"),
        }
    };
    assert_eq!(ended(-1, 9), (Some(-1), Some(9)));
    assert_eq!(ended(0, 15), (Some(0), Some(15)));
    assert_eq!(ended(3, 0), (Some(3), None));
}

/// D6: the start of an engine's stderr, its last words, rides on the run's end as its detail, bounded;
/// an exit with none leaves the detail empty.
#[test]
fn an_exit_carries_the_engines_last_words_bounded_on_the_end() {
    let detail_of = |detail: String| {
        let mut run = Run::enqueued();
        let events = run.fact(
            RecordRunExited {
                detail,
                code: 1,
                signal: 0,
                diagnosis: Default::default(),
            },
            "exit:r",
        );
        match events.as_slice() {
            [RunEvent::RunEnded(ended)] => ended.detail.clone(),
            other => panic!("one end: {other:?}"),
        }
    };
    assert_eq!(detail_of("out of memory".to_string()), "out of memory");
    // A clean exit (code 0, no signal) has no last words, whatever its stderr said (R5).
    let clean = |detail: &str| {
        let mut run = Run::enqueued();
        let events = run.fact(
            RecordRunExited {
                detail: detail.to_string(),
                code: 0,
                signal: 0,
                diagnosis: Default::default(),
            },
            "exit:r",
        );
        match events.as_slice() {
            [RunEvent::RunEnded(ended)] => ended.detail.clone(),
            other => panic!("one end: {other:?}"),
        }
    };
    assert_eq!(clean("warning: deprecated"), "");
    assert_eq!(detail_of(String::new()), "");
    let long = "\u{e9}".repeat(1000);
    let kept = detail_of(long.clone());
    assert!(kept.len() <= crate::EXIT_DETAIL_MAX, "{}", kept.len());
    assert!(
        long.starts_with(&kept),
        "the start is kept, on a char boundary"
    );
    assert!(!kept.is_empty());
}

/// A runner-lost fact on a started run ends it for runner loss, once, and a redelivery
/// is a DUPLICATE.
#[test]
fn runner_lost_ends_a_started_run_for_runner_loss_once() {
    let mut run = Run::enqueued();
    run.fact(
        RecordRunnerStarted {
            runtime: "fake".to_string(),
            workspace: "/w".to_string(),
            pid: 7,
        },
        "started:r",
    );
    let ended = run.fact(RecordRunLost::runner_lost(Vec::new()), "runner-lost:r");
    assert_eq!(
        ended,
        [RunEvent::RunEnded(RunEnded {
            cause: EndCause::RunnerLoss,
            exit_code: None,
            detail: String::new(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            exit_status: 0,
            session: SESSION.to_string(),
            stop_cause: String::new(),
            native_bound: false,
            incarnation: 1,
            unfinished: Vec::new(),
            viewed_trees: Vec::new(),
            exit_signal: None,

            unfinished_messages: Vec::new(),
        })]
    );
    assert_eq!(run.state().ended, Some(EndCause::RunnerLoss));
    let handled = run.record(fact_book(
        RecordRunLost::runner_lost(Vec::new()),
        "runner-lost:r",
    ));
    assert!(matches!(handled, Handled::Duplicate(..)));
    assert!(run.fact(exited(0), "exit:r").is_empty(), "ended once");
}

/// A run still owed a runner whose launcher died ends as orphaned, never as a launch
/// failure, and a redelivery is a DUPLICATE.
#[test]
fn launch_orphaned_ends_a_waiting_run_orphaned_and_claims_no_launch_failure() {
    let mut run = Run::enqueued();
    let ended = run.fact(RecordRunLost::launch_orphaned(), "launch-orphaned:r");
    assert_eq!(
        ended,
        [RunEvent::RunEnded(RunEnded {
            cause: EndCause::LaunchOrphaned,
            exit_code: None,
            detail: String::new(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            exit_status: 0,
            session: SESSION.to_string(),
            stop_cause: String::new(),
            native_bound: false,
            incarnation: 1,
            unfinished: Vec::new(),
            viewed_trees: Vec::new(),
            exit_signal: None,

            unfinished_messages: Vec::new(),
        })]
    );
    assert_eq!(run.state().ended, Some(EndCause::LaunchOrphaned));
    let handled = run.record(fact_book(
        RecordRunLost::launch_orphaned(),
        "launch-orphaned:r",
    ));
    assert!(matches!(handled, Handled::Duplicate(..)));
}

/// A run that never started was fed nothing: its loss as orphaned concludes no open turn (so its
/// owner is told of no failure), while the loss of a started run concludes the same turn lost.
#[test]
fn launch_orphaned_concludes_no_turn_but_a_runner_loss_concludes_it_lost() {
    let open_turn = || {
        let mut run = Run::enqueued();
        run.command(queue_turn()).unwrap();
        run
    };
    let orphaned = open_turn().fact(RecordRunLost::launch_orphaned(), "launch-orphaned:r");
    assert!(
        matches!(orphaned.as_slice(), [RunEvent::RunEnded(_)]),
        "no TurnConcluded for a run that never started: {orphaned:?}"
    );
    let lost = open_turn().fact(RecordRunLost::runner_lost(Vec::new()), "runner-lost:r");
    assert!(
        matches!(
            lost.as_slice(),
            [RunEvent::TurnConcluded(c), RunEvent::RunEnded(_)]
                if matches!(c.outcome, crate::TurnConcludedOutcome::Lost(_))
        ),
        "{lost:?}"
    );
}

/// Runner-lost and launch-orphaned facts record nothing on a run that has ended or was
/// never enqueued.
#[test]
fn an_orphan_fact_on_an_ended_or_unenqueued_run_records_nothing() {
    let mut ended = Run::enqueued();
    ended.fact(exited(0), "exit:r");
    assert!(ended
        .fact(RecordRunLost::runner_lost(Vec::new()), "runner-lost:r")
        .is_empty());
    assert!(ended
        .fact(RecordRunLost::launch_orphaned(), "launch-orphaned:r")
        .is_empty());
    let mut none = Run::new();
    none.bug(RecordRunLost::runner_lost(Vec::new()), "runner-lost:r");
    none.bug(RecordRunLost::launch_orphaned(), "launch-orphaned:r");
}

/// A fact resent under the same external id is a DUPLICATE and records nothing.
#[test]
fn the_same_fact_again_is_a_duplicate() {
    let mut run = Run::enqueued();
    run.fact(exited(0), "exit:r");
    let book = fact_book(exited(0), "exit:r");
    let handled = run.record(book);
    assert!(matches!(handled, Handled::Duplicate(..)));
}

/// Both an exit and a failed launch end the run, whatever the cause.
#[test]
fn every_end_revokes_the_credential_whatever_the_cause() {
    let exit = |run: &mut Run| {
        run.fact(exited(1), "exit:r");
    };
    let launch_failed = |run: &mut Run| {
        run.fact(
            RecordLaunchFailed {
                deterministic: false,
                detail: "boom".to_string(),
                diagnosis: Default::default(),
            },
            "launch:r:1",
        );
    };
    for end in [&exit as &dyn Fn(&mut Run), &launch_failed] {
        let mut run = Run::enqueued();
        assert_eq!(run.state().ended, None);
        end(&mut run);
        assert!(run.state().ended.is_some());
    }
}

/// A stop request is recorded once and only marks the run, which ends later by its own
/// exit.
#[test]
fn a_stop_request_is_recorded_once_and_does_not_end_the_run() {
    let mut run = Run::enqueued();
    let stop = RequestStop {
        reason: "user".to_string(),
        requester: None,
        cause: String::new(),
    };
    assert_eq!(run.command(stop.clone()).unwrap().len(), 1);
    assert!(run.command(stop).unwrap().is_empty());
    let state = run.state();
    assert!(state.stop_requested);
    assert_eq!(state.ended, None);
}

/// A request to stop for `cause`.
fn stop_for(cause: &str) -> RequestStop {
    RequestStop {
        reason: "why".to_string(),
        requester: None,
        cause: cause.to_string(),
    }
}

/// A stop that is final (`stopped`, `closed`) replaces one that re-hosts
/// (`drained`, `restarted`): the child is not brought back. A repeated stop, or
/// a re-hosting one after a final one, changes nothing.
#[test]
fn a_final_stop_replaces_a_stop_that_rehosts() {
    for rehosting in ["drained", "restarted"] {
        for fin in ["stopped", "closed", ""] {
            let mut run = Run::enqueued();
            assert_eq!(run.command(stop_for(rehosting)).unwrap().len(), 1);
            assert_eq!(
                run.command(stop_for(fin)).unwrap().len(),
                1,
                "{rehosting} -> {fin}"
            );
            let want = if fin.is_empty() { "stopped" } else { fin };
            assert_eq!(run.state().stop_cause, want);
            assert!(run.command(stop_for(fin)).unwrap().is_empty(), "repeated");
            assert!(
                run.command(stop_for(rehosting)).unwrap().is_empty(),
                "a re-hosting stop after a final one"
            );
            assert_eq!(run.state().stop_cause, want);
        }
        let mut run = Run::enqueued();
        run.command(stop_for(rehosting)).unwrap();
        assert!(run.command(stop_for(rehosting)).unwrap().is_empty());
    }
}

/// A final stop that arrives after the run ended for a re-host (the stop it
/// held re-hosts) is recorded too, so the re-host finds the child stopped; one
/// after a final stop is not (a person's stop after an end nobody asked for is, R1).
#[test]
fn a_final_stop_after_the_end_replaces_a_stop_that_rehosts() {
    let mut run = Run::enqueued();
    run.command(stop_for("drained")).unwrap();
    run.fact(
        RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    assert!(run.state().ended.is_some());
    assert!(run.command(stop_for("drained")).unwrap().is_empty());
    assert_eq!(run.command(stop_for("stopped")).unwrap().len(), 1);
    assert_eq!(run.state().stop_cause, "stopped");
    assert!(run.command(stop_for("stopped")).unwrap().is_empty());

    let mut unasked = Run::enqueued();
    unasked.fact(
        RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    // R1: a person's stop on a run that ended with no stop asked is recorded too (the child may
    // be about to be started again, and the stop must hold), once; a close's or a daemon's is not.
    assert!(unasked.command(stop_for("closed")).unwrap().is_empty());
    assert!(unasked.command(stop_for("drained")).unwrap().is_empty());
    assert_eq!(unasked.command(stop_for("stopped")).unwrap().len(), 1);
    assert!(unasked.command(stop_for("stopped")).unwrap().is_empty());
}

type State = (&'static str, fn() -> Run);

/// One book of every fact the run takes, and its name.
fn facts() -> Vec<(ReferenceBook, &'static str)> {
    vec![
        (
            fact_book(
                RecordRunnerStarted {
                    runtime: "claude-code".to_string(),
                    workspace: "/w".to_string(),
                    pid: 7,
                },
                "runner-started",
            ),
            "runner-started",
        ),
        (
            fact_book(
                RecordTurnStarted {
                    turn: 1,
                    message_ids: Vec::new(),
                },
                "started",
            ),
            "started",
        ),
        (fact_book(answered(1, "", ""), "completed"), "completed"),
        (
            fact_book(failed_turn(1, TurnFailureClass::EngineError, ""), "failed"),
            "failed",
        ),
        (fact_book(exited(0), "exit"), "exit"),
        (
            fact_book(
                RecordLaunchFailed {
                    deterministic: false,
                    detail: String::new(),
                    diagnosis: Default::default(),
                },
                "launch",
            ),
            "launch",
        ),
        (fact_book(fed(1, &["m-1"]), "fed"), "fed"),
        (
            fact_book(
                crate::RecordRunAskWithdrawn {
                    request_id: "toolu_1".to_string(),
                    reason: String::new(),
                },
                "ask-withdrawn",
            ),
            "ask-withdrawn",
        ),
    ]
}

/// No fact is ever rejected in any run state; a fact the run cannot use simply records
/// nothing.
#[test]
fn every_fact_applies_in_every_state() {
    // The domain's facts are not an enum the compiler can match on; the count
    // is the guard: a new fact in runs.proto fails here until it is added above.
    assert_eq!(facts().len(), 8, "one case per fact of the runs proto");
    let states: [State; 5] = [
        ("never enqueued", Run::new),
        ("enqueued", Run::enqueued),
        ("turn in flight", || {
            let mut run = Run::enqueued();
            run.command(queue_turn()).unwrap();
            run
        }),
        ("stop requested", || {
            let mut run = Run::enqueued();
            run.command(RequestStop {
                reason: "x".to_string(),
                requester: None,
                cause: String::new(),
            })
            .unwrap();
            run
        }),
        ("ended", || {
            let mut run = Run::enqueued();
            run.fact(exited(0), "exit:first");
            run
        }),
    ];
    for (state, make) in states {
        for (book, name) in facts() {
            let mut run = make();
            let handled = run.try_record(book);
            if state == "never enqueued" {
                // No host can have started on a run no enqueue created: each of its facts there is
                // a `Bug` (logged, dead-lettered), never a silent nothing.
                let failure = handled
                    .err()
                    .unwrap_or_else(|| panic!("{name} on no run is a bug"));
                assert!(
                    format!("{failure:?}").contains("runs-fact-on-no-run"),
                    "{name}: {failure:?}"
                );
                continue;
            }
            assert!(
                handled.is_ok(),
                "{name} in state {state}: {:?}",
                handled.err()
            );
        }
    }
}

/// A runner credential's digest is recorded once per kind while the run is live, a
/// digest that is not a SHA-256 is refused, and a run never enqueued records none.
#[test]
fn a_credential_digest_is_recorded_once_per_kind_and_only_while_the_run_is_live() {
    let issued = |kind, digest: u8| crate::RecordRunCredential {
        kind,
        digest: vec![digest; 32],
    };
    let mut run = Run::enqueued();
    assert_eq!(run.state().bootstrap_digest, None);
    assert_eq!(run.state().attach_digest, None);
    let boot = run.fact(
        issued(crate::CredentialKind::Bootstrap, 1),
        "credential:r:bootstrap",
    );
    assert_eq!(boot.len(), 1);
    assert_eq!(run.state().bootstrap_digest, Some(vec![1; 32]));
    assert_eq!(run.state().attach_digest, None);
    let attach = run.fact(
        issued(crate::CredentialKind::Attach, 2),
        "credential:r:attach",
    );
    assert_eq!(attach.len(), 1);
    assert_eq!(run.state().attach_digest, Some(vec![2; 32]));
    // A second issue of a kind (under another key) records nothing and
    // changes nothing: the first digest stands.
    assert!(run
        .fact(
            issued(crate::CredentialKind::Attach, 3),
            "credential:r:attach:again"
        )
        .is_empty());
    assert_eq!(run.state().attach_digest, Some(vec![2; 32]));
    // A digest that is not a SHA-256 is no credential.
    let mut fresh = Run::enqueued();
    let short = crate::RecordRunCredential {
        kind: crate::CredentialKind::Bootstrap,
        digest: vec![1; 5],
    };
    assert!(fresh.fact(short, "credential:r:short").is_empty());
    // Never enqueued: nothing to record it on.
    let mut none = Run::new();
    none.bug(
        issued(crate::CredentialKind::Bootstrap, 1),
        "credential:r:bootstrap",
    );
}

/// A run stream and a snapshot written before credential digests existed fold and
/// restore with no digest and the rest of the run as it was.
#[test]
fn a_run_stream_from_before_credentials_folds_unchanged() {
    let run = Run::enqueued();
    let state = run.state();
    assert_eq!((state.bootstrap_digest, state.attach_digest), (None, None));
    let old_anchor = crate::state_layer::RunState {
        session: SESSION.to_string(),
        incarnation: 1,
        ..Default::default()
    };
    let restored = crate::aggregate::state_of(old_anchor);
    assert_eq!(restored.attach_digest, None);
    assert_eq!(restored.bootstrap_digest, None);
}

/// The launcher's start of the runner is recorded and folded while the run is live, and
/// a run never enqueued records none.
#[test]
fn a_runner_starting_is_recorded_on_the_run_and_only_while_it_is_live() {
    let started = || RecordRunnerStarted {
        runtime: "claude-code".to_string(),
        workspace: "/w".to_string(),
        pid: 7,
    };
    let mut run = Run::enqueued();
    assert!(run.state().runner_started.is_none());
    let events = run.fact(started(), "started:r");
    assert_eq!(events.len(), 1);
    assert_eq!(
        run.state().runner_started,
        Some(crate::RunnerStartedRecorded {
            runtime: "claude-code".to_string(),
            workspace: "/w".to_string(),
            pid: 7,
        })
    );
    // Never enqueued: nothing to record it on.
    let mut none = Run::new();
    none.bug(started(), "started:r");
}

/// A terminal session's prepared launch is recorded once while the run is live, and a
/// run never enqueued records none.
#[test]
fn a_prepared_launch_is_recorded_once_and_only_while_the_run_is_live() {
    let prepared = || crate::RecordLaunchPrepared {
        launch: crate::PreparedLaunch {
            launch: vec![1, 2, 3],
            env: vec![crate::EnvEntry {
                name: "TOKEN".to_string(),
                value: crate::SealedValue { sealed: vec![9] },
            }],
        },
    };
    let mut run = Run::enqueued();
    assert!(!run.state().launch_prepared);
    assert_eq!(run.fact(prepared(), "prepared:r").len(), 1);
    assert!(run.state().launch_prepared);
    assert!(run.fact(prepared(), "prepared:r:again").is_empty(), "once");
    let mut none = Run::new();
    none.bug(prepared(), "prepared:r");
}

/// A fact for a stream holding no run is a `Bug`: a run cannot use it, and no host can have sent it.
#[test]
fn a_fact_to_a_stream_with_no_run_is_a_bug() {
    let mut run = Run::new();
    run.bug(exited(0), "exit");
}

/// The domain event a page carries.
fn event_any(page: &angzarr_embedded::v1::EventPage) -> &angzarr_embedded::Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}

// ---- the pre-launch checks, decided by the enqueue (owner rulings 73, 73c-f) ----

const BOTH: &str = "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY";

fn no_credential() -> RunRejection {
    RunRejection::NoCredential {
        engine: "claude-code".to_string(),
        variables: BOTH.to_string(),
    }
}

fn unknown(name: &str) -> RunRejection {
    RunRejection::UnknownEngine {
        name: name.to_string(),
        known: "claude-code, opencode".to_string(),
    }
}

/// A one-shot with no prompt is refused with the typed no-prompt refusal and nothing is
/// journaled.
#[test]
fn a_one_shot_with_no_prompt_is_refused_and_journals_nothing() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        prompt_given: false,
        ..one_shot()
    };
    assert_eq!(run.rejection(cmd), RunRejection::NoPrompt);
    assert_eq!(run.event_count(), 0);
}

/// A session's prompt is optional, so an interactive run without one enqueues.
#[test]
fn an_interactive_run_needs_no_prompt() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        prompt_given: false,
        ..enqueue()
    };
    assert!(run.command(cmd).is_ok());
}

/// An engine this build does not drive is refused, naming it and the engines that are
/// driven.
#[test]
fn an_engine_that_is_not_driven_is_refused_naming_it_and_the_ones_that_are() {
    for mode in [RunMode::OneShot, RunMode::Interactive] {
        let mut run = Run::new();
        let cmd = EnqueueRun {
            mode,
            engine: "bogus-engine".to_string(),
            credential: not_asked(),
            ..enqueue()
        };
        assert_eq!(run.rejection(cmd), unknown("bogus-engine"), "{mode:?}");
        assert_eq!(run.event_count(), 0);
    }
}

/// A child whose credential source is a file alone is refused, naming the built-in
/// variables to export, even when one of them is set.
#[test]
fn a_child_of_a_file_only_source_is_refused_naming_the_variables_to_export() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        credential: file_only(),
        ..one_shot()
    };
    assert_eq!(
        run.rejection(cmd),
        RunRejection::FileOnlyCredential {
            engine: "claude-code".to_string(),
            variables: BOTH.to_string(),
        }
    );
}

/// A child with none of its credential variables set is refused, while one with a
/// variable set, or on an engine that asks for none, enqueues.
#[test]
fn a_child_needs_one_of_its_variables_set_unless_its_engine_asks_for_none() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        credential: accepting(false),
        ..one_shot()
    };
    assert_eq!(run.rejection(cmd), no_credential());
    for credential in [accepting(true), not_asked()] {
        let mut run = Run::new();
        let cmd = EnqueueRun {
            credential,
            ..one_shot()
        };
        assert!(run.command(cmd).is_ok());
    }
}

/// Two failing launch checks are one launch refusal holding both in check order, with
/// the count of failed checks.
#[test]
fn two_failing_checks_are_one_launch_refused_holding_both_in_check_order() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        prompt_given: false,
        credential: accepting(false),
        ..one_shot()
    };
    let rejection = run.rejection(cmd);
    assert_eq!(
        rejection,
        RunRejection::LaunchRefused {
            refusals: vec![RunRejection::NoPrompt, no_credential()],
            fatal_findings: 0,
            findings: Vec::new(),
        }
    );
    let (code, args) = said(&rejection);
    assert_eq!(code, "runs-launch-refused");
    assert_eq!(args["count"], "2");
    assert_eq!(run.event_count(), 0);
}

/// Untrusted project-only settings refuse the launch in every mode, naming each path,
/// and nothing is journaled.
#[test]
fn untrusted_project_settings_refuse_the_launch_naming_each_path() {
    for mode in [RunMode::OneShot, RunMode::Interactive, RunMode::Structured] {
        let mut run = Run::new();
        let cmd = EnqueueRun {
            mode,
            untrusted_settings: vec![
                "agents.default.session_home".to_string(),
                "engines.claude-code.command".to_string(),
            ],
            ..one_shot()
        };
        let rejection = run.rejection(cmd);
        assert_eq!(
            rejection,
            RunRejection::UntrustedProjectSettings {
                paths: "agents.default.session_home, engines.claude-code.command".to_string(),
            },
            "{mode:?}"
        );
        let (code, args) = said(&rejection);
        assert_eq!(code, "runs-untrusted-project-settings");
        assert_eq!(
            args["paths"],
            "agents.default.session_home, engines.claude-code.command"
        );
        assert_eq!(run.event_count(), 0);
    }
}

/// The trust check runs last, so beside another refusal the untrusted settings come
/// after the rest in one launch refusal.
#[test]
fn untrusted_settings_are_the_last_refusal_of_a_launch_refused() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        prompt_given: false,
        credential: accepting(false),
        untrusted_settings: vec!["engines.claude-code.command".to_string()],
        ..one_shot()
    };
    assert_eq!(
        run.rejection(cmd),
        RunRejection::LaunchRefused {
            refusals: vec![
                RunRejection::NoPrompt,
                no_credential(),
                RunRejection::UntrustedProjectSettings {
                    paths: "engines.claude-code.command".to_string(),
                },
            ],
            fatal_findings: 0,
            findings: Vec::new(),
        }
    );
}

/// An engine nobody drives has no credential policy, so its credential evidence is not
/// judged and the refusal lists only the prompt and the engine.
#[test]
fn an_undriven_engines_credential_is_not_judged() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        prompt_given: false,
        engine: "bogus-engine".to_string(),
        credential: accepting(false),
        fatal_findings: 1,
        ..one_shot()
    };
    assert_eq!(
        run.rejection(cmd),
        RunRejection::LaunchRefused {
            refusals: vec![RunRejection::NoPrompt, unknown("bogus-engine")],
            fatal_findings: 1,
            findings: Vec::new(),
        }
    );
}

/// Fatal findings refuse the launch alone as an empty aggregate or beside another
/// refusal, counting as one failed check.
#[test]
fn fatal_findings_refuse_the_launch_beside_or_without_the_typed_refusals() {
    let mut run = Run::new();
    let alone = EnqueueRun {
        fatal_findings: 1,
        ..one_shot()
    };
    assert_eq!(
        run.rejection(alone),
        RunRejection::LaunchRefused {
            refusals: Vec::new(),
            fatal_findings: 1,
            findings: Vec::new(),
        }
    );
    assert_eq!(run.event_count(), 0);
    let mut run = Run::new();
    let beside = EnqueueRun {
        fatal_findings: 3,
        credential: accepting(false),
        ..one_shot()
    };
    let rejection = run.rejection(beside);
    assert_eq!(
        rejection,
        RunRejection::LaunchRefused {
            refusals: vec![no_credential()],
            fatal_findings: 3,
            findings: Vec::new(),
        }
    );
    // Ruling 73h: the findings are counted, not said; as checks they are one.
    assert_eq!(said(&rejection).1["count"], "2");
}

/// The evidence for the checks is the command's alone: an enqueue that passes records
/// an event with none of it on the wire.
#[test]
fn the_evidence_never_reaches_the_event() {
    let mut run = Run::new();
    let events = run.command(one_shot()).unwrap();
    let [RunEvent::RunEnqueued(enqueued)] = events.as_slice() else {
        panic!("one RunEnqueued, got {events:?}");
    };
    let wire = runs_proto::v1::RunEnqueued::from(enqueued.clone());
    let bytes = prost::Message::encode_to_vec(&wire);
    let back: runs_proto::v1::EnqueueRun = prost::Message::decode(bytes.as_slice()).unwrap();
    assert!(!back.prompt_given && back.engine.is_empty() && back.drivable_engines.is_empty());
    assert!(back.credential.is_none() && back.fatal_findings == 0);
}

// ---- the pre-launch checks judged before anything is recorded (S10, U3)

/// A launch that passes every check has no pre-launch refusal.
#[test]
fn a_launch_every_check_passes_has_no_pre_launch_refusal() {
    assert!(crate::pre_launch_refusal(&one_shot()).is_none());
}

/// The pre-launch check refuses a child with no credential set with the same typed
/// refusal and status its enqueue would answer.
#[test]
fn a_child_with_no_credential_is_refused_as_its_enqueue_would_be() {
    let child = EnqueueRun {
        mode: RunMode::Structured,
        credential: accepting(false),
        ..enqueue()
    };
    let (refusal, status) = crate::pre_launch_refusal(&child).expect("refused");
    assert_eq!(
        RunRejection::try_from(&refusal),
        Ok(RunRejection::NoCredential {
            engine: "claude-code".to_string(),
            variables: "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY".to_string(),
        })
    );
    assert_eq!(
        status,
        <crate::NoCredential as crate::Refusal>::REFUSAL_STATUS
    );
}

/// The pre-launch check refuses a child on a file-only source as its enqueue does.
#[test]
fn a_child_on_a_file_only_source_is_refused_as_its_enqueue_would_be() {
    let child = EnqueueRun {
        mode: RunMode::Structured,
        credential: file_only(),
        ..enqueue()
    };
    let (refusal, _) = crate::pre_launch_refusal(&child).expect("refused");
    assert!(matches!(
        RunRejection::try_from(&refusal),
        Ok(RunRejection::FileOnlyCredential { .. })
    ));
}

/// The fatal findings an enqueue carries are the launch refusal's findings, so a launch
/// with nobody to say them still tells.
#[test]
fn the_fatal_findings_a_command_carries_are_the_refusals() {
    let mut run = Run::new();
    let cmd = EnqueueRun {
        fatal_findings: 2,
        fatal: vec![
            crate::FatalFinding {
                text: "failed to load bundle \"hub/demo\"".to_string(),
                remedy: "run `ctxloom deps pull`".to_string(),
                finding: Default::default(),
            },
            crate::FatalFinding {
                text: "second".to_string(),
                remedy: String::new(),
                finding: Default::default(),
            },
        ],
        ..one_shot()
    };
    let RunRejection::LaunchRefused { findings, .. } = run.rejection(cmd) else {
        panic!("not an aggregate");
    };
    assert_eq!(
        findings,
        [
            crate::LaunchFinding {
                text: "failed to load bundle \"hub/demo\"".to_string(),
                remedy: "run `ctxloom deps pull`".to_string(),
                finding: Default::default(),
            },
            crate::LaunchFinding {
                text: "second".to_string(),
                remedy: String::new(),
                finding: Default::default(),
            },
        ]
    );
}

/// The pre-launch refusal of a child's hand-off holds the same findings its enqueue
/// would.
#[test]
fn the_pre_launch_refusal_holds_the_findings() {
    let cmd = EnqueueRun {
        fatal_findings: 1,
        fatal: vec![crate::FatalFinding {
            text: "t".to_string(),
            remedy: "r".to_string(),
            finding: Default::default(),
        }],
        ..one_shot()
    };
    let (typed, _) = crate::pre_launch_refusal(&cmd).expect("refused");
    let RunRejection::LaunchRefused { findings, .. } =
        RunRejection::try_from(&typed).expect("ours")
    else {
        panic!("not an aggregate");
    };
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].text, "t");
}

/// A spec as a plan makes it: every output decided once, one secret among
/// the environment, sealed.
fn launch_spec() -> crate::LaunchSpec {
    crate::LaunchSpec {
        model: "claude-sonnet-5".to_string(),
        effort: "high".to_string(),
        session_home: "session".to_string(),
        approval_timeout_seconds: Some(300),
        engine_command: "claude".to_string(),
        auth_variables: vec!["ANTHROPIC_API_KEY".to_string()],
        auth_file: String::new(),
        env: vec![crate::EnvEntry {
            name: "ANTHROPIC_API_KEY".to_string(),
            value: crate::SealedValue {
                sealed: b"sealed-to-the-launchers-key".to_vec(),
            },
        }],
        context: "FRAGMENT-BODY-testing".to_string(),
        prompt: "unicorn-prompt".to_string(),
        surfaces: crate::LaunchSurfaces {
            hooks_json: r#"{"PreToolUse":[]}"#.to_string(),
            statusline: "ctxloom".to_string(),
            deny_tools: vec!["Bash(rm:*)".to_string()],
            mcp_servers: vec![crate::McpSpec {
                name: "docs".to_string(),
                url: "https://docs.example/mcp".to_string(),
                headers: vec![crate::EnvEntry {
                    name: "Authorization".to_string(),
                    value: crate::SealedValue {
                        sealed: b"sealed-header".to_vec(),
                    },
                }],
                ..Default::default()
            }],
            ..Default::default()
        },
        git_user: crate::GitIdentity {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        },
        runtime: "host".to_string(),
        client_program: crate::ClientProgram {
            name: "ctxloom".to_string(),
            directory: "/opt/ctxloom".to_string(),
        },
        user_settings_sequence: Some(4),
        ..Default::default()
    }
}

/// A terminal session's grant and launch spec are journaled on the enqueue event just
/// as a child's and a one-shot's are.
#[test]
fn a_terminal_runs_grant_and_spec_are_recorded_alike() {
    let mut run = Run::new();
    let events = run
        .command(EnqueueRun {
            mode: RunMode::Interactive,
            grant: Some(grant()),
            spec: Some(launch_spec()),
            ..enqueue()
        })
        .unwrap();
    let [RunEvent::RunEnqueued(enqueued)] = events.as_slice() else {
        panic!("one RunEnqueued: {events:?}");
    };
    assert_eq!(enqueued.grant, Some(grant()));
    assert_eq!(enqueued.spec, Some(launch_spec()));
}

/// A stream whose last event is a purge tombstone holds no run, so a new enqueue on it
/// succeeds as the first of a new run.
#[test]
fn an_enqueue_on_a_stream_closed_by_a_purge_is_accepted() {
    let mut run = Run::enqueued();
    assert!(run.purge() > 0, "events deleted");
    run.command(enqueue()).expect("the stream holds no run");
    assert!(run.state().mode.is_some());
}

/// A distill outcome is recorded once, only for a run whose spec marks it a distill and
/// that has an answer.
#[test]
fn a_distills_outcome_is_recorded_once_for_an_answered_distill_run_alone() {
    let outcome = || crate::RecordDistillWritten {
        end: Vec::new(),
        notices: Vec::new(),
    };
    let purposed = |run: &mut Run| {
        let mut command = enqueue();
        command.spec = Some(crate::LaunchSpec {
            distill: Some(crate::DistillPurpose {
                reference: "demo#fragments/x".to_string(),
                kind: "fragment".to_string(),
                digest: "d".to_string(),
                etag: "1".to_string(),
                cwd: "/work".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        });
        run.command(command).unwrap();
    };
    let mut run = Run::new();
    purposed(&mut run);
    assert!(
        run.fact(outcome(), "distill:r").is_empty(),
        "no answer yet: nothing to write"
    );
    run.command(queue_turn()).unwrap();
    run.fact(answered(1, "", "COMPRESSED"), "turn:r:1:concluded");
    assert_eq!(run.state().answer.as_deref(), Some("COMPRESSED"));
    assert_eq!(run.fact(outcome(), "distill:r").len(), 1);
    assert!(run.state().distill_written);
    assert!(run.fact(outcome(), "distill:r:again").is_empty(), "once");
    // An ordinary run's answer is no distill's.
    let mut plain = Run::enqueued();
    plain.command(queue_turn()).unwrap();
    plain.fact(answered(1, "", "x"), "turn:r:1:concluded");
    assert!(plain.fact(outcome(), "distill:r").is_empty());
}

/// The diagnosis a host gives an end fact is recorded on RunEnded itself, and a run
/// ended without one records none.
#[test]
fn the_diagnosis_an_end_fact_carries_is_recorded_on_the_run_ended() {
    let diagnosis = || crate::RunDiagnosis {
        exit_status: 48,
        code: "run-application-turn-failed".to_string(),
        args: vec![crate::DiagnosticArg {
            name: "class".to_string(),
            text: "rate-limited".to_string(),
        }],
        refusals: vec![crate::RunDiagnostic {
            code: "runs-no-prompt".to_string(),
            args: Vec::new(),
        }],
        notices: vec![crate::RunDiagnostic {
            code: "a-notice".to_string(),
            args: Vec::new(),
        }],
    };
    let mut run = Run::enqueued();
    let events = run.fact(
        RecordRunExited {
            detail: String::new(),
            code: 1,
            signal: 0,
            diagnosis: diagnosis(),
        },
        "exit:r",
    );
    let [crate::RunEvent::RunEnded(ended)] = events.as_slice() else {
        panic!("one end: {events:?}");
    };
    let d = diagnosis();
    assert_eq!(ended.exit_status, d.exit_status);
    assert_eq!(ended.code, d.code);
    assert_eq!(
        (ended.args.clone(), ended.refusals.clone()),
        (d.args, d.refusals)
    );
    assert_eq!(ended.notices, d.notices);
    assert_eq!(ended.exit_code, Some(1), "the engine's own exit is kept");

    let mut failed = Run::enqueued();
    let events = failed.fact(
        RecordLaunchFailed {
            deterministic: false,
            detail: "d".to_string(),
            diagnosis: diagnosis(),
        },
        "failed:r",
    );
    let [crate::RunEvent::RunEnded(ended)] = events.as_slice() else {
        panic!("one end: {events:?}");
    };
    assert_eq!(ended.code, "run-application-turn-failed");
    assert_eq!(ended.detail, "d");

    // A sweep's end, and an end with no diagnosis, say none.
    let mut plain = Run::enqueued();
    let events = plain.fact(exited(0), "exit:r");
    let [crate::RunEvent::RunEnded(ended)] = events.as_slice() else {
        panic!("one end: {events:?}");
    };
    assert!((ended.code.is_empty() && ended.exit_status == 0) && ended.notices.is_empty());
}

/// What the daemon says of a run after its end is one separate fact recorded once, and
/// a run never enqueued records none.
#[test]
fn what_is_said_after_the_end_is_recorded_once_and_apart_from_the_end() {
    let said = || crate::RecordRunNoticed {
        notices: vec![crate::RunDiagnostic {
            code: "library-application-notice-checkout-left".to_string(),
            args: Vec::new(),
        }],
    };
    let mut none = Run::new();
    none.bug(said(), "noticed:r");
    let mut run = Run::enqueued();
    run.fact(exited(0), "exit:r");
    let events = run.fact(said(), "noticed:r");
    assert!(
        matches!(events.as_slice(), [crate::RunEvent::RunNoticed(n)] if n.notices.len() == 1),
        "{events:?}"
    );
    assert!(
        run.fact(said(), "noticed:r:again").is_empty(),
        "once, however it is keyed"
    );
}

/// Two asks of a full run: one answered with its options and alarm, one
/// withdrawn with neither.
fn full_asks() -> Vec<crate::RunAsk> {
    vec![
        crate::RunAsk {
            request_id: "toolu_1".to_string(),
            ask_id: "ask-tidy-wren".to_string(),
            engine: "claude-code".to_string(),
            tool_name: "Bash".to_string(),
            options: vec![crate::ApprovalOption {
                id: "allow-once".to_string(),
                kind: crate::OptionKind::AllowOnce,
                label: "Allow".to_string(),
                rule: "Bash(ls)".to_string(),
                engine_option_id: String::new(),
            }],
            status: crate::AskStatus::Answered("allow-once".to_string()),
            alarm_id: "run-ask-expiry:r:toolu_1".to_string(),
            expires: Some(angzarr_embedded::Timestamp {
                seconds: 402,
                nanos: 5,
            }),
            grant: Some(crate::GrantRequest {
                want: crate::TreeGrant {
                    tree: "users/me/library".to_string(),
                    paths: vec!["content/a.md".to_string()],
                    access: crate::GrantAccess::Write,
                    ops: vec![crate::GrantOp::ReplaceFile],
                    etag_required: true,
                    max_changes: 1,
                    origin: String::new(),
                },
                reason: "notes".to_string(),
            }),
        },
        crate::RunAsk {
            request_id: "toolu_2".to_string(),
            ask_id: "ask-calm-fox".to_string(),
            engine: "opencode".to_string(),
            tool_name: "Edit".to_string(),
            options: Vec::new(),
            status: crate::AskStatus::Withdrawn,
            alarm_id: String::new(),
            expires: None,
            grant: None,
        },
    ]
}

/// A footprint that reads the home library.
fn read_footprint() -> crate::Footprint {
    crate::Footprint {
        trees: vec![crate::TreeGrant {
            tree: "users/me/library".to_string(),
            paths: vec!["content/".to_string()],
            access: crate::GrantAccess::Read,
            ops: Vec::new(),
            etag_required: false,
            max_changes: 0,
            origin: "default".to_string(),
        }],
    }
}

/// A run with every field of its state set to something its default is not.
fn open_turns() -> Vec<crate::OpenTurn> {
    vec![
        crate::OpenTurn {
            turn: 9,
            message_ids: vec!["m-1".to_string()],
            delivery: crate::TurnDelivery::Steer,
            started: true,
            fed: vec!["m-2".to_string()],
            messages: Vec::new(),
        },
        crate::OpenTurn {
            turn: 12,
            message_ids: Vec::new(),
            delivery: crate::TurnDelivery::Wake,
            started: false,
            fed: Vec::new(),
            messages: Vec::new(),
        },
    ]
}

fn requester() -> crate::Requester {
    crate::Requester {
        project_id: "p-1".to_string(),
        session: "s-2".to_string(),
    }
}

fn full_run() -> RunState {
    RunState {
        session: SESSION.to_string(),
        incarnation: 3,
        mode: Some(RunMode::OneShot),
        face: Some(crate::Face::Terminal),
        owner: Some(requester()),
        harp: "amber-swift-owl".to_string(),
        engine: "claude-code".to_string(),
        loadout: Some(crate::Loadout {
            trees: vec!["t".to_string()],
            bundles: vec!["b".to_string()],
            files: vec![crate::LoadedFile {
                tree: "t".to_string(),
                path: "p".to_string(),
                content_id: "id".to_string(),
            }],
            agent: String::new(),
            profiles: Vec::new(),
        }),
        loadout_epoch: 4,
        bootstrap_digest: Some(vec![5; 32]),
        attach_digest: Some(vec![6; 32]),
        runner_started: Some(crate::RunnerStartedRecorded {
            runtime: "container".to_string(),
            workspace: "/w".to_string(),
            pid: 77,
        }),
        launch_prepared: true,
        turn_in_flight: Some(9),
        turns: open_turns(),
        stop_requested: true,
        stop_cause: "drained".to_string(),
        stop_requester: Some(requester()),
        clears: vec!["c-1".to_string()],
        refusals: std::collections::BTreeMap::from([("m-2".to_string(), 2)]),
        given_up: vec!["m-3".to_string()],
        ended: Some(crate::EndCause::Drained),
        grant: Some(Grant {
            mcp_servers: vec!["ctxloom".to_string()],
            permissions: "{}".to_string(),
            footprint: Some(read_footprint()),
            ..Default::default()
        }),
        lease: Some(crate::Lease {
            holder: "daemon:5".to_string(),
            ttl_seconds: 30,
            expires: Some(angzarr_embedded::Timestamp {
                seconds: 1_700_000_000,
                nanos: 5,
            }),
        }),
        distill: Some(crate::DistillPurpose {
            reference: "r".to_string(),
            kind: "fragment".to_string(),
            digest: "d".to_string(),
            etag: "e".to_string(),
            cwd: "/c".to_string(),
            ..Default::default()
        }),
        answer: Some("42".to_string()),
        distill_written: true,
        title: Some(crate::TitlePurpose {
            session: SESSION.to_string(),
            project_id: "p-1".to_string(),
            retitle: "rt".to_string(),
            attempt: 2,
            inputs: "in".to_string(),
        }),
        native_bound: true,
        noticed: true,
        asks: full_asks(),
        viewed_trees: Vec::new(),
    }
}

/// Every field of a folded run survives the anchor round trip, none dropped or
/// defaulted.
#[test]
fn a_run_with_every_field_set_is_the_run_its_anchor_restores() {
    let run = full_run();
    assert_eq!(
        crate::aggregate::state_of(crate::aggregate::anchor_of(&run)),
        run
    );
    let empty = RunState::default();
    assert_eq!(
        crate::aggregate::state_of(crate::aggregate::anchor_of(&empty)),
        empty
    );
}

/// A run kept as its state message's bytes is restored whole, every field of it, and an empty run
/// too: what a read model that keeps its runs outside the stream restores from.
#[test]
fn a_run_with_every_field_set_is_the_run_its_bytes_restore() {
    let run = full_run();
    assert_eq!(
        RunState::from_wire_bytes(&run.to_wire_bytes()).unwrap(),
        run
    );
    let empty = RunState::default();
    assert_eq!(
        RunState::from_wire_bytes(&empty.to_wire_bytes()).unwrap(),
        empty
    );
}

/// Bytes that are no state are refused, and so are the bytes of a state of an earlier shape: the
/// holder refolds from the events, nothing is migrated.
#[test]
fn test_bytes_that_are_no_run_or_a_run_of_an_earlier_shape_are_refused() {
    use angzarr_embedded::markup::DomainMessage as _;
    use prost::Message as _;
    assert!(matches!(
        RunState::from_wire_bytes(&[0xff, 0xff, 0xff]),
        Err(crate::StateBytesError::Undecodable(_))
    ));
    let mut anchor = crate::aggregate::anchor_of(&full_run());
    anchor.schema = 0;
    let earlier = anchor.to_wire().encode_to_vec();
    assert_eq!(
        RunState::from_wire_bytes(&earlier),
        Err(crate::StateBytesError::Superseded {
            held: 0,
            now: crate::ANCHOR_SCHEMA
        })
    );
}

/// Restoring a snapshot of a folded run yields the run the fold made.
#[test]
fn a_run_restored_from_its_snapshot_is_the_run_the_fold_made() {
    use crate::domain::Run as _;
    let mut run = Run::enqueued();
    run.command(queue_turn()).unwrap();
    let folded = run.harness.state();
    assert!(folded.state().turn_in_flight.is_some());
    let anchor = folded.0.snapshot().expect("a run offers a snapshot");
    let mut restored = RunAggregate::default();
    restored.restore(anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}

/// A snapshot written before the open turns held `started` and `fed` is refused, so the run
/// refolds from its events instead of owing again what an old snapshot forgot was consumed; a
/// snapshot of this build restores.
#[test]
fn test_a_snapshot_of_an_earlier_shape_is_not_restored() {
    use crate::domain::Run as _;
    let mut run = Run::enqueued();
    run.command(queue_turn()).unwrap();
    let mut anchor = run.harness.state().0.snapshot().expect("a snapshot");
    assert!(RunAggregate::default().restore(anchor.clone()).is_ok());
    anchor.schema = 0;
    assert!(RunAggregate::default().restore(anchor).is_err());
}

/// A run's end owes again the messages of a turn recorded and not started (handed, not taken),
/// and the steers joined to a started turn, but not the own messages of a turn the engine started.
#[test]
fn test_unfinished_leaves_out_the_own_messages_of_a_started_turn() {
    let mut run = Run::enqueued();
    let turn = |id: &str| QueueTurn {
        message_ids: vec![id.to_string()],
        ..queue_turn()
    };
    run.command(turn("taken")).unwrap();
    run.fact(
        RecordTurnStarted {
            turn: 0,
            message_ids: vec!["taken".to_string()],
        },
        "turn:r:taken:started",
    );
    run.command(QueueTurn {
        delivery: crate::TurnDelivery::Steer,
        ..turn("steer")
    })
    .unwrap();
    run.command(QueueTurn {
        delivery: crate::TurnDelivery::Interrupt,
        ..turn("handed")
    })
    .unwrap();
    assert_eq!(run.state().unfinished(), ["steer", "handed"]);
}

/// A turn queued on a run that was never enqueued is refused `NoRun`, so a turn is always
/// numbered by a page after the run's enqueue (>= 1), and 0 stays the "unnamed" turn.
#[test]
fn test_a_turn_queued_on_a_run_never_enqueued_is_refused_no_run() {
    let mut run = Run::new();
    let (code, _) = run.command(queue_turn()).unwrap_err();
    assert_eq!(code, "runs-no-run");
    let mut enqueued = Run::enqueued();
    assert!(enqueued.command(queue_turn()).is_ok());
}

/// A run lost owes again what its sweeper ended failed first (no longer open) with what it still
/// holds open, once each.
#[test]
fn test_a_lost_runs_end_owes_the_sweepers_unfinished_with_its_own() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["held".to_string()],
        ..queue_turn()
    })
    .unwrap();
    let events = run.fact(
        RecordRunLost::runner_lost(vec![owed("swept"), owed("held")]),
        "runner-lost:r",
    );
    let [RunEvent::TurnConcluded(lost), RunEvent::RunEnded(ended)] = events.as_slice() else {
        panic!("the open turn lost, then RunEnded, got {events:?}");
    };
    assert!(matches!(lost.outcome, TurnConcludedOutcome::Lost(_)));
    assert_eq!(lost.message_ids, ["held"]);
    assert_eq!(ended.unfinished, ["held", "swept"]);
}

/// A steer joined to a turn and recorded fed (the runner handed it to the engine) is consumed when
/// the run ends by its runner's exit: it is not owed again, so a re-host that resumes the same
/// conversation is never handed it a second time.
#[test]
fn test_a_fed_steer_is_not_owed_again_when_the_run_ends() {
    let mut run = Run::enqueued();
    let turn = |id: &str, delivery| QueueTurn {
        message_ids: vec![id.to_string()],
        delivery,
        ..queue_turn()
    };
    run.command(turn("head", crate::TurnDelivery::Wake))
        .unwrap();
    run.command(turn("steer", crate::TurnDelivery::Steer))
        .unwrap();
    run.command(turn("unfed-steer", crate::TurnDelivery::Steer))
        .unwrap();
    run.fact(
        RecordTurnFed {
            turn: 0,
            message_ids: vec!["steer".to_string()],
        },
        "fed:steer",
    );
    let events = run.fact(exited(0), "exit:r");
    let [RunEvent::RunEnded(ended)] = events.as_slice() else {
        panic!("one RunEnded, got {events:?}");
    };
    assert_eq!(ended.unfinished, ["head", "unfed-steer"]);
}

/// A run LOST fails every turn still open as lost, and owes again every message of every turn it
/// had open, fed or not: a fed one may never have reached the engine (the kill came between the
/// record and the tell) or be held in its memory, and an unanswered message is sent again as a
/// new delivery. The messages of a turn the engine started are owed too, marked as a retry (see
/// `test_a_lost_run_owes_a_started_turns_messages_again_marked_as_a_retry`).
#[test]
fn test_a_lost_run_fails_its_open_turns_and_owes_every_message_again() {
    let mut run = Run::enqueued();
    let turn = |id: &str, delivery| QueueTurn {
        message_ids: vec![id.to_string()],
        delivery,
        ..queue_turn()
    };
    run.command(turn("started", crate::TurnDelivery::Wake))
        .unwrap();
    run.command(turn("steer", crate::TurnDelivery::Steer))
        .unwrap();
    run.command(turn("unfed-steer", crate::TurnDelivery::Steer))
        .unwrap();
    run.fact(
        RecordTurnStarted {
            turn: 1,
            message_ids: vec!["started".to_string()],
        },
        "started:1",
    );
    run.fact(
        RecordTurnFed {
            turn: 0,
            message_ids: vec!["steer".to_string()],
        },
        "fed:steer",
    );
    let events = run.fact(RecordRunLost::runner_lost(Vec::new()), "runner-lost:r");
    let lost: Vec<(u64, TurnFailureClass, &[String])> = events
        .iter()
        .filter_map(|event| match event {
            RunEvent::TurnConcluded(concluded)
                if matches!(concluded.outcome, TurnConcludedOutcome::Lost(_)) =>
            {
                Some((
                    concluded.turn,
                    TurnFailureClass::RunnerLost,
                    concluded.message_ids.as_slice(),
                ))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        lost.iter()
            .map(|(turn, class, _)| (*turn, *class))
            .collect::<Vec<_>>(),
        [
            (1, TurnFailureClass::RunnerLost),
            (2, TurnFailureClass::RunnerLost),
            (3, TurnFailureClass::RunnerLost)
        ],
        "every open turn fails lost: {events:?}"
    );
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("the run ends last: {events:?}");
    };
    assert_eq!(ended.unfinished, ["started", "steer", "unfed-steer"]);
}

/// The messages of a turn the engine STARTED are owed a run again when the run is lost, as a new
/// delivery marked as a retry of the lost turn (the engine may have partly done the work); the
/// messages of a turn it never started, fed or not, are owed unmarked; each once, though the
/// sweeper reports the same ones beside what the run holds.
#[test]
fn test_a_lost_run_owes_a_started_turns_messages_again_marked_as_a_retry() {
    let mut run = Run::enqueued();
    let turn = |id: &str| QueueTurn {
        message_ids: vec![id.to_string()],
        ..queue_turn()
    };
    run.command(turn("started")).unwrap();
    run.command(turn("fed")).unwrap();
    run.command(turn("waiting")).unwrap();
    run.fact(
        RecordTurnStarted {
            turn: 1,
            message_ids: vec!["started".to_string()],
        },
        "started:1",
    );
    run.fact(
        RecordTurnFed {
            turn: 2,
            message_ids: vec!["fed".to_string()],
        },
        "fed:fed",
    );
    let events = run.fact(
        RecordRunLost::runner_lost(vec![owed("started"), owed("waiting")]),
        "runner-lost:r",
    );
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("the run ends last: {events:?}");
    };
    let owing: Vec<(&str, bool)> = ended
        .unfinished_messages
        .iter()
        .map(|m| (m.message_id.as_str(), m.retry))
        .collect();
    assert_eq!(
        owing,
        [("started", true), ("fed", false), ("waiting", false)],
        "each once; only the started turn's is a retry: {ended:?}"
    );
    assert_eq!(ended.unfinished, ["started", "fed", "waiting"]);
}

/// A run that ends otherwise than lost (its runner exited) still owes nothing of a turn the engine
/// started: that turn ended with the engine.
#[test]
fn test_a_run_that_exits_owes_no_started_turns_message() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["started".to_string()],
        ..queue_turn()
    })
    .unwrap();
    run.fact(
        RecordTurnStarted {
            turn: 1,
            message_ids: vec!["started".to_string()],
        },
        "started:1",
    );
    let events = run.fact(exited(0), "exit:r");
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("the run ends last: {events:?}");
    };
    assert!(ended.unfinished.is_empty(), "{ended:?}");
}

/// A turn queued as a retry says so in its event, and what the run owes again of it keeps the mark
/// at whatever end, so a retry lost before it started is still handed over as one.
#[test]
fn test_a_retry_turn_keeps_its_mark_when_the_run_ends() {
    let mut run = Run::enqueued();
    let events = run
        .command(QueueTurn {
            message_ids: vec!["again".to_string()],
            retry: true,
            ..queue_turn()
        })
        .unwrap();
    assert!(
        matches!(&events[..], [RunEvent::TurnQueued(queued)] if queued.retry),
        "{events:?}"
    );
    let events = run.fact(exited(0), "exit:r");
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("the run ends last: {events:?}");
    };
    let owing: Vec<(&str, bool)> = ended
        .unfinished_messages
        .iter()
        .map(|m| (m.message_id.as_str(), m.retry))
        .collect();
    assert_eq!(owing, [("again", true)]);
}

/// A turn recorded fed whose engine start never landed is "recorded fed but never taken": lost,
/// not re-sent. Only what was never fed is owed again.
#[test]
fn test_a_turn_fed_but_not_started_is_not_owed_again_when_the_run_ends() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["fed".to_string()],
        ..queue_turn()
    })
    .unwrap();
    run.fact(
        RecordTurnFed {
            turn: 0,
            message_ids: vec!["fed".to_string()],
        },
        "fed:fed",
    );
    assert!(run.state().unfinished().is_empty());
}

/// A message recorded fed and then recorded refused (the engine would not take it, or only held it)
/// was never handed over: the run's end owes it again, as a new delivery; a refused message later
/// recorded fed again (the refusal was retried and taken) is consumed.
#[test]
fn test_a_fed_message_the_engine_refused_is_owed_again_until_it_is_fed_again() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["m1".to_string()],
        ..queue_turn()
    })
    .unwrap();
    run.fact(fed(1, &["m1"]), "fed:r:1:m1:1");
    assert!(run.state().unfinished().is_empty());
    run.fact(
        crate::RecordFeedRefused {
            turn: 1,
            message_ids: vec!["m1".to_string()],

            held_lost: false,
        },
        "refused:r:1:m1:1",
    );
    assert_eq!(run.state().unfinished(), ["m1"]);
    run.fact(fed(1, &["m1"]), "refed:r:1:m1");
    assert!(run.state().unfinished().is_empty());
}

/// A clear queued on a live run is recorded once per clear id, so a hand-over repeated at
/// every trigger queues it once; a run never enqueued or ended refuses it.
#[test]
fn test_a_clear_is_queued_once_on_a_live_run_and_refused_on_none() {
    let queue = |id: &str| crate::QueueClear {
        clear_id: id.to_string(),
        session: SESSION.to_string(),
    };
    let mut never = Run::new();
    let (code, _) = never.command(queue("c1")).unwrap_err();
    assert_eq!(code, "runs-no-run");

    let mut run = Run::enqueued();
    let events = run.command(queue("c1")).unwrap();
    assert!(
        matches!(&events[..], [RunEvent::ClearQueued(q)] if q.clear_id == "c1" && q.session == SESSION),
        "{events:?}"
    );
    assert!(run.command(queue("c1")).unwrap().is_empty(), "once per id");
    assert_eq!(run.command(queue("c2")).unwrap().len(), 1);
}

/// A clear recorded fed (handed to the engine) is a fact of the run, recorded on an enqueued run.
#[test]
fn test_a_clear_recorded_fed_is_a_fact_of_the_run() {
    let mut run = Run::enqueued();
    let events = run.fact(
        crate::RecordClearFed {
            clear_id: "c1".to_string(),
        },
        "clear-fed:r:c1",
    );
    assert!(
        matches!(&events[..], [RunEvent::ClearFed(f)] if f.clear_id == "c1"),
        "{events:?}"
    );
    let mut never = Run::new();
    never.bug(
        crate::RecordClearFed {
            clear_id: "c1".to_string(),
        },
        "clear-fed:r:c1",
    );
}

/// The grant of one outage warning, recorded at an attach, is a fact of a live run: it says the
/// runner may warn its engine once when the daemon is gone.
#[test]
fn test_an_outage_warning_granted_at_an_attach_is_a_fact_of_the_live_run() {
    let mut run = Run::enqueued();
    let events = run.fact(
        crate::RecordOutageWarnGranted { attach: 2 },
        "outage-warn:r:2",
    );
    assert!(
        matches!(&events[..], [RunEvent::OutageWarnGated(g)] if g.attach == 2 && g.kind == crate::OutageWarnKind::Granted),
        "{events:?}"
    );
    let mut never = Run::new();
    never.bug(
        crate::RecordOutageWarnGranted { attach: 2 },
        "outage-warn:r:2",
    );
}

/// The grant of one attach is keyed apart from the next attach's, and by the run it is of.
#[test]
fn test_the_outage_warning_grant_key_names_the_run_and_the_attach() {
    assert_eq!(crate::outage_warn_key("r", 2), "outage-warn:r:2");
    assert_ne!(
        crate::outage_warn_key("r", 2),
        crate::outage_warn_key("r", 3)
    );
}

/// That the daemon is back after a warned outage is a fact of a live run, keyed by the attach.
#[test]
fn test_the_daemon_back_after_a_warned_outage_is_a_fact_of_the_live_run() {
    let mut run = Run::enqueued();
    let events = run.fact(
        crate::RecordOutageWarnWithdrawn { attach: 2 },
        "outage-back:r:2",
    );
    assert!(
        matches!(&events[..], [RunEvent::OutageWarnGated(g)] if g.attach == 2 && g.kind == crate::OutageWarnKind::Withdrawn),
        "{events:?}"
    );
    let mut never = Run::new();
    never.bug(
        crate::RecordOutageWarnWithdrawn { attach: 2 },
        "outage-back:r:2",
    );
    assert_eq!(crate::outage_back_key("r", 2), "outage-back:r:2");
}

fn owed(id: &str) -> crate::OwedMessage {
    crate::OwedMessage {
        message_id: id.to_string(),
        delivery: crate::TurnDelivery::Wake,
        requester: None,
        retry: false,
    }
}

/// What a run's end owes again keeps each message's delivery and requester: a parent's steer comes
/// back as that parent's steer, an urgent message as urgent, a plain wake from the user as a wake.
#[test]
fn test_a_run_end_owes_each_message_with_its_delivery_and_requester() {
    let parent = crate::Requester {
        project_id: "p".to_string(),
        session: "parent".to_string(),
    };
    let mut run = Run::enqueued();
    let queue = |id: &str, delivery, requester: Option<crate::Requester>| QueueTurn {
        message_ids: vec![id.to_string()],
        delivery,
        requester,
        ..queue_turn()
    };
    run.command(queue("head", crate::TurnDelivery::Wake, None))
        .unwrap();
    run.command(queue(
        "steer",
        crate::TurnDelivery::Steer,
        Some(parent.clone()),
    ))
    .unwrap();
    run.command(queue(
        "urgent",
        crate::TurnDelivery::Urgent,
        Some(parent.clone()),
    ))
    .unwrap();
    let events = run.fact(RecordRunLost::runner_lost(Vec::new()), "runner-lost:r");
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("the run ends last: {events:?}");
    };
    let kept: Vec<_> = ended
        .unfinished_messages
        .iter()
        .map(|m| (m.message_id.as_str(), m.delivery, m.requester.clone()))
        .collect();
    assert_eq!(
        kept,
        [
            ("head", crate::TurnDelivery::Wake, None),
            ("steer", crate::TurnDelivery::Steer, Some(parent.clone())),
            ("urgent", crate::TurnDelivery::Urgent, Some(parent)),
        ]
    );
}

/// A message the engine refuses `FEED_GIVE_UP_AFTER` times in a row is given up: the run records
/// that it owes it no more, with its delivery and requester, so the session holds it as a new
/// delivery; a fed record in between starts the count again. A refusal that never stops leaves a
/// bounded number of events.
#[test]
fn test_a_message_refused_too_many_times_in_a_row_is_given_up() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["m1".to_string()],
        delivery: crate::TurnDelivery::Steer,
        ..queue_turn()
    })
    .unwrap();
    let refuse = |run: &mut Run, n: u32| {
        run.fact(
            crate::RecordFeedRefused {
                turn: 1,
                message_ids: vec!["m1".to_string()],

                held_lost: false,
            },
            &format!("refused:r:1:m1:{n}"),
        )
    };
    for n in 1..crate::FEED_GIVE_UP_AFTER {
        let events = refuse(&mut run, n);
        assert!(
            matches!(&events[..], [RunEvent::FeedRefused(_)]),
            "{events:?}"
        );
    }
    run.fact(fed(1, &["m1"]), "fed:r:1:m1:again");
    for n in 1..crate::FEED_GIVE_UP_AFTER {
        let events = refuse(&mut run, 100 + n);
        assert!(
            matches!(&events[..], [RunEvent::FeedRefused(_)]),
            "{events:?}"
        );
    }
    let events = refuse(&mut run, 200);
    let [RunEvent::FeedRefused(_), RunEvent::FeedGaveUp(gave)] = events.as_slice() else {
        panic!("a refusal and a give-up, got {events:?}");
    };
    assert_eq!(gave.message_ids, ["m1"]);
    assert_eq!(gave.session, SESSION);
    assert_eq!(gave.messages[0].delivery, crate::TurnDelivery::Steer);
    // Terminal: the run's end owes it to no new run, so it is never delivered a second time.
    assert!(run.state().unfinished().is_empty(), "{:?}", run.state());
    let events = run.fact(exited(0), "exit:given-up");
    let [RunEvent::RunEnded(ended)] = events.as_slice() else {
        panic!("the run ends: {events:?}");
    };
    assert!(ended.unfinished.is_empty(), "{ended:?}");
}

/// A steer joined to a turn, handed over and then held by the engine (recorded unhanded), is consumed
/// once the engine takes it (its turn start names it): the run's end never owes it again, so it is
/// never re-sent into the conversation that already holds it.
#[test]
fn test_a_held_steer_the_engine_later_takes_is_not_owed_again_when_the_run_ends() {
    let mut run = Run::enqueued();
    let turn = |id: &str, delivery| QueueTurn {
        message_ids: vec![id.to_string()],
        delivery,
        ..queue_turn()
    };
    run.command(turn("head", crate::TurnDelivery::Wake))
        .unwrap();
    run.command(turn("steer", crate::TurnDelivery::Steer))
        .unwrap();
    run.fact(fed(1, &["steer"]), "fed:steer");
    run.fact(
        crate::RecordFeedRefused {
            turn: 2,
            message_ids: vec!["steer".to_string()],

            held_lost: false,
        },
        "refused:steer",
    );
    assert!(
        run.state().unfinished().contains(&"steer".to_string()),
        "held: owed"
    );
    run.fact(
        RecordTurnStarted {
            turn: 0,
            message_ids: vec!["steer".to_string()],
        },
        "started:steer",
    );
    assert!(
        !run.state().unfinished().contains(&"steer".to_string()),
        "taken: consumed"
    );
}

/// A message refused (or held) and then handed again is recorded fed under the key of its attempt, so
/// the second record is not a DUPLICATE: it folds, the run's end owes nothing, and the refusal count
/// starts again. Under the first attempt's key it would be dropped and the message owed for good.
#[test]
fn test_a_refused_message_handed_again_is_recorded_fed_under_its_attempts_key() {
    let mut run = Run::enqueued();
    run.command(QueueTurn {
        message_ids: vec!["m1".to_string()],
        ..queue_turn()
    })
    .unwrap();
    let ids = ["m1".to_string()];
    let key = |attempt| crate::turn_fed_key_attempt("r", 1, &ids, attempt);
    run.fact(fed(1, &["m1"]), &key(0));
    run.fact(
        crate::RecordFeedRefused {
            turn: 1,
            message_ids: vec!["m1".to_string()],

            held_lost: false,
        },
        "refused:r:1:m1:1:0",
    );
    assert_eq!(run.state().unfinished(), ["m1"]);
    assert_ne!(key(0), key(1), "another attempt, another key");
    let events = run.fact(fed(1, &["m1"]), &key(1));
    assert!(matches!(&events[..], [RunEvent::TurnFed(_)]), "{events:?}");
    assert!(run.state().unfinished().is_empty());
    assert!(run.state().refusals.is_empty(), "the count starts again");
}
