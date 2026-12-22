//! The message-to-turn policy end to end: a session aggregate and a run
//! aggregate over one in-memory store, driven through `Kernel::handle`, which
//! runs the policy steps a committed event sets off.

use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, ReferenceBook, Uuid};
use angzarr_embedded::Driven;
use angzarr_embedded::{
    CommandBookExt as _, Handled, Kernel, OnRetryable, Payload, Registry, Sampled, StreamRef,
};
use runs::{
    run_root, CredentialEvidence, EnqueueRun, Face as RunFace, RecordRunExited, RunAggregate,
    RunCommand, RunEvent, RunMode, RUN_DOMAIN,
};
use sessions::{
    Delivery, MintSession, Origin, RecordIncarnationEnded, SendMessage, SessionAggregate,
    SessionCommand, SessionEvent, SessionRef, SESSION_DOMAIN,
};

pub(crate) use crate::testing::fact_book;
use crate::testing::{accepted, RunAdapter, SessionAdapter};

const SESSION_BYTES: [u8; 16] = [7; 16];
const OWNER: &str = "owner-session";

fn session_root() -> Uuid {
    Uuid::from_bytes(SESSION_BYTES)
}

/// The session's id as the run stream names it.
pub(crate) fn session_text() -> String {
    session_root().to_string()
}

pub(crate) fn session_cover() -> Cover {
    Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(session_root()),
        edition: None,
    }
}

pub(crate) fn run_cover(incarnation: u32) -> Cover {
    Cover {
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(run_root(&session_text(), incarnation)),
        edition: None,
    }
}

/// The registry of the two aggregates alone, without a policy.
pub(crate) fn bare_registry() -> Registry {
    let mut registry = Registry::new();
    sessions::register_session(&mut registry, SessionAggregate::default).unwrap();
    runs::register_run(&mut registry, RunAggregate::default).unwrap();
    registry
}

/// The two aggregates and the policy under test, over one store.
pub(crate) struct World {
    pub(crate) registry: Registry,
    pub(crate) store: MemoryStore,
    pub(crate) samples: Samples,
}

