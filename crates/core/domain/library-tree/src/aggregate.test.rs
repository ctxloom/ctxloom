//! A library tree through the kernel (`Harness`, over an in-memory store):
//! observations recorded once and only when they add something, each event
//! tying its paths to its own sequence; commands decided on their evidence
//! and on the content the plan read.

use std::collections::BTreeMap;

use angzarr_embedded::markup::{DomainMessage, TypedRefusal};
use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin};
use angzarr_embedded::{Any, Failure, Handled, Registry};

use crate::{
    observation_key, tree_root, AbandonIntent, Change, ChangeStatus, CreateDirectory, DirtyPath,
    Evidence, LibraryAggregate, LibraryCommand, LibraryEvent, LibraryTreeRejection, MovePath,
    PlanRejected, PurgeTrash, RecordBundleExported, RecordIntentResumed, RecordStepDone,
    RecordStepFailed, RecordTreeObserved, ReplaceFile, Resource, RunSequence, Step, TrashPath,
    TreeKind, KEEP_DAYS, LIBRARY_DOMAIN, TREE_UNREADABLE,
};

const TREE: &str = "projects/amber-quiet-heron/checkouts/brisk-copper-moth/library";
const FILE: &str = "content/bundles/v2/demo/fragments/example.md";
const YAML: &str = "content/bundles/v2/demo/bundle.yaml";
const FRAGMENT: &str = "content/bundles/v2/demo/fragments/a.md";
const BUNDLE: &str = "content/bundles/v2/demo";

fn cover() -> Cover {
    Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(tree_root(TREE)),
        edition: None,
    }
}

struct Tree {
    harness: Harness<LibraryAggregate>,
}

impl Tree {
    fn new() -> Tree {
        let mut registry = Registry::new();
        registry
            .aggregate::<LibraryAggregate>(LibraryAggregate::default)
            .unwrap();
        Tree {
            harness: Harness::new(registry, cover()).with_samples(Samples::starting_at(100)),
        }
    }

    /// A tree baselined clean at `h-0`, its first event at sequence 0.
    fn baselined() -> Tree {
        let mut tree = Tree::new();
        let events = tree.observe(observation("h-0", "h-0", vec![], &[], true));
        assert_eq!(events.len(), 1);
        tree
    }

    fn library(&self) -> crate::Library {
        self.harness.state().state().clone()
    }

    /// `fact` as an observer makes it: against the state it read, keyed by
    /// the chain over its last cause.
    fn observe(&mut self, mut fact: RecordTreeObserved) -> Vec<LibraryEvent> {
        let last = self.library().last_cause;
        fact.base_cause = last.clone();
        let key = observation_key(TREE, &last, &fact.head_after, &fact.dirty_after);
        self.fact(fact, &key)
    }

    fn fact(&mut self, fact: impl DomainMessage, external_id: &str) -> Vec<LibraryEvent> {
        self.harness
            .when_book(fact_book(fact, external_id))
            .events()
    }

    fn handled(&mut self, fact: impl DomainMessage, external_id: &str) -> Handled {
        self.harness
            .when_book(fact_book(fact, external_id))
            .handled()
            .expect("handled")
    }

    fn command(
        &mut self,
        command: impl Into<LibraryCommand>,
    ) -> Result<Vec<LibraryEvent>, LibraryTreeRejection> {
        match self.harness.when(command).result() {
            Ok(events) => Ok(events),
            Err(Failure::Rejected(rejected)) => {
                let typed = rejected
                    .rejection::<TypedRefusal>()
                    .expect("a typed refusal");
                Err(LibraryTreeRejection::try_from(typed).expect("a library refusal"))
            }
            Err(other) => panic!("not a rejection: {other:?}"),
        }
    }

    fn event_count(&self) -> usize {
        self.harness.pages().len()
    }
}

