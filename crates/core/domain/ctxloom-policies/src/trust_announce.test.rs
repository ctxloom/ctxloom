//! A trust change reaching the live sessions of its project end to end: a
//! session with a live run that drew on one of the project's checkout trees,
//! the project's trust, and the viewers between them over one in-memory
//! store. A grant or a revoke owes the session a context redelivery as one
//! owed change, once.

use crate::testing::{accepted, fact_book, RunAdapter, SessionAdapter, TrustAdapter};
use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, Uuid};
use angzarr_embedded::Driven;
use angzarr_embedded::{CommandBookExt as _, Kernel, OnRetryable, Payload, Registry, StreamRef};
use runs::{
    run_root, CredentialEvidence, EnqueueRun, LoadedFile, Loadout, RecordLoadout, RecordRunExited,
    RunAggregate, RunCommand, RunMode, RUN_DOMAIN,
};
use sessions::{
    MintSession, Origin, SessionAggregate, SessionCommand, SessionEvent, SESSION_DOMAIN,
};
use tree_viewers::TreeViewersAggregate;
use trust::{
    trust_root, Actor, GrantTrust, RevokeTrust, TrustAggregate, TrustCommand, TRUST_DOMAIN,
};

const SESSION_BYTES: [u8; 16] = [7; 16];
const CHECKOUT_TREE: &str = "projects/amber-swift-owl/checkouts/calm-otter/library";
const TRUST_NAME: &str = "projects/amber-swift-owl/trust";
const OTHER_TRUST_NAME: &str = "projects/brisk-heron-pine/trust";

fn session_text() -> String {
    Uuid::from_bytes(SESSION_BYTES).to_string()
}

fn session_cover() -> Cover {
    Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(SESSION_BYTES)),
        edition: None,
    }
}

fn run_cover() -> Cover {
    Cover {
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(run_root(&session_text(), 1)),
        edition: None,
    }
}

fn trust_cover(name: &str) -> Cover {
    Cover {
        aggregate: TRUST_DOMAIN.to_string(),
        root: Some(trust_root(name)),
        edition: None,
    }
}

struct World {
    registry: Registry,
    store: MemoryStore,
    samples: Samples,
}

impl World {
    /// A live session whose live run recorded a loadout drawing on the
    /// project's checkout tree.
    fn viewing() -> World {
        let mut registry = Registry::new();
        sessions::register_session(&mut registry, SessionAggregate::default).unwrap();
        runs::register_run(&mut registry, RunAggregate::default).unwrap();
        tree_viewers::register_tree_viewers(&mut registry, TreeViewersAggregate::default).unwrap();
        trust::register_trust(&mut registry, TrustAggregate::default).unwrap();
        crate::register(&mut registry);
        let mut world = World {
            registry,
            store: MemoryStore::new(),
            samples: Samples::starting_at(100),
        };
        world.session_command(MintSession {
            harp: "amber-swift-owl".to_string(),
            project_id: "amber-swift-owl".to_string(),
            project_dir: "/work/proj".to_string(),
            output_dir: "/home/Documents/ctxloom/proj/amber-swift-owl".to_string(),
            engine: "claude-code".to_string(),
            origin: Origin::Session,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        });
        world.enqueue();
        world.run_fact(
            RecordLoadout {
                epoch: 0,
                loadout: Loadout {
                    trees: vec![CHECKOUT_TREE.to_string(), "users/me/library".to_string()],
                    bundles: vec!["demo".to_string()],
                    files: vec![LoadedFile {
                        tree: CHECKOUT_TREE.to_string(),
                        path: "content/bundles/v2/demo/a.md".to_string(),
                        content_id: "ida".to_string(),
                    }],
                    agent: String::new(),
                    profiles: Vec::new(),
                },
            },
            "loadout:r:0",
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

    fn session_command(&mut self, command: impl Into<SessionCommand>) {
        let sampled = self.samples.next_sample();
        let book = CommandBook::command_of(session_cover(), &command.into());
        accepted(ready(
            Driven::new(self.kernel()).handle::<SessionAdapter, _>(&self.store, book, &sampled),
        ));
    }

    fn enqueue(&mut self) {
        let enqueue = EnqueueRun {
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
            face: None,
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            location: None,
        };
        let sampled = self.samples.next_sample();
        let book = CommandBook::command_of(run_cover(), &RunCommand::from(enqueue));
        accepted(ready(Driven::new(self.kernel()).handle::<RunAdapter, _>(
            &self.store,
            book,
            &sampled,
        )));
    }

    fn run_fact(&mut self, fact: impl DomainMessage, external_id: &str) {
        let sampled = self.samples.next_sample();
        ready(Driven::new(self.kernel()).record::<RunAdapter, _>(
            &self.store,
            fact_book(run_cover(), fact, external_id),
            &sampled,
        ))
        .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    fn trust_command(&mut self, name: &str, command: impl Into<TrustCommand>) {
        let sampled = self.samples.next_sample();
        let book = CommandBook::command_of(trust_cover(name), &command.into());
        accepted(ready(Driven::new(self.kernel()).handle::<TrustAdapter, _>(
            &self.store,
            book,
            &sampled,
        )));
    }

    fn grant(&mut self, name: &str) {
        let project = name.split('/').nth(1).unwrap().to_string();
        self.trust_command(
            name,
            GrantTrust {
                name: name.to_string(),
                project_id: project,
                etag: "etag-1".to_string(),
                current_etag: "etag-1".to_string(),
                actor: Actor {
                    user: "ben".to_string(),
                },
            },
        );
    }

    fn revoke(&mut self, name: &str) {
        let project = name.split('/').nth(1).unwrap().to_string();
        self.trust_command(
            name,
            RevokeTrust {
                name: name.to_string(),
                project_id: project,
                actor: Actor {
                    user: "ben".to_string(),
                },
            },
        );
    }

    fn owed(&self) -> Vec<sessions::ContentOwed> {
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
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(event)) => match SessionEvent::from_any(event).unwrap() {
                SessionEvent::ContentOwed(owed) => Some(owed),
                _ => None,
            },
            _ => None,
        })
        .collect()
    }
}

