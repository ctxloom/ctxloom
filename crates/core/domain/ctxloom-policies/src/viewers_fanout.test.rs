//! The fan-out end to end: a session, the run that loaded one of its tree's
//! files and the tree's viewers over one in-memory store. An announcement
//! reaches the viewing session as a content-id change judged against the
//! loadout the viewer carries.

use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{
    command_page, event_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid,
};
use angzarr_embedded::{
    Any, CommandBookExt as _, Kernel, OnRetryable, Payload, Registry, StreamRef,
};
use sessions::{
    MintSession, Origin, SessionAggregate, SessionCommand, SessionEvent, SESSION_DOMAIN,
};
use tree_viewers::{
    tree_viewers_root, Announce, Change, OpenView, TreeViewersAggregate, TreeViewersCommand,
    Viewer, TREE_VIEWERS_DOMAIN,
};

const SESSION_BYTES: [u8; 16] = [7; 16];
const TREE: &str = "projects/p/checkouts/c/library";
const FILE: &str = "content/bundles/v2/demo/a.md";

fn session_cover() -> Cover {
    Cover {
        domain: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(SESSION_BYTES)),
        edition: None,
    }
}

fn viewers_cover() -> Cover {
    Cover {
        domain: TREE_VIEWERS_DOMAIN.to_string(),
        root: Some(tree_viewers_root(TREE)),
        edition: None,
    }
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
            .aggregate::<TreeViewersAggregate>(TreeViewersAggregate::default)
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

    fn session_command(&mut self, command: impl Into<SessionCommand>) {
        let sampled = self.samples.next_sample();
        let book = CommandBook::command_of(session_cover(), &command.into());
        ready(
            self.kernel()
                .handle::<SessionAggregate, _>(&self.store, book, &sampled),
        )
        .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    fn viewers_command(&mut self, command: impl Into<TreeViewersCommand>) {
        let sampled = self.samples.next_sample();
        let book = CommandBook::command_of(viewers_cover(), &command.into());
        ready(
            self.kernel()
                .handle::<TreeViewersAggregate, _>(&self.store, book, &sampled),
        )
        .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// A live session, and a run of it viewing the tree with `FILE` at `id`.
    fn viewing(&mut self, id: &str) {
        self.session_command(MintSession {
            harp: "amber-swift-owl".to_string(),
            project_id: "calm-otter".to_string(),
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
        self.viewers_command(OpenView {
            tree: TREE.to_string(),
            viewer: Viewer {
                session: Uuid::from_bytes(SESSION_BYTES).to_string(),
                run: "run-1".to_string(),
                paths: vec![FILE.to_string()],
                files: vec![Change {
                    path: FILE.to_string(),
                    content_id: id.to_string(),
                }],
                bundles: vec!["demo".to_string()],
            },
        });
    }

    fn announce(&mut self, seq: u64, id: &str) {
        self.viewers_command(Announce {
            tree: TREE.to_string(),
            seq,
            changes: vec![Change {
                path: FILE.to_string(),
                content_id: id.to_string(),
            }],
        });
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

/// An announcement whose id differs from what the viewing run's context holds
/// reaches its session as an owed change, naming the bundle and file.
#[test]
fn test_announced_change_of_a_loaded_file_is_owed_to_the_viewing_session() {
    let mut world = World::new();
    world.viewing("old");
    world.announce(5, "new");
    let owed = world.owed();
    assert_eq!(owed.len(), 1, "{owed:?}");
    assert_eq!(owed[0].tree, TREE);
    assert_eq!(owed[0].bundles, ["demo"]);
    assert_eq!(owed[0].changed[0].path, FILE);
    assert_eq!(owed[0].changed[0].content_id, "new");
}

/// An announcement of the id the context already holds owes nothing: the
/// session decides on content, so a change back to what it has is no news.
#[test]
fn test_announced_id_the_context_holds_is_not_owed() {
    let mut world = World::new();
    world.viewing("same");
    world.announce(5, "same");
    assert!(world.owed().is_empty());
}

/// A viewer whose session id is no stream id is skipped; the rest are told.
#[test]
fn test_viewer_with_a_malformed_session_is_skipped() {
    let mut world = World::new();
    world.viewing("old");
    world.viewers_command(OpenView {
        tree: TREE.to_string(),
        viewer: Viewer {
            session: "not-a-uuid".to_string(),
            run: "run-2".to_string(),
            paths: vec![FILE.to_string()],
            files: Vec::new(),
            bundles: vec!["demo".to_string()],
        },
    });
    world.announce(5, "new");
    assert_eq!(world.owed().len(), 1);
}