fn fact_book(fact: impl DomainMessage, external_id: &str) -> CommandBook {
    let any = Any::from_msg(&fact.to_wire()).unwrap();
    CommandBook {
        cover: Some(cover()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(any),
                origin: Some(FactOrigin {
                    external_id: external_id.to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

fn dirty(entries: &[(&str, &str)]) -> Vec<DirtyPath> {
    entries
        .iter()
        .map(|(path, oid)| DirtyPath {
            path: path.to_string(),
            oid: oid.to_string(),
        })
        .collect()
}

fn change(path: &str, status: ChangeStatus, from: &str, to: &str) -> Change {
    Change {
        path: path.to_string(),
        status,
        from_oid: from.to_string(),
        to_oid: to.to_string(),
        from_path: String::new(),
    }
}

fn observation(
    before: &str,
    after: &str,
    changes: Vec<Change>,
    dirty_after: &[(&str, &str)],
    baseline: bool,
) -> RecordTreeObserved {
    RecordTreeObserved {
        name: TREE.to_string(),
        kind: TreeKind::Checkout,
        base_cause: String::new(),
        head_before: before.to_string(),
        head_after: after.to_string(),
        tree_after: format!("tree-of-{after}"),
        changes,
        dirty_after: dirty(dirty_after),
        baseline,
    }
}

/// An edit of `path` to `oid`, seen against HEAD `h-0`.
fn edit(path: &str, oid: &str) -> RecordTreeObserved {
    observation(
        "h-0",
        "h-0",
        vec![change(path, ChangeStatus::Modified, "base", oid)],
        &[(path, oid)],
        false,
    )
}

fn evidence() -> Evidence {
    Evidence {
        tree_reads: true,
        plan_rejection: None,
        builtin: false,
        writer: String::new(),
    }
}

fn replace(path: &str, base_oid: &str) -> ReplaceFile {
    ReplaceFile {
        foreign: false,
        name: TREE.to_string(),
        verb: "fragment edit".to_string(),
        path: path.to_string(),
        base_oid: base_oid.to_string(),
        new_oid: "new".to_string(),
        evidence: evidence(),
    }
}

fn create(path: &str) -> CreateDirectory {
    CreateDirectory {
        name: TREE.to_string(),
        verb: "bundle create".to_string(),
        path: path.to_string(),
        entries: dirty(&[("bundle.yaml", "y")]),
        evidence: evidence(),
    }
}

fn trash(path: &str, bases: &[(&str, &str)]) -> TrashPath {
    TrashPath {
        name: TREE.to_string(),
        verb: "bundle remove".to_string(),
        path: path.to_string(),
        evidence: evidence(),
        keep: true,
        bases: dirty(bases),
    }
}

fn moved(from: &str, to: &str, bases: &[(&str, &str)]) -> MovePath {
    MovePath {
        name: TREE.to_string(),
        verb: "bundle move".to_string(),
        from: from.to_string(),
        to: to.to_string(),
        evidence: evidence(),
        to_tree: String::new(),
        bases: dirty(bases),
    }
}

fn step_of(
    replace: Option<ReplaceFile>,
    trash: Option<TrashPath>,
    r#move: Option<MovePath>,
) -> Step {
    Step {
        replace,
        create: None,
        trash,
        r#move,
        purge: None,
    }
}

fn sequence(steps: Vec<Step>) -> RunSequence {
    RunSequence {
        foreign: Vec::new(),
        name: TREE.to_string(),
        verb: "deps pull".to_string(),
        steps,
        evidence: evidence(),
    }
}

fn stale(path: &str, expected: &str, found: &str) -> LibraryTreeRejection {
    LibraryTreeRejection::PlanStale {
        path: path.to_string(),
        expected: expected.to_string(),
        found: found.to_string(),
    }
}

fn resource(sequence: u64, oid: &str) -> Resource {
    Resource {
        sequence,
        oid: oid.to_string(),
    }
}

// region observations

/// A listing of `files` (path, content id) against the tree's last cause.
fn listing(tree: &Tree, files: &[(&str, &str)]) -> crate::RecordTreeListed {
    crate::RecordTreeListed {
        name: TREE.to_string(),
        kind: TreeKind::Checkout,
        base_cause: tree.library().last_cause,
        files: dirty(files),
    }
}

/// `fact` recorded keyed as a scanner keys it.
fn listed(tree: &mut Tree, fact: crate::RecordTreeListed) -> Vec<LibraryEvent> {
    let key = crate::listing_key(TREE, &fact.base_cause, &fact.files);
    tree.fact(fact, &key)
}

/// A listing is compared with the one the state holds: the first is a baseline of every
/// file, then each added, changed or gone path is one change tied to its sequence, a
/// matching listing records nothing, and going A to B to A is recorded each time.
#[test]
fn test_a_listing_records_each_path_added_changed_or_gone_against_the_last() {
    let mut tree = Tree::new();
    let first = listing(&tree, &[(YAML, "y1"), (FRAGMENT, "f1")]);
    let events = listed(&mut tree, first);
    let [LibraryEvent::TreeObserved(baseline)] = &events[..] else {
        panic!("one baseline: {events:?}")
    };
    assert!(baseline.baseline);
    assert_eq!(baseline.changes.len(), 2, "every file: {baseline:?}");
    assert!(baseline
        .changes
        .iter()
        .all(|c| c.status == ChangeStatus::Added));
    let same = listing(&tree, &[(YAML, "y1"), (FRAGMENT, "f1")]);
    assert!(
        listed(&mut tree, same).is_empty(),
        "a match records nothing"
    );
    let next = listing(&tree, &[(FRAGMENT, "f2"), ("remotes.yaml", "r1")]);
    let events = listed(&mut tree, next);
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("one observation: {events:?}")
    };
    assert!(!observed.baseline);
    let said: Vec<(&str, ChangeStatus, &str, &str)> = observed
        .changes
        .iter()
        .map(|c| {
            (
                c.path.as_str(),
                c.status,
                c.from_oid.as_str(),
                c.to_oid.as_str(),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (YAML, ChangeStatus::Deleted, "y1", ""),
            (FRAGMENT, ChangeStatus::Modified, "f1", "f2"),
            ("remotes.yaml", ChangeStatus::Added, "", "r1"),
        ],
        "sorted by path"
    );
    let library = tree.library();
    assert_eq!(library.resources.get(FRAGMENT), Some(&resource(1, "f2")));
    assert_eq!(library.resources.get(YAML), Some(&resource(1, "")));
    assert_eq!((library.head.as_str(), library.tree.as_str()), ("", ""));
    // Back to what it was, then on again: each is recorded.
    let back = listing(&tree, &[(FRAGMENT, "f1"), ("remotes.yaml", "r1")]);
    assert_eq!(listed(&mut tree, back).len(), 1);
    let again = listing(&tree, &[(FRAGMENT, "f2"), ("remotes.yaml", "r1")]);
    assert_eq!(listed(&mut tree, again).len(), 1);
    assert_eq!(
        tree.library().resources.get(FRAGMENT),
        Some(&resource(3, "f2"))
    );
}

/// A path the state holds as gone is absent from the listing it is compared to, so a
/// listing without it matches.
#[test]
fn test_a_path_held_gone_is_absent_from_the_listing_compared() {
    let mut tree = Tree::new();
    let first = listing(&tree, &[(YAML, "y1"), (FRAGMENT, "f1")]);
    listed(&mut tree, first);
    let mut held = tree.library();
    held.dirty.insert(FRAGMENT.to_string(), String::new());
    assert_eq!(held.listed().get(FRAGMENT), None, "gone");
    assert_eq!(
        super::listing_changes(&held.listed(), &dirty(&[(YAML, "y1")])),
        Vec::new(),
        "nothing changed"
    );
}

/// A listing's key chains on the cause the scanner read and hashes the listing in path
/// order, so the same listing under another cause has another key.
#[test]
fn test_a_listing_key_chains_on_its_cause_and_is_its_listing_s_whatever_the_order() {
    let a = dirty(&[(YAML, "y"), (FRAGMENT, "f")]);
    let b = dirty(&[(FRAGMENT, "f"), (YAML, "y")]);
    let key = crate::listing_key(TREE, "c1", &a);
    assert!(key.starts_with(&format!("listed:{TREE}:")), "{key}");
    assert_eq!(key, crate::listing_key(TREE, "c1", &b));
    assert_ne!(key, crate::listing_key(TREE, "c2", &a));
    assert_ne!(key, crate::listing_key(TREE, "c1", &dirty(&[(YAML, "y")])));
}

/// A tree's first observation is its baseline, listing what is dirty with the outside
/// cause and the tree kind.
#[test]
fn a_trees_first_observation_is_its_baseline_listing_what_is_dirty() {
    let mut tree = Tree::new();
    let events = tree.observe(observation(
        "",
        "h-0",
        vec![change(YAML, ChangeStatus::Added, "", "y1")],
        &[(YAML, "y1")],
        true,
    ));
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("one observation: {events:?}")
    };
    assert!(observed.baseline);
    assert_eq!(observed.name, TREE);
    assert_eq!(observed.changes.len(), 1);
    let external = observed.external.as_ref().expect("an outside cause");
    assert_eq!(
        (external.head_before.as_str(), external.head_after.as_str()),
        ("", "h-0")
    );
    assert_eq!(observed.intended, None);
    let library = tree.library();
    assert_eq!(library.kind, Some(TreeKind::Checkout));
    assert_eq!(library.baseline_sequence, 0);
    assert_eq!(library.resources.get(YAML), Some(&resource(0, "y1")));
    assert_eq!(library.head, "h-0");
}

/// A first observation not marked as a baseline is still recorded as the baseline.
#[test]
fn a_first_observation_not_marked_a_baseline_is_recorded_as_one() {
    let mut tree = Tree::new();
    let events = tree.observe(edit(FILE, "f1"));
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("{events:?}")
    };
    assert!(observed.baseline);
    assert!(tree.library().baselined);
}

/// A clean baseline is recorded even though it lists no change.
#[test]
fn a_clean_baseline_is_recorded_though_it_lists_no_change() {
    let tree = Tree::baselined();
    assert_eq!(tree.event_count(), 1);
    assert!(tree.library().resources.is_empty());
}

/// An observation that matches what the record already holds records nothing.
#[test]
fn a_read_that_sees_what_the_record_holds_records_nothing() {
    let mut tree = Tree::baselined();
    assert!(tree
        .observe(observation("h-0", "h-0", vec![], &[], false))
        .is_empty());
    assert_eq!(tree.event_count(), 1);
}

/// A commit that moves HEAD alone, with the same tree and dirty set, records nothing
/// and the recorded head goes stale.
#[test]
fn a_commit_that_moves_head_alone_records_nothing() {
    let mut tree = Tree::baselined();
    let mut moved = observation("h-0", "h-1", vec![], &[], false);
    moved.tree_after = "tree-of-h-0".to_string();
    assert!(tree.observe(moved).is_empty());
    assert_eq!(
        tree.library().head,
        "h-0",
        "the head goes stale (QUESTIONS A)"
    );
}

/// A new library tree id alone is recorded and moves the head and tree.
#[test]
fn a_new_library_tree_alone_is_recorded() {
    let mut tree = Tree::baselined();
    let events = tree.observe(observation("h-0", "h-1", vec![], &[], false));
    assert_eq!(events.len(), 1);
    assert_eq!(tree.library().tree, "tree-of-h-1");
    assert_eq!(tree.library().head, "h-1");
}

/// A new dirty set alone is recorded.
#[test]
fn a_new_dirty_set_alone_is_recorded() {
    let mut tree = Tree::baselined();
    let events = tree.observe(observation("h-0", "h-0", vec![], &[(FILE, "f1")], false));
    assert_eq!(events.len(), 1);
}

/// A hand edit is recorded once with its path tied to the event's sequence, and seeing
/// it again records nothing.
#[test]
fn a_hand_edit_is_recorded_once_its_path_tied_to_the_events_sequence() {
    let mut tree = Tree::baselined();
    assert_eq!(tree.observe(edit(FILE, "f1")).len(), 1);
    let library = tree.library();
    assert_eq!(library.resources.get(FILE), Some(&resource(1, "f1")));
    assert!(
        tree.observe(edit(FILE, "f1")).is_empty(),
        "seen again: nothing"
    );
}

/// A second edit of an already dirty file is a second event.
#[test]
fn a_second_edit_of_a_dirty_file_is_a_second_event() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    assert_eq!(tree.observe(edit(FILE, "f2")).len(), 1);
    assert_eq!(tree.library().resources.get(FILE), Some(&resource(2, "f2")));
}

/// Editing, putting back and editing again are each recorded with a distinct key, never
/// wrongly deduplicated.
#[test]
fn edited_put_back_and_edited_again_is_three_events_each_keyed_apart() {
    let mut tree = Tree::baselined();
    let b = edit(YAML, "b");
    let mut back = observation(
        "h-0",
        "h-0",
        vec![change(YAML, ChangeStatus::Modified, "b", "a")],
        &[],
        false,
    );
    back.tree_after = "tree-of-h-0".to_string();
    let mut keys = Vec::new();
    for fact in [b.clone(), back.clone(), b, back] {
        let last = tree.library().last_cause;
        keys.push(observation_key(
            TREE,
            &last,
            &fact.head_after,
            &fact.dirty_after,
        ));
        assert_eq!(
            tree.observe(fact).len(),
            1,
            "A to B to A to B is never a duplicate"
        );
    }
    assert_eq!(tree.event_count(), 5);
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 4, "{keys:?}");
    assert_eq!(tree.library().resources.get(YAML), Some(&resource(4, "a")));
}

/// The same observation delivered twice under its key is a DUPLICATE.
#[test]
fn the_same_observation_delivered_twice_is_a_duplicate() {
    let mut tree = Tree::baselined();
    let last = tree.library().last_cause;
    let mut fact = edit(FILE, "f1");
    fact.base_cause = last.clone();
    let key = observation_key(TREE, &last, "h-0", &fact.dirty_after);
    assert!(matches!(
        tree.handled(fact.clone(), &key),
        Handled::Applied(_)
    ));
    assert!(matches!(tree.handled(fact, &key), Handled::Duplicate(..)));
    assert_eq!(tree.event_count(), 2);
}

/// An observation's key becomes the last cause the next observation chains on.
#[test]
fn an_observation_records_its_cause_as_the_next_chains_last() {
    let mut tree = Tree::baselined();
    let last = tree.library().last_cause;
    tree.observe(edit(FILE, "f1"));
    let expected = observation_key(TREE, &last, "h-0", &dirty(&[(FILE, "f1")]));
    assert_eq!(tree.library().last_cause, expected);
}

/// A racing observation made against an older state records only the changes the record
/// does not already hold.
#[test]
fn an_observation_made_against_an_older_state_records_only_what_it_adds() {
    let mut tree = Tree::baselined();
    let base = tree.library().last_cause;
    tree.observe(edit(FILE, "f1"));
    // A racing read made against the baseline saw the same edit and one
    // more: only the one more is recorded.
    let mut racing = observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Modified, "base", "f1"),
            change(YAML, ChangeStatus::Modified, "base", "y1"),
        ],
        &[(FILE, "f1"), (YAML, "y1")],
        false,
    );
    racing.base_cause = base.clone();
    let key = observation_key(TREE, &base, "h-0", &racing.dirty_after);
    let events = tree.fact(racing.clone(), &format!("{key}-racing"));
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(observed.changes.len(), 1);
    assert_eq!(observed.changes[0].path, YAML);
    assert_eq!(tree.library().resources.get(FILE), Some(&resource(1, "f1")));
    assert_eq!(tree.library().resources.get(YAML), Some(&resource(2, "y1")));
}

