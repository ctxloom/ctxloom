//! The child-mint policy end to end: the session aggregate over one in-memory
//! store, driven through `Kernel::handle`, which runs the policy steps each
//! committed event sets off.

use crate::testing::{accepted, SessionAdapter};
use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, Uuid};
use angzarr_embedded::Driven;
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

    fn session(&mut self, root: Uuid, command: impl Into<SessionCommand>) -> Handled {
        self.handle_session(CommandBook::command_of(
            session_cover(root),
            &command.into(),
        ))
    }

    /// The sealed launch the owner's `LaunchChild` carries: the daemon's
    /// handler sealed its environment before the command reached the owner.
    fn sealed_launch() -> AgentLaunch {
        AgentLaunch {
            owner: Some(owner_ref()),
            harp: CHILD_HARP.to_string(),
            engine: "claude-code".to_string(),
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            env: vec![sessions::ChildEnvEntry {
                name: "ANTHROPIC_API_KEY".to_string(),
                sealed: b"sealed-to-the-projects-key".to_vec(),
                plain: String::new(),
            }],
            ..AgentLaunch::default()
        }
    }

    fn launch_child(&mut self) -> Handled {
        let sampled = self.samples.next_sample();
        self.launch_child_as(&sampled)
    }

    /// The owner's launch under `sampled`'s command id: the same sampled
    /// again is a resend of the same command.
    fn launch_child_as(&mut self, sampled: &Sampled) -> Handled {
        let book = Self::launch_book(Some(World::sealed_launch()));
        accepted(ready(
            Driven::new(self.kernel()).handle::<SessionAdapter, _>(&self.store, book, sampled),
        ))
    }

    /// The owner's launch of the child, carrying `launch`.
    fn launch_book(launch: Option<AgentLaunch>) -> CommandBook {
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
            launch,
        });
        CommandBook::command_of(session_cover(owner_root()), &command)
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
    world.launch_child();
    assert_eq!(
        names(&world.child_events()),
        ["SessionMinted", "AgentLaunched", "IncarnationOwed"]
    );
    let SessionEvent::SessionMinted(minted) = &world.child_events()[0] else {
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
    let notice = released.notice.as_ref().expect("the refusal is kept");
    assert_eq!(notice.code, "sessions-session-exists");
    assert_eq!(notice.pairs(), vec![("harp", CHILD_HARP)]);
    assert_eq!(released.child_harp, CHILD_HARP);
    let lettered = ready(angzarr_embedded::DeadLetterStore::dead_lettered(
        &world.store,
        SESSION_DOMAIN,
    ))
    .unwrap();
    assert!(lettered.is_empty(), "{lettered:?}");
}

/// A launch the owner refuses (here: it carries no launch) leaves NO stream
/// for the child: nothing was written on it before the admission, so no
/// orphan stream holds a secret.
#[test]
fn test_a_refused_launch_leaves_no_stream_for_the_child() {
    let mut world = World::new();
    let sampled = world.samples.next_sample();
    let answer = ready(Driven::new(world.kernel()).handle::<SessionAdapter, _>(
        &world.store,
        World::launch_book(None),
        &sampled,
    ));
    assert!(
        !matches!(answer, Ok(angzarr_embedded::Answer::Accepted(_))),
        "the launch is refused: {answer:?}"
    );
    assert!(world.child_events().is_empty(), "no stream for the child");
    let owner = world.session_events(owner_root());
    assert!(
        !names(&owner).contains(&"ChildAdmitted"),
        "{:?}",
        names(&owner)
    );
}

/// The child's stream holds its sealed environment only after the mint: the
/// admission on the owner carries it, the child's stream holds nothing until
/// the mint records it as the child's own `AgentLaunched`.
#[test]
fn test_the_childs_stream_holds_the_sealed_env_only_after_the_mint() {
    let mut world = World::new();
    assert!(world.child_events().is_empty(), "before the launch");
    world.launch_child();
    let events = world.child_events();
    assert_eq!(
        names(&events),
        ["SessionMinted", "AgentLaunched", "IncarnationOwed"]
    );
    let SessionEvent::AgentLaunched(launched) = &events[1] else {
        panic!("not a launch");
    };
    let launch = launched.launch.as_ref().expect("the launch");
    assert_eq!(launch.env, World::sealed_launch().env);
    assert!(launch.env.iter().all(|entry| entry.plain.is_empty()));
}
