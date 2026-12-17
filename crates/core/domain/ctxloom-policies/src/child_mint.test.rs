//! The child-mint policy end to end: the session aggregate over one in-memory
//! store, driven through `Kernel::handle`, which runs the policy steps each
//! committed event sets off.

use crate::testing::{accepted, SessionAdapter};
use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::testing::{block_on_ready as ready, Driven, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, ReferenceBook, Uuid};
use angzarr_embedded::{
    CommandBookExt as _, Handled, Kernel, OnRetryable, Payload, Registry, Sampled, StreamRef,
};
use sessions::{
    AgentLaunch, LaunchChild, MintSession, Origin, SessionAggregate, SessionCommand, SessionEvent,
    SessionName, SessionRef, TargetTrust, SESSION_DOMAIN,
};

const PROJECT: &str = "calm-otter";
const CHILD_HARP: &str = "amber-swift-owl";
const OWNER_BYTES: [u8; 16] = [7; 16];

fn owner_root() -> Uuid {
    Uuid::from_bytes(OWNER_BYTES)
}

fn owner_text() -> String {
    owner_root().to_string()
}

fn child_name() -> SessionName {
    SessionName::new(PROJECT, CHILD_HARP).unwrap()
}

fn session_cover(root: Uuid) -> Cover {
    Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    }
}

fn owner_ref() -> SessionRef {
    SessionRef {
        project_id: PROJECT.to_string(),
        session: owner_text(),
    }
}

struct World {
    registry: Registry,
    store: MemoryStore,
    samples: Samples,
}