/// A racing observation of changes already recorded records nothing.
#[test]
fn an_older_observation_of_what_is_recorded_records_nothing() {
    let mut tree = Tree::baselined();
    let base = tree.library().last_cause;
    tree.observe(edit(FILE, "f1"));
    let mut racing = edit(FILE, "f1");
    racing.base_cause = base;
    assert!(tree.fact(racing, "obs:racing").is_empty());
}

/// A racing rename whose old path the record still holds as live is recorded, and the
/// old path becomes known absent.
#[test]
fn an_older_rename_whose_old_path_the_record_still_holds_is_kept() {
    let mut tree = Tree::baselined();
    let base = tree.library().last_cause;
    tree.observe(edit(FILE, "f1"));
    tree.observe(observation(
        "h-0",
        "h-0",
        vec![change(
            "content/bundles/v2/demo/fragments/new.md",
            ChangeStatus::Added,
            "",
            "f1",
        )],
        &[
            (FILE, "f1"),
            ("content/bundles/v2/demo/fragments/new.md", "f1"),
        ],
        false,
    ));
    let mut rename = change(
        "content/bundles/v2/demo/fragments/new.md",
        ChangeStatus::Renamed,
        "f1",
        "f1",
    );
    rename.from_path = FILE.to_string();
    let mut racing = observation("h-0", "h-0", vec![rename], &[], false);
    racing.base_cause = base;
    let events = tree.fact(racing, "obs:racing");
    assert_eq!(events.len(), 1, "the old path is still alive in the record");
    assert!(tree.library().known_absent(FILE));
}

/// A baseline made against an older state, after one was already recorded, records
/// nothing.
#[test]
fn an_older_baseline_after_one_was_recorded_records_nothing() {
    let mut tree = Tree::baselined();
    let mut again = observation("h-0", "h-0", vec![], &[], true);
    again.base_cause = String::new();
    assert!(tree.fact(again, "obs:another-baseline").is_empty());
}

/// A baseline made against the current state rebaselines the tree, as a collected HEAD
/// requires.
#[test]
fn a_baseline_made_against_the_state_rebaselines_the_tree() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let events = tree.observe(observation("h-0", "h-0", vec![], &[(FILE, "f1")], true));
    assert_eq!(events.len(), 1, "a gc'd HEAD re-baselines");
    let library = tree.library();
    assert_eq!(library.baseline_sequence, 2);
}

/// An observation naming another tree records nothing on this tree's stream.
#[test]
fn another_trees_observation_records_nothing() {
    let mut tree = Tree::baselined();
    let mut other = edit(FILE, "f1");
    other.name = "projects/amber-quiet-heron/checkouts/calm-amber-fox/library".to_string();
    assert!(tree.observe(other).is_empty());
}

// endregion

// region commands

/// A replace planned on the content the record holds records its intent with a fresh
/// request id and makes it the last cause.
#[test]
fn a_replace_on_the_content_it_read_records_its_intent() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let events = tree.command(replace(FILE, "f1")).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    let intent = &intended.intent;
    assert_eq!(intent.verb, "fragment edit");
    assert_eq!(intent.done, 0);
    assert_eq!(intent.steps.len(), 1);
    assert_eq!(
        intent.steps[0].replace.as_ref().map(|r| r.new_oid.as_str()),
        Some("new")
    );
    assert!(
        uuid::Uuid::parse_str(&intent.request_id).is_ok(),
        "{}",
        intent.request_id
    );
    let before = observation_key(TREE, "", "h-0", &[]);
    assert_ne!(intent.base_cause, "");
    assert_ne!(intent.base_cause, before);
    let library = tree.library();
    assert!(library.pending.contains_key(&intent.request_id));
    assert_eq!(library.last_cause, intent.request_id);
}

/// A replace planned on content other than the record last saw is refused as stale, and
/// a refusal records nothing.
#[test]
fn a_replace_planned_on_other_content_than_the_record_last_saw_is_refused_stale() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    tree.observe(edit(FILE, "f2"));
    assert_eq!(
        tree.command(replace(FILE, "f1")),
        Err(stale(FILE, "f1", "f2"))
    );
    assert_eq!(
        tree.command(replace(YAML, "y9")),
        Err(stale(YAML, "y9", ""))
    );
    assert_eq!(tree.event_count(), 3, "a refusal records nothing");
}

/// A plan that read no file is stale where the record holds one.
#[test]
fn a_plan_that_read_no_file_is_stale_where_the_record_holds_one() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    tree.observe(edit(FILE, "base"));
    assert_eq!(
        tree.command(replace(FILE, "")),
        Err(stale(FILE, "", "base"))
    );
}

/// A trash of a directory is stale when a file was added under it since the plan read
/// it.
#[test]
fn a_trash_of_a_directory_is_stale_when_a_file_was_added_since_it_was_read() {
    let mut tree = Tree::baselined();
    tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(YAML, ChangeStatus::Modified, "y0", "y1"),
            change(FRAGMENT, ChangeStatus::Added, "", "f1"),
        ],
        &[(YAML, "y1"), (FRAGMENT, "f1")],
        false,
    ));
    let read = [(YAML, "y1")];
    assert_eq!(
        tree.command(trash(BUNDLE, &read)),
        Err(stale(
            BUNDLE,
            &crate::etag_of(&dirty(&read)),
            &crate::etag_of(&dirty(&[(YAML, "y1"), (FRAGMENT, "f1")]))
        ))
    );
    let all = [(YAML, "y1"), (FRAGMENT, "f1")];
    assert!(tree.command(trash(BUNDLE, &all)).is_ok());
}

/// A path outside the library content is not judged against the record.
#[test]
fn a_path_outside_the_library_is_not_judged_on_the_record() {
    let mut tree = Tree::baselined();
    assert!(tree.command(replace(".gitignore", "g1")).is_ok());
}

/// A write to the built-in bundle is refused as read-only, naming what was refused.
#[test]
fn the_built_in_bundle_is_refused_naming_it() {
    let mut tree = Tree::baselined();
    let mut cmd = replace("content/bundles/v2/ctxloom/prompts/setup-interview.md", "");
    cmd.evidence.builtin = true;
    assert_eq!(
        tree.command(cmd),
        Err(LibraryTreeRejection::BuiltinReadOnly {
            bundle: "ctxloom".to_string()
        })
    );
    let mut cmd = trash("config.yaml", &[]);
    cmd.evidence.builtin = true;
    assert_eq!(
        tree.command(cmd),
        Err(LibraryTreeRejection::BuiltinReadOnly {
            bundle: "config.yaml".to_string()
        })
    );
    let mut cmd = create("content/bundles/v2/");
    cmd.evidence.builtin = true;
    assert_eq!(
        tree.command(cmd),
        Err(LibraryTreeRejection::BuiltinReadOnly {
            bundle: "content/bundles/v2/".to_string()
        })
    );
}

/// A rejection carried in the command's evidence is refused exactly as the plan said
/// it.
#[test]
fn a_plans_rejection_is_refused_as_the_plan_said_it() {
    let mut tree = Tree::baselined();
    let mut cmd = create(BUNDLE);
    let args = BTreeMap::from([("bundle".to_string(), "demo".to_string())]);
    cmd.evidence.plan_rejection = Some(PlanRejected {
        code: "library-application-write-x".to_string(),
        args: args.clone(),
    });
    assert_eq!(
        tree.command(cmd),
        Err(LibraryTreeRejection::PlanRejected {
            code: "library-application-write-x".to_string(),
            args,
        })
    );
}

/// A tree that could not be read is refused as an unreadable-tree plan rejection.
#[test]
fn a_tree_that_would_not_read_is_a_plans_rejection_of_its_own() {
    let mut tree = Tree::baselined();
    let mut cmd = replace(FILE, "");
    cmd.evidence.tree_reads = false;
    assert_eq!(
        tree.command(cmd),
        Err(LibraryTreeRejection::PlanRejected {
            code: TREE_UNREADABLE.to_string(),
            args: BTreeMap::new(),
        })
    );
}

/// The built-in bundle check comes before the plan's own rejection.
#[test]
fn the_built_in_bundle_is_judged_before_the_plan() {
    let mut tree = Tree::baselined();
    let mut cmd = replace(FILE, "");
    cmd.evidence.builtin = true;
    cmd.evidence.tree_reads = false;
    assert!(matches!(
        tree.command(cmd),
        Err(LibraryTreeRejection::BuiltinReadOnly { .. })
    ));
}

/// Creating a directory the record knows exists is refused, while a fresh path is
/// accepted.
#[test]
fn a_directory_the_record_knows_is_there_is_not_created_again() {
    let mut tree = Tree::baselined();
    tree.observe(edit(YAML, "y1"));
    assert_eq!(
        tree.command(create(BUNDLE)),
        Err(LibraryTreeRejection::ResourceExists {
            path: BUNDLE.to_string()
        })
    );
    let events = tree.command(create("content/bundles/v2/fresh")).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert!(intended.intent.steps[0].create.is_some());
}

