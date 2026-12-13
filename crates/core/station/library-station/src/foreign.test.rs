//! A foreign writer's steps: the paths they name and the points they stop at; the flow itself is
//! atomic_writes.feature's.

use super::{after_step, files_of, sequence_of, step_path, ForeignPut};

/// A foreign file under the project root is named relative to it (any separator style); a sibling sharing the root's name prefix, a home record, or a file with no project is named as it is.
#[test]
fn a_foreign_file_below_the_project_is_named_from_its_root_and_any_other_as_it_is() {
    assert_eq!(step_path("/work/demo", "/work/demo/CLAUDE.md"), "CLAUDE.md");
    assert_eq!(
        step_path("/work/demo/", "/work/demo/out/.claude/settings.json"),
        "out/.claude/settings.json"
    );
    assert_eq!(
        step_path("C:\\work\\demo", "C:\\work\\demo\\out\\CLAUDE.md"),
        "out/CLAUDE.md"
    );
    // A sibling whose name the root's is a prefix of is not below it.
    assert_eq!(
        step_path("/work/demo", "/work/demo-two/CLAUDE.md"),
        "/work/demo-two/CLAUDE.md"
    );
    // The home's record, and any file with no project, as it is.
    assert_eq!(
        step_path("/work/demo", "/home/a/.ctxloom/records/x.claims.yaml"),
        "/home/a/.ctxloom/records/x.claims.yaml"
    );
    assert_eq!(
        step_path("", "/work/demo/CLAUDE.md"),
        "/work/demo/CLAUDE.md"
    );
    assert_eq!(step_path("/work/demo", "/work/demo"), "/work/demo");
}

/// The kill point after a foreign step is named `step-N`, counting from one.
#[test]
fn the_point_after_a_foreign_step_is_named_by_its_place_from_one() {
    assert_eq!(after_step(1), "step-1");
    assert_eq!(after_step(2), "step-2");
}

/// A removal resumed from its intent alone rebuilds the outside-file operation with a keep boundary at the file's own directory or the project root, never above the filesystem root.
#[test]
fn a_removal_resumed_from_its_intent_alone_empties_nothing_above_its_root() {
    let removed = |root: &str, path: &str| match super::removal(root, path) {
        ctxloom_ports::Operation::Outside {
            path,
            bytes,
            executable,
            keep,
        } => {
            assert!(bytes.is_none() && !executable);
            (path, keep)
        }
        other => panic!("not another tool's file: {other:?}"),
    };
    assert_eq!(
        removed("/work/demo/", "out/CLAUDE.md"),
        (
            "/work/demo/out/CLAUDE.md".to_string(),
            "/work/demo".to_string()
        )
    );
    assert_eq!(
        removed("/work/demo", "/home/a/.ctxloom/records/x.claims.yaml"),
        (
            "/home/a/.ctxloom/records/x.claims.yaml".to_string(),
            "/home/a/.ctxloom/records".to_string()
        )
    );
    assert_eq!(
        removed("C:\\work", "C:\\home\\records\\x.yaml"),
        (
            "C:\\home\\records\\x.yaml".to_string(),
            "C:\\home\\records".to_string()
        )
    );
    assert_eq!(
        removed("", "/work/demo/CLAUDE.md"),
        ("/work/demo/CLAUDE.md".to_string(), "/work/demo".to_string())
    );
    // With no project, a path is as the step named it, never put below
    // the filesystem's root.
    assert_eq!(
        removed("", "CLAUDE.md"),
        ("CLAUDE.md".to_string(), String::new())
    );
}

// ------------------------------------------------------------ a foreign write made

use std::sync::{Arc, Mutex};

use ctxloom_ports::{Failure, Operated, Operation, Operations, Point};
use library_tree::{Evidence, LibraryTreeRejection, Step, TreeName};
use sessions::ProjectName;

use crate::fakes::Record;
use crate::{Landing, Observed, Pipeline, Site, StationError};

const REQUEST: &str = "0190a4c2-7d1e-7c3a-9b5f-0123456789ab";

/// Operations that make what they are told, and keep the path of each.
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
        let Operation::Outside { path, bytes, .. } = operation else {
            panic!("not another tool's file: {operation:?}")
        };
        let what = if bytes.is_some() { "put" } else { "remove" };
        self.0.lock().unwrap().push(format!("{what} {path}"));
        Ok(Operated::Done)
    }

    fn sweep_staging(&self, _: &str, _: &[String]) -> Result<(), Failure> {
        Ok(())
    }

    fn purge_slot(&self, _: &str, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

fn put(path: &str, text: &str) -> ForeignPut {
    ForeignPut {
        path: path.to_string(),
        bytes: Some(text.as_bytes().to_vec()),
        executable: false,
        keep: String::new(),
    }
}

fn evidence() -> Evidence {
    Evidence {
        tree_reads: true,
        plan_rejection: None,
        builtin: false,
        writer: String::new(),
    }
}

/// What a foreign write is made over: its record and operations, and the points it reached.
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
    async fn write(
        &self,
        pending: Option<(u32, Vec<Step>)>,
        puts: &[ForeignPut],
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
            .write_foreign(&landing, "materialize", REQUEST, pending, puts)
            .await
    }

    fn steps_of(&self, puts: &[ForeignPut]) -> Vec<Step> {
        sequence_of(&self.tree, "materialize", &files_of("/p", puts), evidence()).steps
    }

    fn made(&self) -> Vec<String> {
        self.operations.0.lock().unwrap().clone()
    }

    fn reached(&self) -> Vec<String> {
        self.points.lock().unwrap().clone()
    }
}