impl World {
    /// An owner with an open incarnation, and the policies registered.
    fn new() -> World {
        let mut registry = Registry::new();
        sessions::register_session(&mut registry, SessionAggregate::default).unwrap();
        crate::register(&mut registry);
        let mut world = World {
            registry,
            store: MemoryStore::new(),
            samples: Samples::starting_at(100),
        };
        world.session(
            owner_root(),
            MintSession {
                harp: "brisk-wren".to_string(),
                project_id: PROJECT.to_string(),
                project_dir: "/work/proj".to_string(),
                output_dir: "/out/brisk-wren".to_string(),
                engine: "claude-code".to_string(),
                origin: Origin::Session,
                started_at: None,
                depth: 0,
                owner: None,
                workspace: String::new(),
                title: None,
                runtime: String::new(),
            },
        );
        world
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

    fn handle_session(&mut self, book: CommandBook) -> Handled {
        let sampled = self.samples.next_sample();
        accepted(ready(
            Driven::new(self.kernel()).handle::<SessionAdapter, _>(&self.store, book, &sampled),
        ))
    }

    /// `book`, a fact of a session, recorded at the next sample.
    fn record_session(&mut self, book: ReferenceBook) -> Handled {
        let sampled = self.samples.next_sample();
        ready(Driven::new(self.kernel()).record::<SessionAdapter, _>(&self.store, book, &sampled))
            .unwrap_or_else(|failure| panic!("{failure:?}"))
    }

    fn session(&mut self, root: Uuid, command: impl Into<SessionCommand>) -> Handled {
        self.handle_session(CommandBook::command_of(
            session_cover(root),
            &command.into(),
        ))
    }

    /// The launch the daemon records on the child's own stream at hand-off.
    fn record_launch(&mut self) {
        let launch = AgentLaunch {
            owner: Some(owner_ref()),
            harp: CHILD_HARP.to_string(),
            engine: "claude-code".to_string(),
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            ..AgentLaunch::default()
        };
        let book = sessions::agent_launch_book(&child_name().uid(), launch).unwrap();
        self.record_session(book);
    }

    fn launch_child(&mut self) -> Handled {
        let sampled = self.samples.next_sample();
        self.launch_child_as(&sampled)
    }

    /// The owner's launch under `sampled`'s command id: the same sampled
    /// again is a resend of the same command.
    fn launch_child_as(&mut self, sampled: &Sampled) -> Handled {
        let command = SessionCommand::from(LaunchChild {
            child_project_id: PROJECT.to_string(),
            child_session: child_name().uid(),
            child_root: "/work/proj".to_string(),
            trust: TargetTrust {
                same_project: true,
                trusted: false,
            },
            delegation_limit: 4,
            requester: None,
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            harp: CHILD_HARP.to_string(),
            output_dir: format!("/out/{CHILD_HARP}"),
        });
        accepted(ready(
            Driven::new(self.kernel()).handle::<SessionAdapter, _>(
                &self.store,
                CommandBook::command_of(session_cover(owner_root()), &command),
                sampled,
            ),
        ))
    }

    fn session_events(&self, root: Uuid) -> Vec<SessionEvent> {
        let cover = session_cover(root);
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

    fn child_events(&self) -> Vec<SessionEvent> {
        self.session_events(child_name().root())
    }
}

/// The names of the events, in order.
fn names(events: &[SessionEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|event| match event {
            SessionEvent::AgentLaunched(_) => "AgentLaunched",
            SessionEvent::SessionMinted(_) => "SessionMinted",
            SessionEvent::IncarnationOwed(_) => "IncarnationOwed",
            SessionEvent::SessionClosed(_) => "SessionClosed",
            SessionEvent::ChildAdmitted(_) => "ChildAdmitted",
            SessionEvent::ChildReleased(_) => "ChildReleased",
            _ => "other",
        })
        .collect()
}

/// An admitted child is minted once, with the admission's evidence, owing its
/// first incarnation.
#[test]
fn test_admitted_child_is_minted_once() {
    let mut world = World::new();
    world.record_launch();
    world.launch_child();
    assert_eq!(
        names(&world.child_events()),
        ["AgentLaunched", "SessionMinted", "IncarnationOwed"]
    );
    let SessionEvent::SessionMinted(minted) = &world.child_events()[1] else {
        panic!("not a mint");
    };
    assert_eq!(minted.harp, CHILD_HARP);
    assert_eq!(minted.output_dir, format!("/out/{CHILD_HARP}"));
    assert_eq!(minted.project_dir, "/work/proj");
    assert_eq!(minted.depth, 1);
    assert_eq!(minted.owner, Some(owner_ref()));
    assert_eq!(minted.runtime, "host");
}

/// A resend of the owner's launch repeats neither the admission nor the mint.
#[test]
fn test_resent_launch_repeats_nothing() {
    let mut world = World::new();
    world.record_launch();
    world.launch_child();
    let before = world.child_events().len();
    let again = world.launch_child();
    assert!(matches!(
        again,
        Handled::Applied(_) | Handled::Duplicate(..)
    ));
    assert_eq!(world.child_events().len(), before);
}

/// RACE (forced): the admission is delivered to the policy a SECOND time under
/// a command id of its own (the owner's launch resent under a new key), after
/// the child was minted. The mint finds its own child there and records
/// nothing: the child survives, and the owner still holds it (no
/// `ChildReleased`).
#[test]
fn test_a_redelivered_admission_never_kills_a_minted_child() {
    let mut world = World::new();
    world.record_launch();
    world.launch_child();
    let minted = world.child_events();
    // A second admission of the same child, under a new command id: the
    // owner admits it again (its fold already holds the child) and the policy
    // sends a second mint under a new id.
    world.launch_child();
    assert_eq!(world.child_events(), minted, "the child is untouched");
    let owner = world.session_events(owner_root());
    assert!(
        !names(&owner).contains(&"ChildReleased"),
        "{:?}",
        names(&owner)
    );
}

/// A mint another owner's session answers fails the launch on the owner: it
/// records the launch failed (the refusal's code) and holds the child no
/// more, and nothing is dead-lettered.
#[test]
fn test_a_real_refusal_of_the_mint_fails_the_launch_on_the_owner() {
    let mut world = World::new();
    world.record_launch();
    // Another owner's session holds the name's stream.
    world.session(
        child_name().root(),
        MintSession {
            harp: CHILD_HARP.to_string(),
            project_id: PROJECT.to_string(),
            project_dir: "/work/other".to_string(),
            output_dir: "/out/other".to_string(),
            engine: "claude-code".to_string(),
            origin: Origin::Session,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        },
    );
    world.launch_child();
    let owner = world.session_events(owner_root());
    let released = owner
        .iter()
        .find_map(|event| match event {
            SessionEvent::ChildReleased(released) => Some(released),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the owner released the child: {:?}", names(&owner)));
    assert_eq!(released.cause, sessions::ReleaseCause::LaunchFailed);
    assert_eq!(released.detail, "sessions-session-exists");
    let lettered = ready(angzarr_embedded::DeadLetterStore::dead_lettered(
        &world.store,
        SESSION_DOMAIN,
    ))
    .unwrap();
    assert!(lettered.is_empty(), "{lettered:?}");
}

/// A child whose launch record was never written is refused by its mint,
/// naming the field: the launch fails on the owner, never silently.
#[test]
fn test_a_mint_with_no_launch_record_fails_the_launch_on_the_owner() {
    let mut world = World::new();
    world.launch_child();
    let owner = world.session_events(owner_root());
    let released = owner
        .iter()
        .find_map(|event| match event {
            SessionEvent::ChildReleased(released) => Some(released),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the owner released the child: {:?}", names(&owner)));
    assert_eq!(released.detail, "sessions-child-target-missing");
    assert!(world.child_events().is_empty());
}
