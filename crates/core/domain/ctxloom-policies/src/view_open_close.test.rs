//! The view policies end to end: a run aggregate and a tree-viewers aggregate
//! over one in-memory store, driven through `Kernel::handle`, which runs the
//! policy steps a committed event sets off.

use crate::testing::{accepted, fact_book, RunAdapter};
use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready as ready, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover};
use angzarr_embedded::Driven;
use angzarr_embedded::{CommandBookExt as _, Kernel, OnRetryable, Payload, Registry, StreamRef};
use runs::{
    run_root, CredentialEvidence, EnqueueRun, LoadedFile, Loadout, RecordLoadout, RecordRunExited,
    RunAggregate, RunCommand, RunMode, RUN_DOMAIN,
};
use tree_viewers::{
    tree_viewers_root, TreeViewers, TreeViewersAggregate, TreeViewersEvent, TREE_VIEWERS_DOMAIN,
};

const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";
const TREE_A: &str = "projects/p/checkouts/c/library";
const TREE_B: &str = "users/me/library";
const FILE_A: &str = "content/bundles/v2/demo/a.md";
const FILE_B: &str = "config.yaml";

fn run_cover() -> Cover {
    Cover {
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(run_root(SESSION, 1)),
        edition: None,
    }
}

fn viewers_cover(tree: &str) -> Cover {
    Cover {
        aggregate: TREE_VIEWERS_DOMAIN.to_string(),
        root: Some(tree_viewers_root(tree)),
        edition: None,
    }
}

fn run_name() -> String {
    run_root(SESSION, 1).to_string()
}

struct World {
    registry: Registry,
    store: MemoryStore,
    samples: Samples,
}

