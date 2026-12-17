//! The child-mint policies end to end: the session and name-claim aggregates
//! over one in-memory store, driven through `Kernel::handle`, which runs the
//! policy steps each committed event sets off.

use crate::testing::{accepted, NameClaimAdapter, SessionAdapter};
use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::testing::{block_on_ready as ready, Driven, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, ReferenceBook, Uuid};
use angzarr_embedded::{
    CommandBookExt as _, Handled, Kernel, OnRetryable, Payload, Registry, Sampled, StreamRef,
};
use sessions::{
    AdmitInternalChild, AgentLaunch, ClaimName, LaunchChild, MintSession, NameClaimAggregate,
    NameClaimCommand, NameClaimEvent, Origin, SessionAggregate, SessionCommand, SessionEvent,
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
        sessions::register_name_claim(&mut registry, NameClaimAggregate::default).unwrap();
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

    /// A name's claim made directly, as another session's mint makes it.
    fn claim(&mut self, session: &str) {
        let name = child_name();
        let command = NameClaimCommand::from(ClaimName {
            project_id: PROJECT.to_string(),
            harp: CHILD_HARP.to_string(),
            session: session.to_string(),
        });
        let cover = Cover {
            aggregate: "session-names".to_string(),
            root: Some(name.root()),
            edition: None,
        };
        let sampled = self.samples.next_sample();
        accepted(ready(
            Driven::new(self.kernel()).handle::<NameClaimAdapter, _>(
                &self.store,
                CommandBook::command_of(cover, &command),
                &sampled,
            ),
        ));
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

    fn admit_internal(&mut self) -> Handled {
        self.session(
            owner_root(),
            AdmitInternalChild {
                child_project_id: PROJECT.to_string(),
                child_session: child_name().uid(),
                child_root: "/work/proj".to_string(),
                harp: CHILD_HARP.to_string(),
                output_dir: format!("/out/{CHILD_HARP}"),
                requester: None,
            },
        )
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

    fn claims(&self) -> Vec<NameClaimEvent> {
        let cover = Cover {
            aggregate: "session-names".to_string(),
            root: Some(child_name().root()),
            edition: None,
        };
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
            Some(event_page::Body::Event(event)) => NameClaimEvent::from_any(event).unwrap(),
            other => panic!("not a domain event: {other:?}"),
        })
        .collect()
    }
}

/// The names of the events, in order.
fn names(events: &[SessionEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|event| match event {
            SessionEvent::AgentLaunched(_) => "AgentLaunched",
            SessionEvent::ChildAdmissionRecorded(_) => "ChildAdmissionRecorded",
            SessionEvent::SessionMinted(_) => "SessionMinted",
            SessionEvent::IncarnationOwed(_) => "IncarnationOwed",
            SessionEvent::ChildAdmitted(_) => "ChildAdmitted",
            SessionEvent::ChildLaunchFailed(_) => "ChildLaunchFailed",
            _ => "other",
        })
        .collect()
}

/// An admitted child has its admission recorded, its name claimed and then
/// itself minted, each exactly once, in that order.
#[test]
fn test_admitted_child_is_claimed_then_minted_once() {
    let mut world = World::new();
    world.record_launch();
    world.launch_child();
    assert_eq!(
        names(&world.child_events()),
        [
            "AgentLaunched",
            "ChildAdmissionRecorded",
            "SessionMinted",
            "IncarnationOwed"
        ]
    );
    assert_eq!(world.claims().len(), 1);
    let SessionEvent::SessionMinted(minted) = &world.child_events()[2] else {
        panic!("not a mint");
    };
    assert_eq!(minted.harp, CHILD_HARP);
    assert_eq!(minted.output_dir, format!("/out/{CHILD_HARP}"));
    assert_eq!(minted.depth, 1);
    assert_eq!(minted.owner, Some(owner_ref()));
}

/// A resend of the owner's launch repeats neither the admission, the claim
/// nor the mint.
#[test]
fn test_resent_launch_repeats_nothing() {
    let mut world = World::new();
    world.record_launch();
    world.launch_child();
    let before = (world.child_events().len(), world.claims().len());
    let again = world.launch_child();
    assert!(matches!(
        again,
        Handled::Applied(_) | Handled::Duplicate(..)
    ));
    assert_eq!(
        (world.child_events().len(), world.claims().len()),
        before,
        "{:?}",
        names(&world.child_events())
    );
}

/// A name another session holds fails the launch on the owner: the owner
/// records the child's launch failed and holds it no more, the child is not
/// minted, and nothing is dead-lettered.
#[test]
fn test_taken_name_fails_the_launch_on_the_owner() {
    let mut world = World::new();
    world.record_launch();
    world.claim("another-session");
    world.launch_child();
    let owner = world.session_events(owner_root());
    assert!(
        names(&owner).contains(&"ChildLaunchFailed"),
        "{:?}",
        names(&owner)
    );
    assert!(!names(&world.child_events()).contains(&"SessionMinted"));
    for domain in [SESSION_DOMAIN, "session-names"] {
        let lettered = ready(angzarr_embedded::DeadLetterStore::dead_lettered(
            &world.store,
            domain,
        ))
        .unwrap();
        assert!(lettered.is_empty(), "{domain}: {lettered:?}");
    }
}

/// An internal child takes no name claim: it is minted straight off its
/// recorded admission.
#[test]
fn test_internal_child_is_minted_without_a_name_claim() {
    let mut world = World::new();
    world.record_launch();
    world.admit_internal();
    assert_eq!(
        names(&world.child_events()),
        [
            "AgentLaunched",
            "ChildAdmissionRecorded",
            "SessionMinted",
            "IncarnationOwed"
        ]
    );
    assert!(world.claims().is_empty());
}

/// A name's claim answered by a session that is no child's (a primary's own
/// mint follows its claim) mints nothing.
#[test]
fn test_claim_of_a_non_child_mints_nothing() {
    let mut world = World::new();
    let stranger = child_name().uid();
    world.claim(&stranger);
    assert!(world.child_events().is_empty());
}