impl World {
    pub(crate) fn new() -> World {
        let mut registry = bare_registry();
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
    pub(crate) fn kernel(&self) -> Kernel<'_> {
        Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        })
    }

    pub(crate) fn handle_session(&self, book: CommandBook, sampled: &Sampled) -> Handled {
        accepted(ready(
            Driven::new(self.kernel()).handle::<SessionAdapter, _>(&self.store, book, sampled),
        ))
    }

    /// `book`, a fact of the session, recorded at `sampled`.
    pub(crate) fn record_session(&self, book: ReferenceBook, sampled: &Sampled) -> Handled {
        ready(Driven::new(self.kernel()).record::<SessionAdapter, _>(&self.store, book, sampled))
            .unwrap_or_else(|failure| panic!("{failure:?}"))
    }

    pub(crate) fn handle_run(&mut self, book: CommandBook) {
        let sampled = self.samples.next_sample();
        accepted(ready(Driven::new(self.kernel()).handle::<RunAdapter, _>(
            &self.store,
            book,
            &sampled,
        )));
    }

    /// `book`, a fact of the run, recorded at the next sample.
    pub(crate) fn record_run(&mut self, book: ReferenceBook) {
        let sampled = self.samples.next_sample();
        ready(Driven::new(self.kernel()).record::<RunAdapter, _>(&self.store, book, &sampled))
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// `book`, a fact of the run, recorded at the next sample by a process that dies as it
    /// commits: a kernel alone hands no receiver anything.
    pub(crate) fn record_run_then_die(&mut self, book: ReferenceBook) {
        let sampled = self.samples.next_sample();
        ready(
            self.kernel()
                .record::<RunAdapter, _>(&self.store, book, &sampled),
        )
        .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// A session of `owner` (a driven child) or none (a primary), watched when
    /// a primary so that it takes a wake.
    pub(crate) fn mint(&mut self, owner: Option<&str>) {
        self.mint_on(owner, "claude-code");
    }

    /// As [`World::mint`], on the engine `engine`.
    pub(crate) fn mint_on(&mut self, owner: Option<&str>, engine: &str) {
        let command = MintSession {
            harp: "amber-swift-owl".to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work/proj".to_string(),
            output_dir: "/home/Documents/ctxloom/proj/amber-swift-owl".to_string(),
            engine: engine.to_string(),
            origin: Origin::Session,
            started_at: None,
            depth: u32::from(owner.is_some()),
            owner: owner.map(session_ref),
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        };
        let sampled = self.samples.next_sample();
        self.handle_session(
            CommandBook::command_of(session_cover(), &SessionCommand::from(command)),
            &sampled,
        );
    }

    /// Send message `id` under a fresh command id.
    pub(crate) fn send(&mut self, id: &str) {
        let sampled = self.samples.next_sample();
        self.send_as(id, &sampled);
    }

    /// Send message `id` under `sampled`'s command id: the same sampled again
    /// is a resend of the same command.
    fn send_as(&mut self, id: &str, sampled: &Sampled) -> Handled {
        let command = SendMessage {
            message_id: id.to_string(),
            delivery: Delivery::Wake,
            text: format!("text of {id}"),
            requester: None,
            in_reply_to: None,
            record_unwakeable: false,
            sender_turn: None,
            notice_of: None,
        };
        self.handle_session(
            CommandBook::command_of(session_cover(), &SessionCommand::from(command)),
            sampled,
        )
    }

    /// The events on the run stream of `incarnation`, in order.
    pub(crate) fn run_events(&self, incarnation: u32) -> Vec<RunEvent> {
        let cover = run_cover(incarnation);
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
            Some(event_page::Body::Event(event)) => RunEvent::from_any(event).unwrap(),
            other => panic!("not a domain event: {other:?}"),
        })
        .collect()
    }

    /// The events on the session stream, in order.
    pub(crate) fn session_events(&self) -> Vec<SessionEvent> {
        let cover = session_cover();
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

    /// The turns queued on the run of `incarnation`.
    pub(crate) fn turns(&self, incarnation: u32) -> Vec<runs::TurnQueued> {
        self.run_events(incarnation)
            .into_iter()
            .filter_map(|event| match event {
                RunEvent::TurnQueued(queued) => Some(queued),
                _ => None,
            })
            .collect()
    }

    /// The owner asks the child's engine to clear.
    pub(crate) fn clear(&mut self, clear_id: &str) {
        let command = sessions::ClearChild {
            clear_id: clear_id.to_string(),
            requester: None,
        };
        let sampled = self.samples.next_sample();
        self.handle_session(
            CommandBook::command_of(session_cover(), &SessionCommand::from(command)),
            &sampled,
        );
    }

    /// The daemon records the clear `clear_id` handed.
    pub(crate) fn clear_handed(&mut self, clear_id: &str) {
        let fact = sessions::RecordClearHanded {
            clear_id: clear_id.to_string(),
        };
        let sampled = self.samples.next_sample();
        self.record_session(
            fact_book(session_cover(), fact, &format!("clear-handed:s:{clear_id}")),
            &sampled,
        );
    }

    /// The first incarnation's run, enqueued as a terminal's.
    pub(crate) fn enqueue_run(&mut self) {
        self.enqueue_incarnation(1);
    }

    /// Incarnation `incarnation`'s run, enqueued as a terminal's.
    pub(crate) fn enqueue_incarnation(&mut self, incarnation: u32) {
        self.handle_run(CommandBook::command_of(
            run_cover(incarnation),
            &RunCommand::from(EnqueueRun {
                incarnation,
                ..enqueue()
            }),
        ));
    }

    /// The session records that its open incarnation ended.
    pub(crate) fn end_incarnation(&mut self) {
        let ended = RecordIncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
            unfinished: Vec::new(),

            unfinished_messages: Vec::new(),
            failure: None,
        };
        let sampled = self.samples.next_sample();
        self.record_session(fact_book(session_cover(), ended, "inc:1:end"), &sampled);
    }

    /// The session records that its open incarnation was lost (`orphaned`: a fresh incarnation
    /// follows) owing `messages` again.
    pub(crate) fn lose_incarnation_owing(&mut self, messages: Vec<sessions::UnhandedMessage>) {
        let ended = RecordIncarnationEnded {
            incarnation: 1,
            cause: "orphaned".to_string(),
            unfinished: messages.iter().map(|m| m.message_id.clone()).collect(),
            unfinished_messages: messages,
            failure: None,
        };
        let sampled = self.samples.next_sample();
        self.record_session(fact_book(session_cover(), ended, "inc:1:lost"), &sampled);
    }

    /// The first run exits.
    pub(crate) fn end_run(&mut self) {
        let exited = RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        };
        self.record_run(fact_book(run_cover(1), exited, "exit:r"));
    }
}