/// A fresh foreign write sends its sequence intent once, makes each file in order, records each step done, and stops at its kill points in order: intended, after each step, done.
#[tokio::test]
async fn test_a_fresh_foreign_write_intends_once_makes_each_file_and_records_each_step() {
    let rig = rig(true);
    let puts = [
        put("/p/CLAUDE.md", "one"),
        put("/home/a/record.yaml", "two"),
    ];
    rig.write(None, &puts).await.unwrap();
    assert_eq!(rig.made(), ["put /p/CLAUDE.md", "put /home/a/record.yaml"]);
    assert_eq!(
        rig.record.sent.lock().unwrap().len(),
        1 + 2,
        "the intent, then a step done each"
    );
    assert_eq!(rig.reached(), ["intended", "step-1", "step-2", "done"]);
}

/// A retry resumes where it stopped: the intent is taken up (not sent again), the step already done is not made again, and the rest are.
#[tokio::test]
async fn test_a_retried_foreign_write_resumes_at_the_first_step_not_done() {
    let rig = rig(true);
    let puts = [put("/p/CLAUDE.md", "one"), put("/p/out/a.md", "two")];
    let pending = Some((1, rig.steps_of(&puts)));
    rig.write(pending, &puts).await.unwrap();
    assert_eq!(rig.made(), ["put /p/out/a.md"]);
    assert_eq!(
        rig.record.sent.lock().unwrap().len(),
        1,
        "one step done, no intent"
    );
    assert_eq!(rig.reached(), ["intended", "step-2", "done"]);
}

/// A retry whose intent was superseded before it was taken up is refused stale and makes nothing.
#[tokio::test]
async fn test_a_retry_whose_intent_was_superseded_makes_nothing() {
    let rig = rig(false);
    let puts = [put("/p/CLAUDE.md", "one")];
    let pending = Some((0, rig.steps_of(&puts)));
    let refused = rig.write(pending, &puts).await.unwrap_err();
    assert!(matches!(
        refused,
        StationError::Refused(LibraryTreeRejection::PlanStale { .. })
    ));
    assert!(rig.made().is_empty());
    assert!(rig.record.sent.lock().unwrap().is_empty());
}

/// A removal the re-plan no longer holds is made from its intent alone, so resuming it removes the file and records the step done.
#[tokio::test]
async fn test_a_removal_the_plan_no_longer_holds_is_made_from_its_intent_alone() {
    let rig = rig(true);
    let gone = ForeignPut {
        bytes: None,
        ..put("/p/CLAUDE.md", "")
    };
    let pending = Some((0, rig.steps_of(std::slice::from_ref(&gone))));
    rig.write(pending, &[]).await.unwrap();
    assert_eq!(rig.made(), ["remove /p/CLAUDE.md"]);
    assert_eq!(rig.record.sent.lock().unwrap().len(), 1);
}

/// A step that writes content the plan no longer holds cannot be resumed: it fails, saying which request and step, and nothing is made.
#[tokio::test]
async fn test_a_step_the_plan_no_longer_holds_cannot_be_resumed() {
    let rig = rig(true);
    let pending = Some((0, rig.steps_of(&[put("/p/CLAUDE.md", "one")])));
    let failed = rig.write(pending, &[]).await.unwrap_err();
    let StationError::Failed { detail } = failed else {
        panic!("not failed: {failed:?}")
    };
    assert!(
        detail.contains(REQUEST) && detail.contains("step 0"),
        "{detail}"
    );
    assert!(rig.made().is_empty());
}

/// An operation that cannot run stops the write at that step, said in its own diagnostic, with nothing recorded done.
#[tokio::test]
async fn test_a_file_that_cannot_be_made_stops_the_write_unrecorded() {
    struct Cannot;
    impl Operations for Cannot {
        fn operate(
            &self,
            _: &str,
            _: &str,
            _: &Operation,
            _: &dyn Fn(Point),
        ) -> Result<Operated, Failure> {
            Err(Box::new(StationError::Failed {
                detail: "disk full".to_string(),
            }))
        }
        fn sweep_staging(&self, _: &str, _: &[String]) -> Result<(), Failure> {
            Ok(())
        }
        fn purge_slot(&self, _: &str, _: &str) -> Result<(), Failure> {
            Ok(())
        }
    }
    let mut rig = rig(true);
    rig.operations = Arc::new(Makes::default());
    let puts = [put("/p/CLAUDE.md", "one")];
    let record = &rig.record;
    let pipeline = Pipeline {
        recording: record,
        scanner: Arc::new(crate::fakes::Tree::default()),
        operations: Some(Arc::new(Cannot) as Arc<dyn Operations>),
        vcs: None,
        dies_at: &|_: &str| {},
        say: &|_: &str| {},
    };
    let observed = Observed {
        tree: rig.tree.clone(),
        notices: Vec::new(),
    };
    let landing = Landing {
        site: &rig.site,
        observed: &observed,
    };
    let failed = pipeline
        .write_foreign(&landing, "materialize", REQUEST, None, &puts)
        .await
        .unwrap_err();
    assert!(
        matches!(failed, StationError::Diagnosed { .. }),
        "{failed:?}"
    );
    assert_eq!(record.sent.lock().unwrap().len(), 1, "the intent only");
}