/// Trashing a path the record knows is gone is refused, while a path no event named is
/// not presumed gone.
#[test]
fn a_path_the_record_knows_is_gone_is_not_trashed() {
    let mut tree = Tree::baselined();
    tree.observe(observation(
        "h-0",
        "h-0",
        vec![change(FILE, ChangeStatus::Deleted, "f0", "")],
        &[(FILE, "")],
        false,
    ));
    assert_eq!(
        tree.command(trash(FILE, &[])),
        Err(LibraryTreeRejection::NoSuchResource {
            path: FILE.to_string()
        })
    );
    let events = tree.command(trash(YAML, &[])).unwrap();
    assert_eq!(events.len(), 1, "a path no event named is not known gone");
}

/// A trash ignores the tree-read evidence and, with nothing known, judges staleness
/// against an empty directory.
#[test]
fn a_trash_judges_neither_the_plan_nor_stale_content_before_existence() {
    let mut tree = Tree::baselined();
    let mut cmd = trash(YAML, &[]);
    cmd.evidence.tree_reads = false;
    assert_eq!(tree.command(cmd).map(|e| e.len()), Ok(1));
    pass_time(&mut tree, crate::PENDING_BOUND_SECONDS);
    assert_eq!(
        tree.command(trash(YAML, &[(YAML, "y9")])),
        Err(stale(YAML, "y9", &crate::etag_of(&[])))
    );
}

/// A move is refused when its source is gone, its target exists or its read content is
/// stale, and it ignores the plan evidence.
#[test]
fn a_move_judges_where_it_comes_from_where_it_goes_and_the_content_it_read() {
    let mut tree = Tree::baselined();
    tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Deleted, "f0", ""),
            change(YAML, ChangeStatus::Modified, "y0", "y1"),
        ],
        &[(FILE, ""), (YAML, "y1")],
        false,
    ));
    assert_eq!(
        tree.command(moved(FILE, "content/bundles/v2/other", &[])),
        Err(LibraryTreeRejection::NoSuchResource {
            path: FILE.to_string()
        })
    );
    assert_eq!(
        tree.command(moved("content/bundles/v2/other", BUNDLE, &[])),
        Err(LibraryTreeRejection::ResourceExists {
            path: BUNDLE.to_string()
        })
    );
    assert_eq!(
        tree.command(moved(BUNDLE, "content/bundles/v2/renamed", &[(YAML, "y0")])),
        Err(stale(BUNDLE, "y0", "y1"))
    );
    let mut ours = moved(BUNDLE, "content/bundles/v2/renamed", &[(YAML, "y1")]);
    ours.evidence.builtin = true;
    ours.evidence.tree_reads = false;
    let events = tree.command(ours).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(
        intended.intent.steps[0]
            .r#move
            .as_ref()
            .map(|m| m.to.as_str()),
        Some("content/bundles/v2/renamed")
    );
}

/// A sequence judges each step as its own command, refusing on the first stale one, and
/// keeps every step in one intent.
#[test]
fn a_sequence_judges_each_step_as_its_own_command_and_keeps_them_all() {
    let mut tree = Tree::baselined();
    tree.observe(edit(YAML, "y1"));
    let steps = vec![
        step_of(Some(replace("lock.yaml", "")), None, None),
        step_of(Some(replace(YAML, "y0")), None, None),
    ];
    assert_eq!(tree.command(sequence(steps)), Err(stale(YAML, "y0", "y1")));
    let steps = vec![
        Step {
            replace: None,
            create: Some(create("cache/x")),
            trash: None,
            r#move: None,
            purge: None,
        },
        step_of(None, Some(trash(YAML, &[(YAML, "y1")])), None),
        step_of(
            None,
            None,
            Some(moved(BUNDLE, "content/bundles/v2/z", &[(YAML, "y1")])),
        ),
        step_of(Some(replace("lock.yaml", "")), None, None),
    ];
    let mut cmd = sequence(steps);
    cmd.evidence.builtin = true;
    let events = tree.command(cmd).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(intended.intent.steps.len(), 4);
    assert_eq!(intended.intent.verb, "deps pull");
}

/// A sequence's steps are not judged on existence, so a retry can resume, while stale
/// content is still refused.
#[test]
fn a_sequences_steps_are_not_judged_on_existence_so_a_retry_can_resume() {
    let mut tree = Tree::baselined();
    tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Deleted, "f0", ""),
            change(YAML, ChangeStatus::Modified, "y0", "y1"),
        ],
        &[(FILE, ""), (YAML, "y1")],
        false,
    ));
    let steps = vec![
        step_of(None, Some(trash(FILE, &[])), None),
        step_of(None, None, Some(moved(FILE, BUNDLE, &[]))),
        Step {
            replace: None,
            create: Some(create(BUNDLE)),
            trash: None,
            r#move: None,
            purge: None,
        },
    ];
    assert_eq!(tree.command(sequence(steps)).map(|e| e.len()), Ok(1));
    pass_time(&mut tree, crate::PENDING_BOUND_SECONDS);
    let stale_trash = sequence(vec![step_of(
        None,
        Some(trash(FILE, &[(FILE, "f0")])),
        None,
    )]);
    assert_eq!(
        tree.command(stale_trash),
        Err(stale(FILE, "f0", &crate::etag_of(&[])))
    );
    let stale_move = sequence(vec![step_of(
        None,
        None,
        Some(moved(YAML, "x", &[(YAML, "y0")])),
    )]);
    assert_eq!(tree.command(stale_move), Err(stale(YAML, "y0", "y1")));
}

/// A sequence's plan evidence is judged once for all its steps.
#[test]
fn a_sequences_evidence_is_judged_once_for_all_its_steps() {
    let mut tree = Tree::baselined();
    let mut cmd = sequence(vec![step_of(Some(replace(FILE, "")), None, None)]);
    cmd.evidence.plan_rejection = Some(PlanRejected {
        code: "deps-application-x".to_string(),
        args: BTreeMap::new(),
    });
    assert!(matches!(
        tree.command(cmd),
        Err(LibraryTreeRejection::PlanRejected { .. })
    ));
}

// endregion

// region steps

/// A tree with one intent of `steps` replaces pending: its request id.
fn with_intent(tree: &mut Tree, steps: usize) -> String {
    let all = (0..steps)
        .map(|_| step_of(Some(replace(FILE, "")), None, None))
        .collect();
    let events = tree.command(sequence(all)).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    intended.intent.request_id.clone()
}

fn done(request: &str, step: u32, observed: &[(&str, &str)]) -> RecordStepDone {
    RecordStepDone {
        request_id: request.to_string(),
        step,
        observed: dirty(observed),
        commit: String::new(),
        revision_failed: String::new(),
    }
}

/// A step done ties what it left to its event's sequence and advances the intent until
/// the last step clears it.
#[test]
fn a_step_done_ties_what_it_left_to_its_events_sequence() {
    let mut tree = Tree::baselined();
    let request = with_intent(&mut tree, 2);
    let events = tree.fact(
        done(&request, 0, &[(FILE, "new")]),
        &format!("done:{request}:0"),
    );
    let [LibraryEvent::StepApplied(applied)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(applied.step, 0);
    let library = tree.library();
    assert_eq!(library.resources.get(FILE), Some(&resource(2, "new")));
    assert_eq!(library.pending.get(&request).map(|i| i.done), Some(1));
    tree.fact(
        done(&request, 1, &[(FILE, "newer")]),
        &format!("done:{request}:1"),
    );
    assert!(tree.library().pending.is_empty());
}

/// A step done names the tree it was applied to, which its stream's root does not say
/// back: a policy announcing the change needs the name.
#[test]
fn a_step_applied_names_its_tree() {
    let mut tree = Tree::baselined();
    let request = with_intent(&mut tree, 1);
    let events = tree.fact(
        done(&request, 0, &[(FILE, "new")]),
        &format!("done:{request}:0"),
    );
    let [LibraryEvent::StepApplied(applied)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(applied.name, TREE);
}

/// What a change announces is its paths and their content ids, the same for an observation
/// and for a step done; a path that is gone has none.
#[test]
fn a_change_announces_its_paths_and_their_content_ids() {
    let mut tree = Tree::baselined();
    let events = tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Modified, "old", "new"),
            change(YAML, ChangeStatus::Deleted, "gone", ""),
        ],
        &[(FILE, "new")],
        false,
    ));
    let [observed] = &events[..] else {
        panic!("{events:?}")
    };
    let announced = crate::announced(observed).expect("an observation announces");
    assert_eq!(announced.tree, TREE);
    assert_eq!(
        announced.paths,
        [
            (FILE.to_string(), "new".to_string()),
            (YAML.to_string(), String::new())
        ]
    );
    let mut tree = Tree::baselined();
    let request = with_intent(&mut tree, 1);
    let events = tree.fact(
        done(&request, 0, &[(FILE, "newer")]),
        &format!("done:{request}:0"),
    );
    let announced = crate::announced(&events[0]).expect("a step done announces");
    assert_eq!(announced.tree, TREE);
    assert_eq!(announced.paths, [(FILE.to_string(), "newer".to_string())]);
}

/// A rename announces both its paths: the new one with its content id and the old one gone.
#[test]
fn a_rename_announces_the_new_path_and_the_old_one_gone() {
    let mut renamed = change(FRAGMENT, ChangeStatus::Renamed, "o", "o");
    renamed.from_path = FILE.to_string();
    let event = LibraryEvent::TreeObserved(crate::TreeObserved {
        name: TREE.to_string(),
        changes: vec![renamed],
        ..crate::TreeObserved::default()
    });
    assert_eq!(
        crate::announced(&event)
            .expect("an observation announces")
            .paths,
        [
            (FRAGMENT.to_string(), "o".to_string()),
            (FILE.to_string(), String::new())
        ]
    );
}

