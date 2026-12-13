//! A pull's sequence and its kill points.

use library_tree::{ForeignFile, TreeName};

use super::{evidence, pull_sequence, tree_points, DepsTree};

fn tree() -> TreeName {
    TreeName::home("brisk-copper-moth").expect("a tree")
}

fn installed(sha: &str) -> DepsTree {
    DepsTree {
        path: format!("cache/bundles/example.test/r/demo/{sha}"),
        files: vec![ctxloom_ports::Put::file("bundle.yaml", "version: 1\n")],
        identity: "ctxloom+git://example.test/r//bundles/demo".to_string(),
        sha: sha.to_string(),
        tree: format!("tree-{sha}"),
    }
}

/// Step 10c U4 (protos.md §1.2): a pull is a new directory per tree (no
/// entries: the cache is presence and identity), then the lock on the
/// token it was planned against, then each tree it no longer keeps into
/// the trash and the purge of its own slot, then each engine file, foreign,
/// listed in the intent; every step under the pull's verb, on its tree.
#[test]
fn a_pull_is_its_trees_then_its_lock_then_what_it_takes_away_then_other_tools_files() {
    let evidence = evidence();
    let sequence = pull_sequence(
        &tree(),
        "deps pull",
        (
            &[installed("a1"), installed("b2")],
            Some(("lock-oid".to_string(), "lock-base".to_string())),
            &[(
                "cache/bundles/example.test/r/demo/old".to_string(),
                vec![library_tree::DirtyPath {
                    path: "cache/bundles/example.test/r/demo/old/bundle.yaml".to_string(),
                    oid: "old-oid".to_string(),
                }],
            )],
        ),
        &[("CLAUDE.md".to_string(), "claude-oid".to_string())],
        &evidence,
    );
    assert_eq!(sequence.verb, "deps pull");
    assert_eq!(sequence.name, tree().to_string());
    let kinds: Vec<&str> = sequence
        .steps
        .iter()
        .map(|step| {
            if step.create.is_some() {
                "create"
            } else if step.replace.as_ref().is_some_and(|r| r.foreign) {
                "foreign"
            } else if step.replace.is_some() {
                "replace"
            } else if step.trash.is_some() {
                "trash"
            } else if step.purge.is_some() {
                "purge"
            } else {
                "none"
            }
        })
        .collect();
    assert_eq!(
        kinds,
        ["create", "create", "replace", "trash", "purge", "foreign"]
    );
    let create = sequence.steps[1].create.as_ref().expect("a create");
    assert_eq!(create.path, "cache/bundles/example.test/r/demo/b2");
    assert!(create.entries.is_empty());
    let lock = sequence.steps[2].replace.as_ref().expect("the lock");
    assert_eq!(
        (
            lock.path.as_str(),
            lock.new_oid.as_str(),
            lock.base_oid.as_str()
        ),
        ("lock.yaml", "lock-oid", "lock-base")
    );
    let trash = sequence.steps[3].trash.as_ref().expect("a trash");
    assert_eq!(trash.bases.len(), 1, "the files the plan read in the tree");
    assert!(!trash.keep, "a sequence's own trash is not kept");
    let foreign = sequence.steps[5].replace.as_ref().expect("a foreign file");
    assert_eq!(foreign.path, "CLAUDE.md");
    assert_eq!(
        sequence.foreign,
        [ForeignFile {
            path: "CLAUDE.md".to_string(),
            new_oid: "claude-oid".to_string(),
        }]
    );
    for step in &sequence.steps {
        let verb = [
            step.create.as_ref().map(|c| c.verb.as_str()),
            step.replace.as_ref().map(|r| r.verb.as_str()),
            step.trash.as_ref().map(|t| t.verb.as_str()),
        ];
        assert!(verb.iter().flatten().all(|verb| *verb == "deps pull"));
    }
}

/// A pull that takes nothing away purges nothing; one that writes no lock
/// has no lock step.
#[test]
fn a_pull_with_nothing_to_take_away_has_no_purge_and_one_with_no_lock_no_lock_step() {
    let sequence = pull_sequence(
        &tree(),
        "deps upgrade",
        (&[installed("a1")], None, &[]),
        &[],
        &evidence(),
    );
    assert_eq!(sequence.steps.len(), 1);
    assert!(sequence.steps[0].create.is_some());
    assert!(sequence.foreign.is_empty());
}

/// The kill points after a pull's trees (atomic_writes.feature's): the
/// first tree's is `tree-installed`, the last's `trees-installed` too, so
/// a pull of one tree reaches both.
#[test]
fn the_first_tree_and_the_last_are_each_a_kill_point() {
    assert_eq!(tree_points(0, 2), ["tree-installed"]);
    assert_eq!(tree_points(1, 2), ["trees-installed"]);
    assert_eq!(tree_points(0, 1), ["tree-installed", "trees-installed"]);
    assert!(tree_points(1, 3).is_empty());
}

// ------------------------------------------------------------ a pull made

use std::sync::{Arc, Mutex};

use ctxloom_ports::{Failure, Operated, Operation, Operations, Point};
use library_tree::{LibraryTreeRejection, Step};
use sessions::ProjectName;

use super::PullPlan;
use crate::fakes::Record;
use crate::{Landing, Observed, Pipeline, Site, StationError};

const REQUEST: &str = "0190a4c2-7d1e-7c3a-9b5f-0123456789ab";