impl World {
    fn new() -> World {
        let mut registry = Registry::new();
        runs::register_run(&mut registry, RunAggregate::default).unwrap();
        tree_viewers::register_tree_viewers(&mut registry, TreeViewersAggregate::default).unwrap();
        // Only the two view policies: the kernel refuses a policy whose target aggregate
        // it does not hold.
        crate::wiring::register_open_views_policy::<
            crate::default_open_views_policy::DefaultOpenViewsPolicy,
        >(&mut registry, Default::default())
        .unwrap();
        crate::wiring::register_close_views_policy::<
            crate::default_close_views_policy::DefaultCloseViewsPolicy,
        >(&mut registry, Default::default())
        .unwrap();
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

    fn run_book(&mut self, book: CommandBook) {
        let sampled = self.samples.next_sample();
        accepted(ready(Driven::new(self.kernel()).handle::<RunAdapter, _>(
            &self.store,
            book,
            &sampled,
        )));
    }

    fn enqueue(&mut self) {
        let enqueue = EnqueueRun {
            session: SESSION.to_string(),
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
        self.run_book(CommandBook::command_of(
            run_cover(),
            &RunCommand::from(enqueue),
        ));
    }

    fn fact(&mut self, fact: impl DomainMessage, external_id: &str) {
        let sampled = self.samples.next_sample();
        ready(Driven::new(self.kernel()).record::<RunAdapter, _>(
            &self.store,
            fact_book(run_cover(), fact, external_id),
            &sampled,
        ))
        .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    fn record_loadout(&mut self, epoch: u32, files: Vec<LoadedFile>) {
        let trees = vec![TREE_A.to_string(), TREE_B.to_string()];
        self.fact(
            RecordLoadout {
                epoch,
                loadout: Loadout {
                    trees,
                    bundles: vec!["demo".to_string()],
                    files,
                    agent: String::new(),
                    profiles: Vec::new(),
                },
            },
            &format!("loadout:r:{epoch}"),
        );
    }

    fn end_run(&mut self) {
        self.fact(
            RecordRunExited {
                detail: String::new(),
                code: 0,
                signal: 0,
                diagnosis: Default::default(),
            },
            "exit:r",
        );
    }

    /// The viewers stream of `tree`, folded.
    fn viewers(&self, tree: &str) -> TreeViewers {
        let cover = viewers_cover(tree);
        let stream = StreamRef::try_from(&cover).unwrap();
        let pages = ready(angzarr_embedded::EventStore::read(
            &self.store,
            stream,
            0,
            None,
        ))
        .unwrap()
        .pages;
        let mut state = TreeViewers::default();
        for page in pages {
            let Some(event_page::Body::Event(event)) = &page.body else {
                panic!("not a domain event");
            };
            match TreeViewersEvent::from_any(event).unwrap() {
                TreeViewersEvent::ViewOpened(opened) => {
                    let key = (opened.viewer.session.clone(), opened.viewer.run.clone());
                    state.viewers.insert(key, opened.viewer);
                }
                TreeViewersEvent::ViewClosed(closed) => {
                    let key = (closed.viewer.session, closed.viewer.run);
                    state.viewers.remove(&key);
                    state.closed.insert(key);
                }
                TreeViewersEvent::Announced(_) => {}
            }
        }
        state
    }
}

fn file(tree: &str, path: &str, id: &str) -> LoadedFile {
    LoadedFile {
        tree: tree.to_string(),
        path: path.to_string(),
        content_id: id.to_string(),
    }
}

/// A run recording its loadout opens a view on each tree it drew on, keyed by
/// its session and run, with the paths and ids it loaded of THAT tree and the
/// loadout's bundles.
#[test]
fn test_loadout_recorded_opens_a_view_on_each_tree() {
    let mut world = World::new();
    world.enqueue();
    world.record_loadout(
        0,
        vec![file(TREE_A, FILE_A, "ida"), file(TREE_B, FILE_B, "idb")],
    );
    let key = (SESSION.to_string(), run_name());
    let a = world.viewers(TREE_A);
    let viewer = a.viewers.get(&key).expect("a view on tree a");
    assert_eq!(viewer.paths, [FILE_A]);
    assert_eq!(viewer.files.len(), 1);
    assert_eq!(viewer.files[0].content_id, "ida");
    assert_eq!(viewer.bundles, ["demo"]);
    let b = world.viewers(TREE_B);
    assert_eq!(
        b.viewers.get(&key).expect("a view on tree b").paths,
        [FILE_B]
    );
}

/// Recording the loadout again within the run (a clear, a compaction) replaces
/// the view with the new ids.
#[test]
fn test_rerecorded_loadout_replaces_the_view() {
    let mut world = World::new();
    world.enqueue();
    world.record_loadout(0, vec![file(TREE_A, FILE_A, "old")]);
    world.record_loadout(1, vec![file(TREE_A, FILE_A, "new")]);
    let key = (SESSION.to_string(), run_name());
    assert_eq!(
        world.viewers(TREE_A).viewers[&key].files[0].content_id,
        "new"
    );
}

/// The run's end closes its view on every tree it viewed, and a view closed
/// is remembered so a late open of it is ignored.
#[test]
fn test_run_end_closes_every_view_it_opened() {
    let mut world = World::new();
    world.enqueue();
    world.record_loadout(0, vec![file(TREE_A, FILE_A, "ida")]);
    world.end_run();
    let key = (SESSION.to_string(), run_name());
    for tree in [TREE_A, TREE_B] {
        let state = world.viewers(tree);
        assert!(state.viewers.is_empty(), "{tree}: {state:?}");
        assert!(state.closed.contains(&key), "{tree}: {state:?}");
    }
}

/// A loadout recorded at an earlier epoch than one already recorded (a late recording) does not
/// put its files back on the view: the run keeps the later one, and so does the view.
#[test]
fn test_a_loadout_recorded_late_does_not_replace_the_view_of_a_later_epoch() {
    let mut world = World::new();
    world.enqueue();
    world.record_loadout(1, vec![file(TREE_A, FILE_A, "later")]);
    world.record_loadout(0, vec![file(TREE_A, FILE_A, "earlier")]);
    let key = (SESSION.to_string(), run_name());
    assert_eq!(
        world.viewers(TREE_A).viewers[&key].files[0].content_id,
        "later"
    );
}

const TRUST_P: &str = "projects/p/trust";

/// A run that drew on a project's checkout tree views the project's trust,
/// keyed as its view of the tree is, on the project's config; the home's tree
/// is no project's.
#[test]
fn test_loadout_of_a_checkout_opens_a_view_on_its_projects_trust() {
    let mut world = World::new();
    world.enqueue();
    world.record_loadout(0, vec![file(TREE_A, FILE_A, "ida")]);
    let key = (SESSION.to_string(), run_name());
    let trust = world.viewers(TRUST_P);
    let viewer = trust.viewers.get(&key).expect("a view on the trust");
    assert_eq!(viewer.paths, ["config.yaml"]);
    assert!(viewer.files.is_empty());
    assert_eq!(world.viewers(TREE_B).viewers.len(), 1);
}

/// What a redelivery handed the run of its project's trust is what the view
/// holds once the loadout is recorded again, so only a later flip is owed.
#[test]
fn test_rerecorded_loadout_carries_the_trust_change_delivered() {
    let mut world = World::new();
    world.enqueue();
    world.record_loadout(0, vec![file(TREE_A, FILE_A, "ida")]);
    world.record_loadout(1, vec![file(TRUST_P, "config.yaml", "trusted@3")]);
    let key = (SESSION.to_string(), run_name());
    let viewer = world.viewers(TRUST_P).viewers[&key].clone();
    assert_eq!(viewer.files.len(), 1);
    assert_eq!(viewer.files[0].content_id, "trusted@3");
}

/// The run's end closes its view on the project's trust with the rest.
#[test]
fn test_run_end_closes_the_view_on_its_projects_trust() {
    let mut world = World::new();
    world.enqueue();
    world.record_loadout(0, vec![file(TREE_A, FILE_A, "ida")]);
    world.end_run();
    let key = (SESSION.to_string(), run_name());
    let state = world.viewers(TRUST_P);
    assert!(state.viewers.is_empty(), "{state:?}");
    assert!(state.closed.contains(&key), "{state:?}");
}