/// The other events of the tree announce nothing.
#[test]
fn an_event_that_changes_no_path_announces_nothing() {
    let event = LibraryEvent::ChangeFailed(crate::ChangeFailed::default());
    assert_eq!(crate::announced(&event), None);
}

/// A step that is not the intent's next, or belongs to no intent, or was already done
/// records nothing.
#[test]
fn a_step_not_the_next_or_of_no_intent_records_nothing() {
    let mut tree = Tree::baselined();
    let request = with_intent(&mut tree, 2);
    assert!(tree.fact(done(&request, 1, &[]), "done:skip").is_empty());
    assert!(tree
        .fact(done("r-unknown", 0, &[]), "done:unknown")
        .is_empty());
    tree.fact(done(&request, 0, &[]), "done:0");
    assert!(tree.fact(done(&request, 0, &[]), "done:0-again").is_empty());
}

/// A failed step ends its intent once and a resent failure records nothing.
#[test]
fn a_failed_step_ends_its_intent_once() {
    let mut tree = Tree::baselined();
    let request = with_intent(&mut tree, 1);
    let failed = RecordStepFailed {
        request_id: request.clone(),
        step: 0,
        ext_err_txt: "permission denied".to_string(),
    };
    let events = tree.fact(failed.clone(), "failed:0");
    let [LibraryEvent::ChangeFailed(change)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(change.ext_err_txt, "permission denied");
    assert!(tree.library().pending.is_empty());
    assert!(tree.fact(failed, "failed:0-again").is_empty());
}

// endregion

// region attribution (step 10b U3)

/// A tree with one intent: `step`, alone, pending; its request id.
fn intending(tree: &mut Tree, step: Step) -> String {
    let events = tree.command(sequence(vec![step])).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    intended.intent.request_id.clone()
}

fn creating(path: &str, entries: &[(&str, &str)]) -> Step {
    Step {
        replace: None,
        create: Some(CreateDirectory {
            entries: dirty(entries),
            ..create(path)
        }),
        trash: None,
        r#move: None,
        purge: None,
    }
}

/// What a done step left becomes the record's dirty set.
#[test]
fn a_step_done_makes_what_it_left_the_records_dirty_set() {
    let mut tree = Tree::baselined();
    let request = intending(&mut tree, step_of(Some(replace(FILE, "")), None, None));
    tree.fact(done(&request, 0, &[(FILE, "new")]), "done:0");
    assert_eq!(
        tree.library().dirty,
        BTreeMap::from([(FILE.to_string(), "new".to_string())])
    );
}

/// An observation of exactly a pending step's ids is that step's completion, clearing
/// the intent.
#[test]
fn an_observation_of_exactly_a_pending_steps_ids_is_that_step_done() {
    let mut tree = Tree::baselined();
    let made = "content/bundles/v2/notes";
    let yaml = "content/bundles/v2/notes/bundle.yaml";
    let request = intending(&mut tree, creating(made, &[("bundle.yaml", "y1")]));
    let events = tree.observe(observation(
        "h-0",
        "h-0",
        vec![change(yaml, ChangeStatus::Added, "", "y1")],
        &[(yaml, "y1")],
        false,
    ));
    let [LibraryEvent::StepApplied(applied)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(applied.request_id, request);
    assert_eq!(applied.step, 0);
    assert_eq!(applied.observed, dirty(&[(yaml, "y1")]));
    let library = tree.library();
    assert!(library.pending.is_empty());
    assert_eq!(library.resources.get(yaml), Some(&resource(2, "y1")));
}

/// An observation holding a step's ids and more is recorded as caused by the intent.
#[test]
fn an_observation_of_a_steps_ids_and_more_is_recorded_as_the_intents() {
    let mut tree = Tree::baselined();
    let request = intending(&mut tree, step_of(Some(replace(FILE, "")), None, None));
    let events = tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Modified, "f0", "new"),
            change(YAML, ChangeStatus::Modified, "y0", "y1"),
        ],
        &[(FILE, "new"), (YAML, "y1")],
        false,
    ));
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(observed.intended.as_deref(), Some(request.as_str()));
    assert!(observed.external.is_none());
    assert!(
        tree.library().pending.is_empty(),
        "the intent's step is done"
    );
}

/// An outside change at a pending intent's path, with other ids than the intent's,
/// supersedes the intent.
#[test]
fn an_observation_of_other_ids_at_a_pending_path_supersedes_the_intent() {
    let mut tree = Tree::baselined();
    let request = intending(&mut tree, step_of(Some(replace(FILE, "")), None, None));
    let last = tree.library().last_cause;
    let key = observation_key(TREE, &last, "h-0", &dirty(&[(FILE, "by-hand")]));
    let events = tree.observe(edit(FILE, "by-hand"));
    let [LibraryEvent::TreeObserved(observed), LibraryEvent::IntentSuperseded(superseded)] =
        &events[..]
    else {
        panic!("{events:?}")
    };
    assert_eq!(observed.intended, None);
    assert_eq!(superseded.request_id, request);
    assert_eq!(superseded.by_cause, key);
    assert!(tree.library().pending.is_empty(), "no longer pending");
}

/// An outside change to an unrelated path leaves a pending intent pending.
#[test]
fn an_outside_change_of_another_path_leaves_a_pending_intent_pending() {
    let mut tree = Tree::baselined();
    let request = intending(&mut tree, step_of(Some(replace(FILE, "")), None, None));
    let events = tree.observe(edit(YAML, "by-hand"));
    let [LibraryEvent::TreeObserved(_)] = &events[..] else {
        panic!("{events:?}")
    };
    assert!(tree.library().pending.contains_key(&request));
}

/// An outside edit under the path a pending trash takes supersedes that intent.
#[test]
fn an_outside_edit_under_a_path_a_pending_trash_takes_supersedes_it() {
    let mut tree = Tree::baselined();
    let request = intending(&mut tree, step_of(None, Some(trash(BUNDLE, &[])), None));
    let events = tree.observe(edit(FILE, "by-hand"));
    let [LibraryEvent::TreeObserved(_), LibraryEvent::IntentSuperseded(superseded)] = &events[..]
    else {
        panic!("{events:?}")
    };
    assert_eq!(superseded.request_id, request);
}

/// A file made by hand where a pending creation was to create supersedes that intent.
#[test]
fn a_file_made_by_hand_where_a_pending_creation_creates_supersedes_it() {
    let mut tree = Tree::baselined();
    let made = "content/bundles/v2/notes";
    let other = "content/bundles/v2/notes/fragments/x.md";
    let request = intending(&mut tree, creating(made, &[("bundle.yaml", "y1")]));
    let events = tree.observe(observation(
        "h-0",
        "h-0",
        vec![change(other, ChangeStatus::Added, "", "x1")],
        &[(other, "x1")],
        false,
    ));
    let [LibraryEvent::TreeObserved(_), LibraryEvent::IntentSuperseded(superseded)] = &events[..]
    else {
        panic!("{events:?}")
    };
    assert_eq!(superseded.request_id, request);
}

/// A trash step is seen as done when everything under its path is observed gone.
#[test]
fn a_trash_step_is_seen_done_when_everything_under_its_path_is_gone() {
    let mut tree = Tree::baselined();
    let request = intending(&mut tree, step_of(None, Some(trash(BUNDLE, &[])), None));
    let events = tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Deleted, "f0", ""),
            change(YAML, ChangeStatus::Deleted, "y0", ""),
        ],
        &[(FILE, ""), (YAML, "")],
        false,
    ));
    let [LibraryEvent::StepApplied(applied)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(applied.request_id, request);
    assert_eq!(applied.observed, dirty(&[(FILE, ""), (YAML, "")]));
}

// endregion

/// A pending step's ids seen after HEAD moved are attributed to the outside, not the
/// intent, which stays pending.
#[test]
fn a_pending_steps_ids_seen_past_a_moved_head_are_the_outsides() {
    let mut tree = Tree::baselined();
    let request = intending(&mut tree, step_of(Some(replace(FILE, "")), None, None));
    let events = tree.observe(observation(
        "h-0",
        "h-1",
        vec![change(FILE, ChangeStatus::Modified, "f0", "new")],
        &[],
        false,
    ));
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(observed.intended, None);
    assert!(tree.library().pending.contains_key(&request));
}

/// A replace of a path holding several files is refused with the files listed, because
/// a call changes one resource.
#[test]
fn a_replace_of_a_path_holding_several_files_is_one_change_per_call() {
    let mut tree = Tree::baselined();
    tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Modified, "f0", "f1"),
            change(YAML, ChangeStatus::Modified, "y0", "y1"),
        ],
        &[(FILE, "f1"), (YAML, "y1")],
        false,
    ));
    assert_eq!(
        tree.command(replace(BUNDLE, "")),
        Err(LibraryTreeRejection::OneChangePerCall {
            paths: vec![
                "bundle.yaml".to_string(),
                "fragments/example.md".to_string()
            ]
        })
    );
    assert!(tree.command(replace(FILE, "f1")).is_ok());
}

// region the trash (step 10b U8, G12)