/// Operations that make what they are told, and keep the path of each tree created.
#[derive(Default)]
struct Makes(Mutex<Vec<String>>);

impl Operations for Makes {
    fn operate(
        &self,
        _: &str,
        _: &str,
        operation: &Operation,
        _: &dyn Fn(Point),
    ) -> Result<Operated, Failure> {
        let Operation::CreateDir { path, .. } = operation else {
            panic!("not a tree put in the cache: {operation:?}")
        };
        self.0.lock().unwrap().push(path.clone());
        Ok(Operated::Done)
    }

    fn sweep_staging(&self, _: &str, _: &[String]) -> Result<(), Failure> {
        Ok(())
    }

    fn purge_slot(&self, _: &str, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

fn plan_of(shas: &[&str]) -> PullPlan {
    PullPlan {
        lock: None,
        lock_base: String::new(),
        installs: shas.iter().map(|sha| installed(sha)).collect(),
        removed: Vec::new(),
        foreign: Vec::new(),
    }
}

struct Rig {
    record: Record,
    operations: Arc<Makes>,
    points: Mutex<Vec<String>>,
    tree: TreeName,
    site: Site,
}

fn rig(resume_holds: bool) -> Rig {
    let project = ProjectName::parse("projects/amber-quiet-heron").unwrap();
    Rig {
        record: Record::new(resume_holds),
        operations: Arc::new(Makes::default()),
        points: Mutex::default(),
        tree: TreeName::checkout(project.clone(), "brisk-copper-moth").unwrap(),
        site: Site::checkout(project, "/p"),
    }
}

impl Rig {
    async fn pull(
        &self,
        plan: &PullPlan,
        pending: Option<(u32, Vec<Step>)>,
    ) -> Result<(), StationError> {
        let dies = |point: &str| self.points.lock().unwrap().push(point.to_string());
        let pipeline = Pipeline {
            recording: &self.record,
            scanner: Arc::new(crate::fakes::Tree::default()),
            operations: Some(Arc::clone(&self.operations) as Arc<dyn Operations>),
            vcs: None,
            dies_at: &dies,
            say: &|_: &str| {},
        };
        let observed = Observed {
            tree: self.tree.clone(),
            notices: Vec::new(),
        };
        let landing = Landing {
            site: &self.site,
            observed: &observed,
        };
        pipeline
            .write_pull(&landing, ("deps pull", REQUEST), plan, pending)
            .await
    }

    fn steps_of(&self, plan: &PullPlan) -> Vec<Step> {
        pull_sequence(
            &self.tree,
            "deps pull",
            (&plan.installs, None, &[]),
            &[],
            &evidence(),
        )
        .steps
    }
}

/// A fresh pull intends its sequence once, installs each tree in order, records each installed, and reaches its kill points in order: intended, the first tree, the last, done.
#[tokio::test]
async fn test_a_fresh_pull_intends_once_installs_each_tree_and_reaches_its_points() {
    let rig = rig(true);
    let plan = plan_of(&["a1", "b2"]);
    rig.pull(&plan, None).await.unwrap();
    assert_eq!(
        *rig.operations.0.lock().unwrap(),
        [installed("a1").path, installed("b2").path]
    );
    assert_eq!(
        rig.record.sent.lock().unwrap().len(),
        1 + 2,
        "the intent, then an installed each"
    );
    assert_eq!(
        *rig.points.lock().unwrap(),
        ["intended", "tree-installed", "trees-installed", "done"]
    );
}

/// A retried pull takes its intent up and installs only the trees from the first step not done.
#[tokio::test]
async fn test_a_retried_pull_installs_from_the_first_step_not_done() {
    let rig = rig(true);
    let plan = plan_of(&["a1", "b2"]);
    let pending = Some((1, rig.steps_of(&plan)));
    rig.pull(&plan, pending).await.unwrap();
    assert_eq!(*rig.operations.0.lock().unwrap(), [installed("b2").path]);
    assert_eq!(
        rig.record.sent.lock().unwrap().len(),
        1,
        "one installed, no intent"
    );
}

/// A retry whose intent was superseded before it was taken up is refused stale and installs nothing.
#[tokio::test]
async fn test_a_retried_pull_whose_intent_was_superseded_installs_nothing() {
    let rig = rig(false);
    let plan = plan_of(&["a1"]);
    let pending = Some((0, rig.steps_of(&plan)));
    let refused = rig.pull(&plan, pending).await.unwrap_err();
    assert!(matches!(
        refused,
        StationError::Refused(LibraryTreeRejection::PlanStale { .. })
    ));
    assert!(rig.operations.0.lock().unwrap().is_empty());
}

/// A create step the plan no longer holds cannot be resumed: it fails naming the request and the step, and installs nothing.
#[tokio::test]
async fn test_an_install_the_plan_no_longer_holds_cannot_be_resumed() {
    let rig = rig(true);
    let pending = Some((0, rig.steps_of(&plan_of(&["a1"]))));
    let failed = rig.pull(&plan_of(&["zz"]), pending).await.unwrap_err();
    let StationError::Failed { detail } = failed else {
        panic!("not failed: {failed:?}")
    };
    assert!(
        detail.contains(REQUEST) && detail.contains("step 0"),
        "{detail}"
    );
    assert!(rig.operations.0.lock().unwrap().is_empty());
}
