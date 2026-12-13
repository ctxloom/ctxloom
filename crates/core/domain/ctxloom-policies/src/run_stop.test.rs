//! The run-stop policy end to end: a session aggregate and a run aggregate
//! over one in-memory store, driven through `Kernel::handle`, which runs the
//! policy steps a committed event sets off.

use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{
    command_page, event_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid,
};
use angzarr_embedded::{
    Any, CommandBookExt as _, Handled, Kernel, OnRetryable, Payload, Registry, Sampled, StreamRef,
};
use runs::{
    run_root, CredentialEvidence, EnqueueRun, Face as RunFace, RecordRunExited, RunAggregate,
    RunCommand, RunEvent, RunMode, RUN_DOMAIN,
};
use sessions::{
    CloseSession, MintSession, Origin, RecordIncarnationEnded, RecordWatchOpened, SessionAggregate,
    SessionCommand, SessionRef, SESSION_DOMAIN,
};

const SESSION_BYTES: [u8; 16] = [7; 16];
const OWNER: &str = "owner-session";

fn session_root() -> Uuid {
    Uuid::from_bytes(SESSION_BYTES)
}

/// The session's id as the run stream names it.
fn session_text() -> String {
    session_root().to_string()
}

fn session_cover() -> Cover {
    Cover {
        domain: SESSION_DOMAIN.to_string(),
        root: Some(session_root()),
        edition: None,
    }
}

fn run_cover(incarnation: u32) -> Cover {
    Cover {
        domain: RUN_DOMAIN.to_string(),
        root: Some(run_root(&session_text(), incarnation)),
        edition: None,
    }
}

/// The two aggregates and the policy under test, over one store.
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
    fn kernel(&self) -> Kernel<'_> {
        Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        })
    }

    fn handle_session(&self, book: CommandBook, sampled: &Sampled) -> Handled {
        ready(
            self.kernel()
                .handle::<SessionAggregate, _>(&self.store, book, sampled),
        )
        .unwrap_or_else(|failure| panic!("{failure:?}"))
    }

    fn handle_run(&mut self, book: CommandBook) {
        let sampled = self.samples.next_sample();
        ready(
            self.kernel()
                .handle::<RunAggregate, _>(&self.store, book, &sampled),
        )
        .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// A session of `owner` (a driven child) or none (a primary), watched when
    /// a primary so that it takes a wake.
    fn mint(&mut self, owner: Option<&str>) {
        let command = MintSession {
            harp: "amber-swift-owl".to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work/proj".to_string(),
            output_dir: "/home/Documents/ctxloom/proj/amber-swift-owl".to_string(),
            engine: "claude-code".to_string(),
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
        if owner.is_none() {
            let watch = RecordWatchOpened {
                watcher: "mcp:1".to_string(),
            };
            let sampled = self.samples.next_sample();
            self.handle_session(
                fact_book(session_cover(), watch, "watch:s:mcp:1:open"),
                &sampled,
            );
        }
    }

    /// The user's (or `by`'s) close of the session.
    fn close(&mut self, by: Option<&str>) {
        let sampled = self.samples.next_sample();
        self.close_as(by, &sampled);
    }

    /// The close under `sampled`'s command id: the same sampled again is a
    /// resend of the same command.
    fn close_as(&mut self, by: Option<&str>, sampled: &Sampled) -> Handled {
        let command = CloseSession {
            cause: "closed".to_string(),
            requester: by.map(session_ref),
        };
        self.handle_session(
            CommandBook::command_of(session_cover(), &SessionCommand::from(command)),
            sampled,
        )
    }

    /// The stops requested on the run of `incarnation`.
    fn stops(&self, incarnation: u32) -> Vec<runs::StopRequested> {
        self.run_events(incarnation)
            .into_iter()
            .filter_map(|event| match event {
                RunEvent::StopRequested(stop) => Some(stop),
                _ => None,
            })
            .collect()
    }

    /// The events on the run stream of `incarnation`, in order.
    fn run_events(&self, incarnation: u32) -> Vec<RunEvent> {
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

    /// The first incarnation's run, enqueued as a terminal's.
    fn enqueue_run(&mut self) {
        self.handle_run(CommandBook::command_of(
            run_cover(1),
            &RunCommand::from(enqueue()),
        ));
    }

    /// The session records that its open incarnation ended.
    fn end_incarnation(&mut self) {
        let ended = RecordIncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
            unfinished: Vec::new(),

            unfinished_messages: Vec::new(),
        };
        let sampled = self.samples.next_sample();
        self.handle_session(fact_book(session_cover(), ended, "inc:1:end"), &sampled);
    }

    /// The first run exits.
    fn end_run(&mut self) {
        let exited = RecordRunExited {
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        };
        self.handle_run(fact_book(run_cover(1), exited, "exit:r"));
    }
}

fn session_ref(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

fn fact_book(cover: Cover, fact: impl DomainMessage, external_id: &str) -> CommandBook {
    CommandBook {
        cover: Some(cover),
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
    }
}

/// A terminal run's enqueue, its checks passing.
fn enqueue() -> EnqueueRun {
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

/// The user's close of a session with a run open asks that run to stop: one
/// `StopRequested` on the run of the open incarnation, cause `closed`, with no
/// requester (the user).
#[test]
fn test_close_of_session_with_open_run_requests_its_stop() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.close(None);
    let stops = world.stops(1);
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(stops[0].cause, "closed");
    assert_eq!(stops[0].reason, "closed");
    assert_eq!(stops[0].requester, None);
}

/// The requester that closed the session is carried onto the stop, as the
/// run's `Requester`.
#[test]
fn test_close_by_another_session_names_it_as_the_stop_requester() {
    let mut world = World::new();
    world.mint(Some(OWNER));
    world.enqueue_run();
    world.close(Some(OWNER));
    let stops = world.stops(1);
    assert_eq!(stops.len(), 1, "{stops:?}");
    let requester = stops[0].requester.as_ref().expect("a requester");
    assert_eq!(requester.session, OWNER);
    assert_eq!(requester.project_id, "calm-otter");
}

/// A close with no incarnation open names no run, so nothing is sent: the
/// run's stream stays empty of stops.
#[test]
fn test_close_with_no_open_incarnation_sends_no_stop() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.end_incarnation();
    world.close(None);
    assert!(world.stops(1).is_empty());
}

/// A redelivery of the same close event is a DUPLICATE: the stop is derived
/// from the policy's name and the event, so the run records one stop.
#[test]
fn test_redelivered_close_event_stops_the_run_once() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    let sampled = world.samples.next_sample();
    let first = world.close_as(None, &sampled);
    assert!(matches!(first, Handled::Applied(_)));
    let again = world.close_as(None, &sampled);
    assert!(matches!(again, Handled::Duplicate(..)), "a resend");
    assert_eq!(world.stops(1).len(), 1);
}

/// A run that already ended has nothing to stop: the close records no stop on
/// it and the run stays as it ended.
#[test]
fn test_close_after_the_run_ended_records_no_stop() {
    let mut world = World::new();
    world.mint(None);
    world.enqueue_run();
    world.end_run();
    world.close(None);
    assert!(world.stops(1).is_empty());
}

/// `register` puts the close-stops-run policy on the registry.
#[test]
fn test_register_adds_the_close_stops_run_policy() {
    let mut registry = Registry::new();
    super::register(&mut registry);
    assert!(registry
        .catalog()
        .policy_names()
        .any(|name| name == "ctxloom-policies::close_stops_run"));
}