/// The one trash of `path`, recorded and done: its request id and the
/// seconds its intent was recorded at.
fn trashed(tree: &mut Tree, path: &str, keep: bool) -> (String, i64) {
    let events = tree
        .command(TrashPath {
            keep,
            ..trash(path, &[])
        })
        .unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    let at = tree
        .harness
        .pages()
        .last()
        .and_then(|page| page.meta.clone())
        .and_then(|meta| meta.recorded_at)
        .map(|at| at.seconds)
        .unwrap();
    let request = intended.intent.request_id.clone();
    tree.fact(
        done(&request, 0, &[(path, "")]),
        &format!("done:{request}:0"),
    );
    (request, at)
}

fn purge(request: &str, age_days: u32) -> PurgeTrash {
    PurgeTrash {
        name: TREE.to_string(),
        request_id: request.to_string(),
        age_days,
        writer: String::new(),
    }
}

/// A removal's trash slot records the time its intent was recorded and whether it is
/// kept, and outlives its intent so the daemon can purge it later.
#[test]
fn a_removal_s_slot_is_recorded_with_its_time_and_outlives_its_intent() {
    let mut tree = Tree::baselined();
    let (request, at) = trashed(&mut tree, BUNDLE, true);
    let library = tree.library();
    assert!(library.pending.is_empty());
    let slot = library.trashed.get(&request).expect("the slot");
    assert_eq!(slot.paths, vec![BUNDLE.to_string()]);
    assert_eq!(slot.trashed_at, at);
    assert!(slot.kept);
    let wire = library.wire();
    let slot = &wire.trashed[&request];
    assert_eq!(slot.trashed_at.as_ref().map(|t| t.seconds), Some(at));
    assert!(slot.kept);
}

/// A slot at least seven days old is purged by one purge command whose step removes the
/// slot once done.
#[test]
fn a_slot_seven_days_old_is_purged_by_its_one_step() {
    let mut tree = Tree::baselined();
    let (request, _) = trashed(&mut tree, BUNDLE, true);
    let events = tree.command(purge(&request, KEEP_DAYS)).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    let step = &intended.intent.steps[0];
    assert_eq!(
        step.purge.as_ref().map(|p| p.request_id.as_str()),
        Some(request.as_str())
    );
    assert!(tree.library().trashed.contains_key(&request), "until done");
    let purger = intended.intent.request_id.clone();
    tree.fact(done(&purger, 0, &[]), &format!("done:{purger}:0"));
    let library = tree.library();
    assert!(library.trashed.is_empty(), "{:?}", library.trashed);
    assert!(library.pending.is_empty());
}

/// A purge is the daemon's own intent: stamped with the generation of the writer that sent it, it is live to
/// that writer (a decision it makes is refused), where one stamped with none is a gone writer's.
#[test]
fn a_purge_is_held_by_the_writer_that_sent_it() {
    let mut tree = Tree::baselined();
    let (request, _) = trashed(&mut tree, BUNDLE, true);
    let events = tree
        .command(PurgeTrash {
            writer: "gen-1".to_string(),
            ..purge(&request, KEEP_DAYS)
        })
        .unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(intended.intent.writer, "gen-1");
    let purger = intended.intent.request_id.clone();
    assert_eq!(
        tree.command(abandon(&purger, "gen-1")).unwrap_err(),
        LibraryTreeRejection::IntentLive {
            request_id: purger.clone()
        }
    );
    assert!(tree.library().pending.contains_key(&purger));
}

/// A purge is refused for a slot younger than the keep period or one that is not there,
/// and the slot stays.
#[test]
fn a_slot_not_due_or_not_there_is_refused() {
    let mut tree = Tree::baselined();
    let (request, _) = trashed(&mut tree, BUNDLE, true);
    assert_eq!(
        tree.command(purge(&request, KEEP_DAYS - 1)),
        Err(LibraryTreeRejection::SlotNotDue {
            request_id: request.clone(),
            age_days: KEEP_DAYS - 1,
        })
    );
    assert_eq!(
        tree.command(purge("0199aaaa-0000-7000-8000-000000000000", 30)),
        Err(LibraryTreeRejection::NoSuchSlot {
            request_id: "0199aaaa-0000-7000-8000-000000000000".to_string(),
        })
    );
    assert!(tree.library().trashed.contains_key(&request));
}

/// A trash whose step failed moved nothing, so it leaves no slot.
#[test]
fn a_failed_trash_leaves_no_slot() {
    let mut tree = Tree::baselined();
    let events = tree.command(trash(BUNDLE, &[])).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    let request = intended.intent.request_id.clone();
    assert!(tree.library().trashed.contains_key(&request));
    tree.fact(
        RecordStepFailed {
            request_id: request.clone(),
            step: 0,
            ext_err_txt: "busy".to_string(),
        },
        "failed:trash",
    );
    assert!(tree.library().trashed.is_empty());
}

// endregion

/// A move into another tree is judged only on its source and read content here; its
/// target is the other tree's to judge.
#[test]
fn a_move_into_another_tree_does_not_judge_its_target_on_this_record() {
    let mut tree = Tree::baselined();
    tree.observe(edit(YAML, "y1"));
    let mut out = moved(BUNDLE, BUNDLE, &[(YAML, "y1")]);
    out.to_tree = "/work/other/.ctxloom".to_string();
    let events = tree.command(out).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    let step = intended.intent.steps[0].r#move.as_ref().unwrap();
    assert_eq!(step.to_tree, "/work/other/.ctxloom");
    // Within this tree the same target is there, and refused.
    pass_time(&mut tree, crate::PENDING_BOUND_SECONDS);
    assert_eq!(
        tree.command(moved(BUNDLE, BUNDLE, &[(YAML, "y1")])),
        Err(LibraryTreeRejection::ResourceExists {
            path: BUNDLE.to_string()
        })
    );
}