/// A grant while a session is live owes it one change of its project's
/// config, with the id of the grant alone: the session's context was
/// assembled under the other trust.
#[test]
fn test_a_grant_owes_the_live_session_of_the_project_one_change() {
    let mut world = World::viewing();
    world.grant(TRUST_NAME);
    let owed = world.owed();
    assert_eq!(owed.len(), 1, "{owed:?}");
    assert_eq!(owed[0].tree, TRUST_NAME);
    assert_eq!(owed[0].bundles, ["config"]);
    assert_eq!(owed[0].changed.len(), 1);
    assert_eq!(owed[0].changed[0].path, "config.yaml");
    assert!(!owed[0].changed[0].content_id.is_empty());
}

/// A grant of what is granted records nothing, so it owes nothing again:
/// a resend of the grant is not a second delivery.
#[test]
fn test_a_grant_sent_again_owes_nothing_more() {
    let mut world = World::viewing();
    world.grant(TRUST_NAME);
    world.grant(TRUST_NAME);
    assert_eq!(world.owed().len(), 1);
}

/// A revoke owes the session as a grant does, and under an id of its own, so
/// the grant that follows it is owed again and not taken for the first.
#[test]
fn test_each_flip_is_a_change_of_its_own() {
    let mut world = World::viewing();
    world.grant(TRUST_NAME);
    world.revoke(TRUST_NAME);
    world.grant(TRUST_NAME);
    let owed = world.owed();
    assert_eq!(owed.len(), 3, "{owed:?}");
    let ids: std::collections::BTreeSet<&str> = owed
        .iter()
        .map(|owed| owed.changed[0].content_id.as_str())
        .collect();
    assert_eq!(ids.len(), 3, "{owed:?}");
}

/// A trust of another project owes this session nothing.
#[test]
fn test_another_projects_trust_owes_nothing() {
    let mut world = World::viewing();
    world.grant(OTHER_TRUST_NAME);
    assert!(world.owed().is_empty());
}

/// A run that has ended no longer views its project's trust: a grant after
/// it owes nothing.
#[test]
fn test_a_grant_after_the_run_ended_owes_nothing() {
    let mut world = World::viewing();
    world.run_fact(
        RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    world.grant(TRUST_NAME);
    assert!(world.owed().is_empty());
}