fn session_ref(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

/// A terminal run's enqueue, its checks passing.
pub(crate) fn enqueue() -> EnqueueRun {
    EnqueueRun {
        session: session_text(),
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
        face: Some(RunFace::Terminal),
        owner: None,
        harp: String::new(),
        open_incarnation: None,
        location: None,
    }
}

/// A message to a terminal session whose run is open queues exactly one turn
/// on that run, addressed to the session and carrying the message.
#[test]
fn test_message_to_open_terminal_session_queues_one_turn_on_its_run() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.send("m1");
    let turns = world.turns(1);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0].message_ids, ["m1"]);
    assert_eq!(turns[0].session, session_text());
    assert_eq!(turns[0].delivery, runs::TurnDelivery::Wake);
}

/// A resend of the same command is a DUPLICATE on the session, and the turn
/// its first send queued is not queued again.
#[test]
fn test_resend_of_the_same_message_queues_nothing_more() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    let sampled = world.samples.next_sample();
    let first = world.send_as("m1", &sampled);
    assert!(matches!(first, Handled::Applied(_)));
    let again = world.send_as("m1", &sampled);
    assert!(matches!(again, Handled::Duplicate(..)), "a resend");
    assert_eq!(world.turns(1).len(), 1);
}

/// A message to a driven child whose run is open queues one turn on that
/// run, as a terminal session's does: the driven face is routed by the same
/// policy.
#[test]
fn test_driven_message_queues_one_turn_on_its_run() {
    let mut world = World::new();
    world.mint(Some(OWNER));
    world.enqueue_run();
    world.send("m1");
    let turns = world.turns(1);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0].message_ids, ["m1"]);
    assert_eq!(turns[0].session, session_text());
}

/// A message to a driven opencode child queues exactly one turn on its run, as a claude-code
/// child's does, and a resend of the same command queues no second.
#[test]
fn test_message_to_a_driven_opencode_child_queues_one_turn_once() {
    let mut world = World::new();
    world.mint_on(Some(OWNER), "opencode");
    world.enqueue_run();
    let sampled = world.samples.next_sample();
    let first = world.send_as("m1", &sampled);
    assert!(matches!(first, Handled::Applied(_)));
    let again = world.send_as("m1", &sampled);
    assert!(matches!(again, Handled::Duplicate(..)), "a resend");
    let turns = world.turns(1);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0].message_ids, ["m1"]);
}

/// A message to a session with no open run owes the next run and queues
/// nothing: it records run 0.
#[test]
fn test_message_to_session_with_no_open_run_queues_nothing() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.end_incarnation();
    world.send("m1");
    assert!(world.turns(1).is_empty());
}

/// A run that has ended refuses the turn; the refusal is answered as a
/// `HandRefused` on the session, naming the message, the run and the typed
/// refusal. The message stays pending: nothing delivers it, and no turn lands
/// on the ended run.
#[test]
fn test_message_to_ended_run_is_recorded_refused_and_stays_pending() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    // The run ends before the run-end policy has recorded the session's end
    // (the window W4-3's policy closes): the incarnation is still open, so
    // the message is addressed to an ended run, which refuses its turn.
    let full = std::mem::replace(&mut world.registry, bare_registry());
    world.end_run();
    world.registry = full;
    world.send("m1");
    assert!(world.turns(1).is_empty());
    let events = world.session_events();
    let refused: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::HandRefused(sessions::HandRefused {
                refused: sessions::HandRefusedRefused::Turn(refused),
            }) => Some(refused),
            _ => None,
        })
        .collect();
    assert_eq!(refused.len(), 1, "{events:?}");
    assert_eq!(refused[0].message_id, "m1");
    assert_eq!(refused[0].run, run_root(&session_text(), 1).to_string());
    assert_eq!(refused[0].reason, "RunIsEnded");
}

/// The same message id sent twice, under two command ids, is one message: one
/// `MessageSent` and one turn on the run.
#[test]
fn test_same_message_id_sent_twice_queues_one_turn() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.send("m1");
    world.send("m1");
    let sent = world
        .session_events()
        .into_iter()
        .filter(|event| matches!(event, SessionEvent::MessageSent(_)))
        .count();
    assert_eq!(sent, 1);
    assert_eq!(world.turns(1).len(), 1);
}