/// An export is recorded on its source tree as it was made, so a retry is answered with
/// it, and no resource changes.
#[test]
fn test_a_bundle_exported_is_recorded_as_made_and_changes_no_resource() {
    let mut tree = Tree::baselined();
    let before = tree.library().resources.clone();
    let exported = RecordBundleExported {
        request_id: "r-1".to_string(),
        bundle: "demo".to_string(),
        source: "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml".to_string(),
        destination: "/out/demo".to_string(),
    };
    let events = tree.fact(exported, "export:r-1");
    let [LibraryEvent::BundleExported(event)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(event.request_id, "r-1");
    assert_eq!(event.destination, "/out/demo");
    assert_eq!(
        event.source,
        "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml"
    );
    assert_eq!(tree.library().resources, before);
}

// region foreign writers (step 10c U10, L15, T26)

/// A foreign `ReplaceFile`: another tool's file, project-relative.
fn foreign(path: &str, base_oid: &str) -> ReplaceFile {
    ReplaceFile {
        foreign: true,
        verb: "project materialize".to_string(),
        ..replace(path, base_oid)
    }
}

fn foreign_file(path: &str, oid: &str) -> crate::ForeignFile {
    crate::ForeignFile {
        path: path.to_string(),
        new_oid: oid.to_string(),
    }
}

/// A foreign writer's sequence lists its files in the intent and is never judged on
/// library content of the same name.
#[test]
fn a_foreign_writers_sequence_lists_its_files_in_its_intent_and_judges_no_content_of_theirs() {
    let mut tree = Tree::baselined();
    // A library path of the same name moved on: a foreign step is never
    // judged on library content (no client is given one).
    tree.observe(edit("CLAUDE.md", "c1"));
    let mut cmd = sequence(vec![
        step_of(
            Some(foreign("/home/a/.ctxloom/records/x.claims.yaml", "")),
            None,
            None,
        ),
        step_of(Some(foreign("CLAUDE.md", "")), None, None),
    ]);
    cmd.verb = "project materialize".to_string();
    cmd.foreign = vec![
        foreign_file("/home/a/.ctxloom/records/x.claims.yaml", "r1"),
        foreign_file("CLAUDE.md", "c2"),
    ];
    let events = tree.command(cmd.clone()).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(intended.intent.foreign, cmd.foreign);
    assert_eq!(intended.intent.verb, "project materialize");
    assert_eq!(intended.intent.steps.len(), 2);
}

/// A foreign file outside a foreign writer's verb is refused, while every foreign
/// writer's verb accepts one.
#[test]
fn a_foreign_file_outside_a_foreign_writers_sequence_is_a_plan_rejection() {
    let mut tree = Tree::baselined();
    let rejected = |code: &str| {
        Err(LibraryTreeRejection::PlanRejected {
            code: code.to_string(),
            args: BTreeMap::new(),
        })
    };
    // Alone, as a command of its own.
    assert_eq!(
        tree.command(foreign("CLAUDE.md", "")),
        rejected(crate::FOREIGN_OUTSIDE_WRITER)
    );
    // In the sequence of a verb that writes no other tool's files.
    let mut cmd = sequence(vec![step_of(Some(foreign("CLAUDE.md", "")), None, None)]);
    cmd.verb = "bundle import".to_string();
    assert_eq!(tree.command(cmd), rejected(crate::FOREIGN_OUTSIDE_WRITER));
    // Each foreign writer's verb takes one.
    for verb in crate::FOREIGN_WRITERS {
        let mut cmd = sequence(vec![step_of(Some(foreign("CLAUDE.md", "")), None, None)]);
        cmd.verb = (*verb).to_string();
        assert_eq!(tree.command(cmd).map(|e| e.len()), Ok(1), "{verb}");
    }
    assert_eq!(tree.event_count(), 1 + crate::FOREIGN_WRITERS.len());
}

/// A foreign step's completion is folded into the foreign files, apart from the
/// library's resources and dirty set.
#[test]
fn a_foreign_steps_done_is_folded_apart_from_the_library() {
    let mut tree = Tree::baselined();
    let mut cmd = sequence(vec![
        step_of(Some(foreign("CLAUDE.md", "")), None, None),
        step_of(Some(replace("lock.yaml", "")), None, None),
    ]);
    cmd.verb = "project materialize".to_string();
    cmd.foreign = vec![foreign_file("CLAUDE.md", "c2")];
    let [LibraryEvent::ChangeIntended(intended)] = &tree.command(cmd).unwrap()[..] else {
        panic!("no intent")
    };
    let request = intended.intent.request_id.clone();
    let events = tree.fact(done(&request, 0, &[("CLAUDE.md", "c2")]), "done:0");
    assert_eq!(events.len(), 1, "{events:?}");
    let library = tree.library();
    assert_eq!(library.foreign.get("CLAUDE.md"), Some(&resource(2, "c2")));
    assert_eq!(library.resources.get("CLAUDE.md"), None);
    assert_eq!(library.dirty.get("CLAUDE.md"), None);
    // The library step after it is the library's as ever.
    tree.fact(done(&request, 1, &[("lock.yaml", "l1")]), "done:1");
    let library = tree.library();
    assert_eq!(library.resources.get("lock.yaml"), Some(&resource(3, "l1")));
    assert_eq!(library.foreign.get("lock.yaml"), None);
    assert!(library.pending.is_empty());
    assert_eq!(
        library
            .wire()
            .foreign
            .get("CLAUDE.md")
            .map(|r| (r.sequence, r.oid.as_str())),
        Some((2, "c2"))
    );
}

// region install facts (step 10c U4, L9, protos.md §1.2)

const CACHE_TREE: &str = "cache/bundles/example.com/r/demo/abc123";

fn installed(request: &str, step: u32) -> crate::RecordTreeInstalled {
    crate::RecordTreeInstalled {
        request_id: request.to_string(),
        step,
        identity: "ctxloom+file:///r//bundles/demo".to_string(),
        sha: "abc123".to_string(),
        tree: "t-demo".to_string(),
    }
}

/// A pull's intent: the tree's new directory, then the lock.
fn pulled(tree: &mut Tree) -> String {
    let steps = vec![
        Step {
            replace: None,
            create: Some(create(CACHE_TREE)),
            trash: None,
            r#move: None,
            purge: None,
        },
        step_of(Some(replace("lock.yaml", "")), None, None),
    ];
    let [LibraryEvent::ChangeIntended(intended)] = &tree.command(sequence(steps)).unwrap()[..]
    else {
        panic!("no intent")
    };
    intended.intent.request_id.clone()
}

/// A tree-installed fact completes its create step and ties its cache path to its
/// sequence, while a repeat, out-of-order or unknown one records nothing.
#[test]
fn a_tree_installed_completes_its_create_and_ties_its_cache_path_to_its_sequence() {
    let mut tree = Tree::baselined();
    let request = pulled(&mut tree);
    let events = tree.fact(installed(&request, 0), "installed:0");
    let [LibraryEvent::TreeInstalled(got)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(
        (got.step, got.sha.as_str(), got.tree.as_str()),
        (0, "abc123", "t-demo")
    );
    assert_eq!(got.identity, "ctxloom+file:///r//bundles/demo");
    let library = tree.library();
    assert_eq!(
        library.resources.get(CACHE_TREE),
        Some(&resource(2, "t-demo"))
    );
    assert_eq!(library.pending.get(&request).map(|i| i.done), Some(1));
    // The same fact again records nothing; a step not next records nothing.
    assert!(tree
        .fact(installed(&request, 0), "installed:0-again")
        .is_empty());
    assert!(tree.fact(installed(&request, 1), "installed:1").is_empty());
    assert!(tree
        .fact(installed("nobody", 0), "installed:nobody")
        .is_empty());
    // The lock, the sequence's last step, completes it.
    tree.fact(done(&request, 1, &[("lock.yaml", "l1")]), "done:1");
    assert!(tree.library().pending.is_empty());
}

// region content ids (D-ids-only: the stream holds ids, never a file's bytes)

/// An observation records the content id of each file it adds or changes, and
/// that id is all it records of the file.
#[test]
fn test_an_observation_records_the_content_id_of_each_file_added_or_changed() {
    let mut tree = Tree::new();
    let first = listing(&tree, &[(YAML, "y1"), (FRAGMENT, "f1")]);
    let events = listed(&mut tree, first);
    let [LibraryEvent::TreeObserved(baseline)] = &events[..] else {
        panic!("one baseline: {events:?}")
    };
    let mut recorded: Vec<(&str, &str)> = baseline
        .changes
        .iter()
        .map(|c| (c.path.as_str(), c.to_oid.as_str()))
        .collect();
    recorded.sort();
    assert_eq!(recorded, [(YAML, "y1"), (FRAGMENT, "f1")]);
}

/// A file's id is recorded when its content changes and never restated per
/// read; a deleted file carries none.
#[test]
fn test_only_a_changed_files_id_is_recorded_again() {
    let mut tree = Tree::new();
    let first = listing(&tree, &[(YAML, "y1"), (FRAGMENT, "f1")]);
    listed(&mut tree, first);
    let next = listing(&tree, &[(YAML, "y1"), (FRAGMENT, "f2")]);
    let events = listed(&mut tree, next);
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("one observation: {events:?}")
    };
    let paths: Vec<(&str, &str)> = observed
        .changes
        .iter()
        .map(|c| (c.path.as_str(), c.to_oid.as_str()))
        .collect();
    assert_eq!(paths, [(FRAGMENT, "f2")], "the changed file alone");
    let gone = listing(&tree, &[(FRAGMENT, "f2")]);
    let events = listed(&mut tree, gone);
    let [LibraryEvent::TreeObserved(observed)] = &events[..] else {
        panic!("one observation: {events:?}")
    };
    assert!(
        observed.changes.iter().all(|c| c.to_oid.is_empty()),
        "a deleted file has no id after: {observed:?}"
    );
}

// endregion

/// Every field of a folded tree survives the anchor round trip, none dropped or
/// defaulted.
#[test]
fn a_tree_with_every_field_set_is_the_tree_its_anchor_restores() {
    let library = crate::Library {
        name: TREE.to_string(),
        kind: Some(TreeKind::Home),
        head: "h-9".to_string(),
        tree: "t-9".to_string(),
        dirty: [("a.md".to_string(), "o1".to_string())].into(),
        last_cause: "cause".to_string(),
        pending: [(
            "req-1".to_string(),
            crate::Intent {
                request_id: "req-1".to_string(),
                verb: "deps pull".to_string(),
                steps: vec![step_of(Some(replace("a.md", "o0")), None, None)],
                base_cause: "base".to_string(),
                done: 1,
                foreign: Vec::new(),
                intended_at: Default::default(),
                writer: String::new(),
            },
        )]
        .into(),
        trashed: [(
            "req-2".to_string(),
            crate::Slot {
                paths: vec!["b.md".to_string()],
                trashed_at: 1_700_000_000,
                kept: true,
            },
        )]
        .into(),
        resources: [("a.md".to_string(), resource(4, "o1"))].into(),
        baseline_sequence: 3,
        baselined: true,
        foreign: [("c.md".to_string(), resource(6, "o2"))].into(),
    };
    assert_eq!(crate::Library::from_anchor(library.anchor()), library);
    let empty = crate::Library::default();
    assert_eq!(crate::Library::from_anchor(empty.anchor()), empty);
}

/// Restoring a snapshot of a folded tree yields the tree the fold made.
#[test]
fn a_tree_restored_from_its_snapshot_is_the_tree_the_fold_made() {
    use angzarr_embedded::markup::Snapshots;
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let folded = tree.harness.state();
    assert!(folded.state().baselined);
    let anchor = folded.snapshot().expect("a tree offers a snapshot");
    let mut restored = LibraryAggregate::default();
    restored.restore(anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}

// region writers

/// `replace` sent by the writer of generation `writer`.
fn replace_by(path: &str, base: &str, writer: &str) -> ReplaceFile {
    let mut cmd = replace(path, base);
    cmd.evidence.writer = writer.to_string();
    cmd
}

/// An intent is stamped with the generation of the writer that sent it: the command's evidence
/// names it, and the intent the event records, and the state folds, holds it.
#[test]
fn an_intent_is_stamped_with_the_generation_of_its_writer() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let events = tree.command(replace_by(FILE, "f1", "gen-1")).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(intended.intent.writer, "gen-1");
    assert_eq!(
        tree.library().pending[&intended.intent.request_id].writer,
        "gen-1"
    );
}

/// A writer that takes up an intent a gone writer left restamps it with its own generation; one
/// that holds it already, or an intent not pending, records nothing.
#[test]
fn a_resumed_intent_is_restamped_by_the_writer_that_resumes_it() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace_by(FILE, "f1", "gen-1")).unwrap());
    let resume = |writer: &str, request: &str| RecordIntentResumed {
        request_id: request.to_string(),
        writer: writer.to_string(),
    };
    let events = tree.fact(resume("gen-2", &first), &format!("resumed:{first}:gen-2"));
    let [LibraryEvent::IntentResumed(resumed)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(
        (resumed.request_id.as_str(), resumed.writer.as_str()),
        (first.as_str(), "gen-2")
    );
    assert_eq!(tree.library().pending[&first].writer, "gen-2");
    assert!(tree
        .fact(resume("gen-2", &first), "resumed:again")
        .is_empty());
    assert!(tree
        .fact(resume("gen-2", "no-such"), "resumed:none")
        .is_empty());
}

