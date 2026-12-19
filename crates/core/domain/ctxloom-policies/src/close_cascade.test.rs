//! The close cascade end to end: session aggregates over one in-memory
//! store, driven through `Kernel::handle`, which runs the policy steps a
//! committed `SessionClosed` sets off.

use crate::testing::{accepted, SessionAdapter};
use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, Uuid};
use angzarr_embedded::Driven;
use angzarr_embedded::{
    CommandBookExt as _, Handled, Kernel, OnRetryable, Payload as _, Registry, Sampled, StreamRef,
};
use sessions::{
    CloseSession, LaunchChild, MintSession, Origin, SessionAggregate, SessionClosed,
    SessionCommand, SessionEvent, SessionRef, TargetTrust, SESSION_DOMAIN,
};

const PROJECT: &str = "calm-otter";

fn root(byte: u8) -> Uuid {
    Uuid::from_bytes([byte; 16])
}

fn cover(byte: u8) -> Cover {
    Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(root(byte)),
        edition: None,
    }
}

fn session_ref(byte: u8) -> SessionRef {
    SessionRef {
        project_id: PROJECT.to_string(),
        session: root(byte).to_string(),
    }
}

/// The session aggregate and the policy under test, over one store.
struct World {
    registry: Registry,
    store: MemoryStore,
    samples: Samples,
}

impl World {
    fn new() -> World {
        let mut registry = Registry::new();
        sessions::register_session(&mut registry, SessionAggregate::default).unwrap();
        runs::register_run(&mut registry, runs::RunAggregate::default).unwrap();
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
    fn kernel(&self) -> Kernel<'_> {
        Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        })
    }

    fn handle(&mut self, byte: u8, command: impl Into<SessionCommand>) -> Handled {
        let sampled = self.samples.next_sample();
        self.handle_as(byte, command, &sampled)
    }

    fn handle_as(
        &self,
        byte: u8,
        command: impl Into<SessionCommand>,
        sampled: &Sampled,
    ) -> Handled {
        accepted(ready(
            Driven::new(self.kernel()).handle::<SessionAdapter, _>(
                &self.store,
                CommandBook::command_of(cover(byte), &command.into()),
                sampled,
            ),
        ))
    }

    /// Session `byte`, owned by `owner` when one is named.
    fn mint(&mut self, byte: u8, owner: Option<u8>) {
        let harp = format!("session-{byte}");
        self.handle(
            byte,
            MintSession {
                harp: harp.clone(),
                project_id: PROJECT.to_string(),
                project_dir: "/work/proj".to_string(),
                output_dir: format!("/out/{harp}"),
                engine: "claude-code".to_string(),
                origin: Origin::Session,
                started_at: None,
                depth: u32::from(owner.is_some()),
                owner: owner.map(session_ref),
                workspace: String::new(),
                title: None,
                runtime: String::new(),
            },
        );
    }

    /// `child` minted under `owner`, and held by it (the owner admitted it).
    fn adopt(&mut self, owner: u8, child: u8) {
        self.mint(child, Some(owner));
        self.handle(
            owner,
            LaunchChild {
                child_project_id: PROJECT.to_string(),
                child_session: root(child).to_string(),
                child_root: root(child).to_string(),
                trust: TargetTrust {
                    same_project: true,
                    trusted: false,
                },
                delegation_limit: 8,
                requester: None,
                runtime: "host".to_string(),
                workspace: "none".to_string(),
                harp: format!("session-{child}"),
                output_dir: format!("/out/session-{child}"),
                launch: Some(sessions::AgentLaunch::default()),
            },
        );
    }

    fn close(&mut self, byte: u8) -> Handled {
        let sampled = self.samples.next_sample();
        self.close_as(byte, &sampled)
    }

    fn close_as(&self, byte: u8, sampled: &Sampled) -> Handled {
        self.handle_as(
            byte,
            CloseSession {
                cause: "close".to_string(),
                requester: None,
                idle: None,
            },
            sampled,
        )
    }

    fn events(&self, byte: u8) -> Vec<SessionEvent> {
        let cover = cover(byte);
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

    fn closes(&self, byte: u8) -> Vec<sessions::SessionClosed> {
        self.events(byte)
            .into_iter()
            .filter_map(|event| match event {
                SessionEvent::SessionClosed(closed) => Some(closed),
                _ => None,
            })
            .collect()
    }
}

/// Closing an owner closes the child it held, as the owner's cascade: the
/// child's close names the owner as its requester.
#[test]
fn test_closing_an_owner_closes_its_child() {
    let mut world = World::new();
    world.mint(1, None);
    world.adopt(1, 2);
    world.close(1);
    let closes = world.closes(2);
    assert_eq!(closes.len(), 1, "{:?}", world.events(2));
    assert_eq!(closes[0].requester, Some(session_ref(1)));
}

/// The cascade reaches grandchildren through each child's own close.
#[test]
fn test_cascade_reaches_grandchildren() {
    let mut world = World::new();
    world.mint(1, None);
    world.adopt(1, 2);
    world.adopt(2, 3);
    world.close(1);
    assert_eq!(world.closes(3).len(), 1, "{:?}", world.events(3));
}

/// Every child of an owner is closed, one close each.
#[test]
fn test_every_child_is_closed_once() {
    let mut world = World::new();
    world.mint(1, None);
    world.adopt(1, 2);
    world.adopt(1, 3);
    world.close(1);
    assert_eq!(world.closes(2).len(), 1);
    assert_eq!(world.closes(3).len(), 1);
}

/// A child that is already closed takes no second close, and closing its
/// owner after still succeeds without error.
#[test]
fn test_already_closed_child_is_left_alone() {
    let mut world = World::new();
    world.mint(1, None);
    world.adopt(1, 2);
    world.close(2);
    world.close(1);
    assert_eq!(world.closes(2).len(), 1);
    assert_eq!(world.closes(1).len(), 1);
}

/// A resend of the owner's close is a DUPLICATE and closes nothing more.
#[test]
fn test_resent_close_cascades_nothing_more() {
    let mut world = World::new();
    world.mint(1, None);
    world.adopt(1, 2);
    let sampled = world.samples.next_sample();
    world.close_as(1, &sampled);
    let again = world.close_as(1, &sampled);
    assert!(matches!(again, Handled::Duplicate(..)), "a resend");
    assert_eq!(world.closes(2).len(), 1);
}

/// An owner holding no child cascades nothing.
#[test]
fn test_owner_without_children_cascades_nothing() {
    let mut world = World::new();
    world.mint(1, None);
    world.mint(2, None);
    world.close(1);
    assert!(world.closes(2).is_empty());
}

/// A cascade's close names the closed owner as requester under the OWNER's project, whatever
/// project the child is in: the child's owner check compares both.
#[test]
fn test_cascade_to_a_child_in_another_project_asks_as_the_owner_of_its_own_project() {
    let closed = SessionClosed {
        project_id: "owner-project".to_string(),
        children: vec![SessionRef {
            project_id: "child-project".to_string(),
            session: "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c".to_string(),
        }],
        ..SessionClosed::default()
    };
    let outputs = super::cascade(&closed, "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a").unwrap();
    let [(_, command)] = &crate::testing::sent_as::<SessionCommand, _>(outputs)[..] else {
        panic!("one close");
    };
    let SessionCommand::CloseSession(close) = command.clone() else {
        panic!("a close");
    };
    assert_eq!(close.requester.unwrap().project_id, "owner-project");
}