fn abandon(request: &str, writer: &str) -> AbandonIntent {
    AbandonIntent {
        name: TREE.to_string(),
        request_id: request.to_string(),
        by_cause: "request-2".to_string(),
        writer: writer.to_string(),
    }
}

/// An intent another writer holds is abandoned by a writer that decides so: superseded, naming
/// the request that found it, so it covers no path and its retry replans.
#[test]
fn an_intent_another_writer_holds_is_superseded_by_the_decision() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace_by(FILE, "f1", "gen-1")).unwrap());
    let events = tree.command(abandon(&first, "gen-2")).unwrap();
    let [LibraryEvent::IntentSuperseded(superseded)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(
        (superseded.request_id.as_str(), superseded.by_cause.as_str()),
        (first.as_str(), "request-2")
    );
    assert!(tree.library().pending.is_empty());
    tree.command(replace(FILE, "f1")).unwrap();
}

/// A decision that names no writer is evidence of nothing: the abandon of a pending intent is refused as live, so a sender cannot supply a gone writer by leaving its own out.
#[test]
fn an_abandon_naming_no_writer_is_refused_and_the_intent_stays_pending() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace_by(FILE, "f1", "gen-1")).unwrap());
    assert_eq!(
        tree.command(abandon(&first, "")).unwrap_err(),
        LibraryTreeRejection::IntentLive {
            request_id: first.clone()
        }
    );
    assert!(tree.library().pending.contains_key(&first));
}

/// The intent its deciding writer holds is live: the decision is refused, whatever the sender
/// believed, and the intent stays pending. One restamped by a resume is live to its new holder.
#[test]
fn an_intent_the_deciding_writer_holds_is_refused_live() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace_by(FILE, "f1", "gen-1")).unwrap());
    assert_eq!(
        tree.command(abandon(&first, "gen-1")).unwrap_err(),
        LibraryTreeRejection::IntentLive {
            request_id: first.clone()
        }
    );
    tree.fact(
        RecordIntentResumed {
            request_id: first.clone(),
            writer: "gen-2".to_string(),
        },
        "resumed:first",
    );
    assert_eq!(
        tree.command(abandon(&first, "gen-2")).unwrap_err(),
        LibraryTreeRejection::IntentLive {
            request_id: first.clone()
        }
    );
    assert!(tree.library().pending.contains_key(&first));
}

/// An intent no writer stamped (one an earlier build recorded) is held by none that is current,
/// and a request that is not pending records nothing.
#[test]
fn an_unstamped_intent_is_abandoned_and_a_settled_one_records_nothing() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace(FILE, "f1")).unwrap());
    assert!(matches!(
        &tree.command(abandon(&first, "gen-2")).unwrap()[..],
        [LibraryEvent::IntentSuperseded(_)]
    ));
    assert!(tree
        .command(abandon("no-such-request", "gen-2"))
        .unwrap()
        .is_empty());
}

// endregion

// region pending paths

/// The request id of the intent `events` record.
fn request_of(events: &[LibraryEvent]) -> String {
    let [LibraryEvent::ChangeIntended(intended)] = events else {
        panic!("{events:?}")
    };
    intended.intent.request_id.clone()
}

/// Let `seconds` of recorded time pass on the tree's stream: one harmless fact each, the
/// harness's clock moving a second for every call.
fn pass_time(tree: &mut Tree, seconds: i64) {
    for tick in 0..seconds {
        tree.fact(done("no-such-request", 0, &[]), &format!("tick:{tick}"));
    }
}

fn pending(path: &str, request: &str) -> LibraryTreeRejection {
    LibraryTreeRejection::PathPending {
        path: path.to_string(),
        request_id: request.to_string(),
    }
}

/// Two intents for the same path decided before either settles are not both recorded: the
/// second is refused, naming the path and the pending request.
#[test]
fn a_write_to_a_path_a_pending_intent_covers_is_refused_path_pending() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace(FILE, "f1")).unwrap());
    assert_eq!(
        tree.command(replace(FILE, "f1")).unwrap_err(),
        pending(FILE, &first)
    );
    assert_eq!(tree.library().pending.len(), 1, "one intent, not two");
}

/// The cover is every kind of write at or above or below the path: a trash of the bundle and
/// a move out of it are refused while one of its files is pending.
#[test]
fn a_trash_or_a_move_over_a_pending_path_is_refused() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace(FILE, "f1")).unwrap());
    let refused = tree.command(trash(BUNDLE, &[(FILE, "f1")])).unwrap_err();
    assert_eq!(refused, pending(BUNDLE, &first));
    let refused = tree
        .command(moved(BUNDLE, "content/bundles/v2/other", &[(FILE, "f1")]))
        .unwrap_err();
    assert_eq!(refused, pending(BUNDLE, &first));
}

/// A pending intent covers only its own paths: a write elsewhere goes through.
#[test]
fn a_write_to_another_path_is_not_refused_by_a_pending_intent() {
    let mut tree = Tree::baselined();
    tree.observe(observation(
        "h-0",
        "h-0",
        vec![
            change(FILE, ChangeStatus::Modified, "base", "f1"),
            change(YAML, ChangeStatus::Modified, "base", "y1"),
        ],
        &[(FILE, "f1"), (YAML, "y1")],
        false,
    ));
    tree.command(replace(FILE, "f1")).unwrap();
    tree.command(replace(YAML, "y1")).unwrap();
}

/// A sequence of steps over one path is not refused by its own steps: only another request's
/// intent covers a path.
#[test]
fn a_sequence_s_steps_are_not_refused_by_the_sequence_itself() {
    let mut tree = Tree::baselined();
    let request = with_intent(&mut tree, 2);
    assert_eq!(tree.library().pending.len(), 1);
    assert!(!request.is_empty());
}

/// Once the intent is settled (its last step applied) the path is free again.
#[test]
fn a_path_is_free_again_once_its_pending_intent_settles() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace(FILE, "f1")).unwrap());
    tree.fact(
        done(&first, 0, &[(FILE, "new")]),
        &format!("done:{first}:0"),
    );
    assert!(tree.library().pending.is_empty());
    tree.command(replace(FILE, "new")).unwrap();
}

/// An intent pending past the bound is superseded: it covers no path any more, judged from the
/// command's recorded time against the intent's, never from a clock read in the aggregate.
#[test]
fn an_intent_pending_past_the_bound_no_longer_covers_its_path() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace(FILE, "f1")).unwrap());
    pass_time(&mut tree, crate::PENDING_BOUND_SECONDS - 10);
    assert_eq!(
        tree.command(replace(FILE, "f1")).unwrap_err(),
        pending(FILE, &first),
        "still within the bound"
    );
    pass_time(&mut tree, 20);
    tree.command(replace(FILE, "f1")).unwrap();
}

/// An intent an earlier build recorded, in a snapshot with no `intended_at`, has an unknown age
/// and covers nothing, however long it has been pending: it never blocks a write.
#[test]
fn an_intent_restored_from_an_anchor_without_its_time_covers_no_path() {
    use angzarr_embedded::markup::Snapshots;
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    tree.command(replace(FILE, "f1")).unwrap();
    let mut anchor = tree.harness.state().snapshot().unwrap();
    for intent in anchor.pending.values_mut() {
        intent.intended_at = angzarr_embedded::Timestamp::default();
    }
    let mut restored = LibraryAggregate::default();
    restored.restore(anchor).unwrap();
    assert_eq!(restored.state().pending.len(), 1);
    assert!(restored
        .state()
        .pending
        .values()
        .all(|intent| intent.intended_at.seconds == 0));
    assert_eq!(restored.pending_cover(FILE, 1_000, ""), None);
}

/// The fold records when an intent was recorded, from its page's time, and the event itself
/// carries none.
#[test]
fn the_fold_sets_an_intent_s_time_from_its_page() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let events = tree.command(replace(FILE, "f1")).unwrap();
    let [LibraryEvent::ChangeIntended(intended)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(intended.intent.intended_at.seconds, 0, "not on the event");
    let held = &tree.library().pending[&intended.intent.request_id];
    let at = tree
        .harness
        .pages()
        .last()
        .and_then(|page| page.meta.clone())
        .and_then(|meta| meta.recorded_at)
        .unwrap();
    assert_eq!(held.intended_at.seconds, at.seconds);
}

/// D-cli-observe: the CLI writes a file itself and records an observation with no intent. One
/// at a pending intent's path supersedes the intent, which frees the path, and a retry of the
/// intent's plan fails stale at the compare, so its caller replans on what is there.
#[test]
fn an_outside_write_at_a_pending_path_supersedes_the_intent_and_the_old_plan_is_stale() {
    let mut tree = Tree::baselined();
    tree.observe(edit(FILE, "f1"));
    let first = request_of(&tree.command(replace(FILE, "f1")).unwrap());
    let events = tree.observe(edit(FILE, "by-hand"));
    assert!(
        events.iter().any(
            |event| matches!(event, LibraryEvent::IntentSuperseded(s) if s.request_id == first)
        ),
        "{events:?}"
    );
    assert!(tree.library().pending.is_empty());
    assert_eq!(
        tree.command(replace(FILE, "f1")).unwrap_err(),
        stale(FILE, "f1", "by-hand")
    );
    tree.command(replace(FILE, "by-hand")).unwrap();
}

// endregion
