//! The write pipeline's pure parts: where a write lands among the trees
//! observed, its command id, what an operation that made nothing is, and
//! where a trashed path is kept.

use coded_diagnostic::Diagnostic;
use library_tree::TreeName;
use sessions::ProjectName;

use crate::writes::{Lands, Scope};
use crate::{Observed, Site, StationError};

use super::{landing_of, request_bytes, step_path, Pipeline};
use crate::fakes::Record;

fn observed(tree: TreeName) -> Observed {
    Observed {
        tree,
        notices: Vec::new(),
    }
}

fn seen(with_project: bool) -> Vec<(Site, Observed)> {
    let project = ProjectName::parse("projects/amber-quiet-heron").unwrap();
    let mut seen = Vec::new();
    if with_project {
        seen.push((
            Site::checkout(project.clone(), "/work/demo"),
            observed(TreeName::checkout(project, "brisk-copper-moth").unwrap()),
        ));
    }
    seen.push((
        Site::Home {
            tree: "/home/alice/.ctxloom".to_string(),
        },
        observed(TreeName::home("calm-otter-run").unwrap()),
    ));
    seen
}

/// A content write lands in the project checkout when one is observed and else in the home; a layer write lands in its own scope, and a project layer has no landing without a checkout.
#[test]
fn test_content_lands_in_the_checkout_else_the_home_and_a_layer_in_its_scope() {
    let both = seen(true);
    let at = |lands| landing_of(&both, lands).map(|l| l.site.tree().to_string());
    assert_eq!(at(Lands::Content).as_deref(), Some("/work/demo/.ctxloom"));
    assert_eq!(
        at(Lands::Layer(Scope::Project)).as_deref(),
        Some("/work/demo/.ctxloom")
    );
    assert_eq!(
        at(Lands::Layer(Scope::Home)).as_deref(),
        Some("/home/alice/.ctxloom")
    );
    let home = seen(false);
    assert_eq!(
        landing_of(&home, Lands::Content).map(|l| l.site.tree().to_string()),
        Some("/home/alice/.ctxloom".to_string())
    );
    assert!(landing_of(&home, Lands::Layer(Scope::Project)).is_none());
}

/// A write's command id is the request's own UUID, so a retry under the same id is a duplicate; an id that is no UUID is refused, never replaced by a minted one.
#[test]
fn test_the_command_id_is_the_requests_own_uuid() {
    let id = "0190a4c2-7d1e-7c3a-9b5f-0123456789ab";
    assert_eq!(
        uuid::Uuid::from_bytes(request_bytes(id).unwrap()).to_string(),
        id,
        "a retry under the same id is a duplicate"
    );
    assert!(
        request_bytes("not a uuid").is_err(),
        "an id that is no UUID is refused, never minted over"
    );
}

/// An operation that made nothing is the domain's refusal: something at the
/// path it creates is `ResourceExists` (D4, NOREPLACE), nothing at the path
/// it takes `NoSuchResource`; one that made its change is no refusal.
#[test]
fn test_an_operation_that_made_nothing_is_the_domain_s_refusal() {
    use ctxloom_ports::Operated;
    assert!(super::not_made(Operated::Done).is_none());
    let code = |operated| match super::not_made(operated) {
        Some(StationError::Refused(rejection)) => format!("{rejection:?}")
            .split([' ', '{'])
            .next()
            .unwrap_or_default()
            .to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        code(Operated::Exists {
            path: "content/bundles/v2/notes".to_string()
        }),
        "ResourceExists"
    );
    assert_eq!(
        code(Operated::Missing {
            path: "content/bundles/v2/demo".to_string()
        }),
        "NoSuchResource"
    );
}

/// An operation the writer refused stale (the file was not what its plan
/// read) is the domain's `PlanStale`, naming what was planned on and what
/// was found, so the request answers stale and the file is left as it is.
#[test]
fn test_an_operation_refused_stale_is_the_domains_plan_stale() {
    use ctxloom_ports::Operated;
    let Some(StationError::Refused(rejection)) = super::not_made(Operated::Stale {
        path: "config.yaml".to_string(),
        expected: "read".to_string(),
        found: "edited".to_string(),
    }) else {
        panic!("not refused")
    };
    assert_eq!(
        rejection,
        library_tree::LibraryTreeRejection::PlanStale {
            path: "config.yaml".to_string(),
            expected: "read".to_string(),
            found: "edited".to_string(),
        }
    );
}

/// Step 10b texts.md §3 (G12): a write that took a path into the trash says
/// where it is kept, both as the tree shows them (its directory's own name
/// first); any other step says nothing.
#[test]
fn test_a_trash_step_says_where_its_path_is_kept() {
    let trash = crate::writes::Shape::Trash {
        path: "content/bundles/v2/demo".to_string(),
        bases: Vec::new(),
    };
    let [said] = &super::trashed_notice("/work/demo/.ctxloom", &trash, "r-1")[..] else {
        panic!("one notice")
    };
    assert_eq!(said.code(), "library-station-notice-trashed");
    assert!(
        said.to_string()
            .contains(".ctxloom/content/bundles/v2/demo")
            && said.to_string().contains(".ctxloom/state/trash/r-1/"),
        "{said}"
    );
    let replace = crate::writes::Shape::Replace {
        path: "config.yaml".to_string(),
        bytes: Vec::new(),
        executable: false,
        base_oid: String::new(),
    };
    assert!(super::trashed_notice("/work/demo/.ctxloom", &replace, "r-1").is_empty());
    let windows = super::trashed_notice(r"C:\work\.ctxloom", &trash, "r-2")
        .pop()
        .unwrap();
    assert!(
        windows.to_string().contains(".ctxloom/state/trash/r-2/"),
        "{windows}"
    );
}

/// Step 10b U9 (G12): a sequence that keeps its trash (`clean`'s) says where
/// each path is kept; one that purges its own slot (a forced import's) says
/// nothing, as it keeps none.
#[test]
fn test_a_sequence_says_where_each_kept_path_is_and_a_purging_one_nothing() {
    use crate::writes::Shape;
    let trash = |path: &str| Shape::Trash {
        path: path.to_string(),
        bases: Vec::new(),
    };
    let clean = Shape::Sequence(vec![trash("cache/repos"), trash("cache/context")]);
    let said = super::trashed_notice("/work/demo/.ctxloom", &clean, "r-1");
    assert_eq!(said.len(), 2);
    assert!(
        said[1].to_string().contains(".ctxloom/cache/context"),
        "{}",
        said[1]
    );
    let import = Shape::Sequence(vec![trash("content/bundles/v2/demo"), Shape::Purge]);
    assert!(super::trashed_notice("/work/demo/.ctxloom", &import, "r-1").is_empty());
}

/// A step's path is the path its kind names: a trash step its path, a purge step its slot under `state/trash`.
#[test]
fn test_a_steps_path_is_its_kinds_own() {
    let step = library_tree::Step {
        replace: None,
        create: None,
        trash: Some(library_tree::TrashPath {
            name: String::new(),
            verb: String::new(),
            path: "content/bundles/v2/demo".to_string(),
            bases: Vec::new(),
            evidence: library_tree::Evidence {
                tree_reads: true,
                plan_rejection: None,
                builtin: false,
                writer: String::new(),
            },
            keep: true,
        }),
        r#move: None,
        purge: None,
    };
    assert_eq!(step_path(&step), "content/bundles/v2/demo");
    let purge = library_tree::Step {
        trash: None,
        purge: Some(library_tree::PurgeSlot {
            request_id: "r-0".to_string(),
        }),
        ..step
    };
    assert_eq!(step_path(&purge), "state/trash/r-0");
}

// ------------------------------------------------------ a writer's generation

use std::sync::Arc;

use crate::writes::Intended;

fn pipeline(record: &Record) -> Pipeline<'_, Record> {
    Pipeline {
        recording: record,
        scanner: Arc::new(crate::fakes::Tree::default()),
        operations: None,
        vcs: None,
        dies_at: &|_: &str| {},
        say: &|_: &str| {},
    }
}

fn project_tree() -> TreeName {
    let project = ProjectName::parse("projects/amber-quiet-heron").unwrap();
    TreeName::checkout(project, "brisk-copper-moth").unwrap()
}

fn replace_step() -> library_tree::Step {
    library_tree::Step {
        replace: Some(library_tree::ReplaceFile {
            foreign: false,
            name: String::new(),
            verb: "config set".to_string(),
            path: "config.yaml".to_string(),
            base_oid: "read".to_string(),
            new_oid: String::new(),
            evidence: library_tree::Evidence {
                tree_reads: true,
                plan_rejection: None,
                builtin: false,
                writer: String::new(),
            },
        }),
        create: None,
        trash: None,
        r#move: None,
        purge: None,
    }
}

/// A resume that lost the race to an abandon is no resume: the retry is refused `PlanStale` of its first step's path, naming what it was planned on, and nothing is sent.
#[tokio::test]
async fn test_a_resume_that_lost_the_race_to_an_abandon_is_refused_stale() {
    let record = Record::new(false);
    let refused = pipeline(&record)
        .resume(&project_tree(), "req-1", &[replace_step()])
        .await
        .unwrap_err();
    let StationError::Refused(library_tree::LibraryTreeRejection::PlanStale {
        path, expected, ..
    }) = refused
    else {
        panic!("not stale: {refused:?}")
    };
    assert_eq!(path, "config.yaml");
    assert_eq!(
        expected,
        library_tree::etag_of(&[library_tree::DirtyPath {
            path: "config.yaml".to_string(),
            oid: "read".to_string(),
        }])
    );
    assert!(record.sent.lock().unwrap().is_empty());
}

/// A resume that this generation holds goes on, with nothing refused.
#[tokio::test]
async fn test_a_resume_this_generation_holds_goes_on() {
    let record = Record::new(true);
    pipeline(&record)
        .resume(&project_tree(), "req-1", &[replace_step()])
        .await
        .unwrap();
}

/// An intent is sent stamped with the generation of the writer that sends it, whatever evidence the plan carried.
#[tokio::test]
async fn test_an_intent_is_sent_stamped_with_the_writers_generation() {
    let record = Record::new(true);
    let tree = project_tree();
    let command = library_tree::ReplaceFile {
        foreign: false,
        name: tree.to_string(),
        verb: "config set".to_string(),
        path: "config.yaml".to_string(),
        base_oid: String::new(),
        new_oid: "n".to_string(),
        evidence: library_tree::Evidence {
            tree_reads: true,
            plan_rejection: None,
            builtin: false,
            writer: String::new(),
        },
    };
    let id = [7u8; 16];
    pipeline(&record)
        .send_intent(&tree, &Intended::Replace(command.clone()), id)
        .await
        .unwrap();
    let stamped = Intended::Replace(command).by_writer("gen-2");
    assert_eq!(
        *record.sent.lock().unwrap(),
        vec![crate::writes::command_book(&tree, &stamped, id)]
    );
}

// ------------------------------------------------------------ a step recorded in the version control

use ctxloom_ports::{
    Base, Checkout, Commit, Failure, Integrated, LibraryVcs, Operated, Operation, Operations,
    Point, Recorded, Revision, Step as VcsStep,
};

use prost::Message as _;

use crate::writes::{intent_of, Shape};
use crate::Made;

/// Operations that make anything and say so in the shared log.
struct Doing(Arc<std::sync::Mutex<Vec<String>>>);

impl Operations for Doing {
    fn operate(
        &self,
        _: &str,
        _: &str,
        _: &Operation,
        _: &dyn Fn(Point),
    ) -> Result<Operated, Failure> {
        self.0.lock().unwrap().push("operate".to_string());
        Ok(Operated::Done)
    }

    fn sweep_staging(&self, _: &str, _: &[String]) -> Result<(), Failure> {
        Ok(())
    }

    fn purge_slot(&self, _: &str, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

/// A version control that keeps each step it is asked to record, and answers as told. Its `commit` is the live-tree commit a step no longer uses.
struct Recording_ {
    events: Arc<std::sync::Mutex<Vec<String>>>,
    steps: std::sync::Mutex<Vec<(String, VcsStep)>>,
    answer: std::sync::Mutex<Option<Result<Option<Revision>, String>>>,
}

impl Recording_ {
    fn new(events: &Arc<std::sync::Mutex<Vec<String>>>) -> Recording_ {
        Recording_ {
            events: Arc::clone(events),
            steps: std::sync::Mutex::default(),
            answer: std::sync::Mutex::new(Some(Ok(Some(Revision::new("rev-1"))))),
        }
    }
}

#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl coded_diagnostic::Diagnostic for Refused {
    fn code(&self) -> &str {
        &self.0
    }
    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        Vec::new()
    }
}

impl LibraryVcs for Recording_ {
    fn open(&self, _: &str, _: Option<&Revision>) -> Result<Option<Checkout>, Failure> {
        unreachable!("a step is recorded, not opened")
    }

    fn list(&self, _: &str, _: Option<&Revision>) -> Result<Vec<Base>, Failure> {
        unreachable!()
    }

    fn commit(&self, _: &str, _: &Commit) -> Result<Option<Revision>, Failure> {
        panic!("a step is recorded from what it left, not committed from the live tree")
    }

    fn record(&self, tree: &str, step: &VcsStep) -> Result<Recorded, Failure> {
        self.events.lock().unwrap().push("record".to_string());
        self.steps
            .lock()
            .unwrap()
            .push((tree.to_string(), step.clone()));
        match self.answer.lock().unwrap().take().unwrap() {
            Ok(revision) => Ok(Recorded {
                revision,
                destination: Ok(None),
            }),
            Err(code) => Err(Box::new(Refused(code))),
        }
    }

    fn integrate(&self, _: &str, _: &Revision) -> Result<Integrated, Failure> {
        unreachable!()
    }

    fn advance(&self, _: &str, _: &Revision) -> Result<Revision, Failure> {
        unreachable!()
    }

    fn diff(&self, _: &str, _: &Revision, _: &Revision) -> Result<Vec<Base>, Failure> {
        unreachable!()
    }

    fn show(&self, _: &str, _: &Revision, _: &str) -> Result<Option<Vec<u8>>, Failure> {
        unreachable!()
    }

    fn release(&self, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

const STEP_REQUEST: &str = "0190a4c2-7d1e-7c3a-9b5f-0123456789ab";

/// A step of `shape` made through a pipeline whose version control is `vcs`: what the version control was asked, what the step's done fact carried, and the order things happened in.
struct Made_ {
    vcs: Arc<Recording_>,
    record: Record,
    events: Arc<std::sync::Mutex<Vec<String>>>,
}

async fn make(
    shape: &Shape,
    live: &[(&str, &str)],
    vcs: Option<Recording_>,
) -> (Made_, Result<(), StationError>) {
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let vcs = Arc::new(vcs.unwrap_or_else(|| Recording_::new(&events)));
    let mut record = Record::new(true);
    record.events = Some(Arc::clone(&events));
    let tree = project_tree();
    let intended = intent_of(
        &tree.to_string(),
        "fragment edit",
        shape,
        library_tree::Evidence {
            tree_reads: true,
            plan_rejection: None,
            builtin: false,
            writer: String::new(),
        },
        STEP_REQUEST,
    );
    let steps = intended.steps(STEP_REQUEST);
    let mut files = crate::fakes::Tree::default();
    for (path, oid) in live {
        files = files.file(path, oid);
    }
    let result = {
        let points = Arc::clone(&events);
        let pipeline = Pipeline {
            recording: &record,
            scanner: Arc::new(files),
            operations: Some(Arc::new(Doing(Arc::clone(&events))) as Arc<dyn Operations>),
            vcs: Some(Arc::clone(&vcs) as Arc<dyn LibraryVcs>),
            dies_at: &move |point: &str| points.lock().unwrap().push(point.to_string()),
            say: &|_: &str| {},
        };
        let made = Made {
            tree: &tree,
            dir: "/work/demo/.ctxloom",
            request_id: STEP_REQUEST,
        };
        pipeline
            .make_step(
                &made,
                pipeline.operations.as_ref().unwrap().as_ref(),
                (0, &steps[0]),
                shape,
            )
            .await
    };
    (
        Made_ {
            vcs,
            record,
            events,
        },
        result,
    )
}

fn replace(path: &str, text: &str, executable: bool) -> Shape {
    Shape::Replace {
        path: path.to_string(),
        bytes: text.as_bytes().to_vec(),
        executable,
        base_oid: String::new(),
    }
}

fn oid(text: &str) -> String {
    library_tree::content_id(text.as_bytes())
}

/// A done step's fact: the commit and the failure it carries.
fn done_of(made: &Made_) -> (String, String) {
    let sent = made.record.sent.lock().unwrap();
    let book = sent.last().expect("a done fact");
    let Some(angzarr_embedded::v1::command_page::Body::Fact(fact)) =
        book.page.as_ref().and_then(|page| page.body.clone())
    else {
        panic!("not a fact: {book:?}")
    };
    let wire =
        <library_tree::RecordStepDone as angzarr_embedded::markup::DomainMessage>::Wire::decode(
            fact.payload.unwrap().value.as_slice(),
        )
        .unwrap();
    (wire.commit, wire.revision_failed)
}

/// A replaced file is recorded from what the PLAN says it left, not the live file: its path, the plan's content id and executable bit, and the step's request and verb.
#[tokio::test]
async fn test_a_replaced_file_is_recorded_from_the_plans_oid_and_mode() {
    let shape = replace("config.yaml", "a: b\n", true);
    // The live file differs from the plan: another writer's bytes.
    let (made, result) = make(&shape, &[("config.yaml", "someone-elses")], None).await;
    result.unwrap();
    let steps = made.vcs.steps.lock().unwrap();
    let (tree, step) = &steps[0];
    assert_eq!(tree, "/work/demo/.ctxloom");
    assert_eq!(step.change.request_id, STEP_REQUEST);
    assert_eq!(step.change.subject, "fragment edit");
    assert_eq!(
        step.left,
        vec![ctxloom_ports::Left {
            path: "config.yaml".to_string(),
            oid: oid("a: b\n"),
            executable: Some(true),
            like: None,
        }]
    );
    assert!(step.destination.is_none());
}

/// The record is asked after the file is made and before the step is said done, with the `renamed` kill point between the file and the record (where a killed daemon leaves a file made and not recorded), and the done fact carries the revision it was answered.
#[tokio::test]
async fn test_a_step_is_recorded_after_its_operation_and_before_its_done_fact() {
    let shape = replace("config.yaml", "a: b\n", false);
    let (made, result) = make(&shape, &[("config.yaml", &oid("a: b\n"))], None).await;
    result.unwrap();
    assert_eq!(
        *made.events.lock().unwrap(),
        ["operate", "renamed", "record", "send"]
    );
    assert_eq!(done_of(&made), ("rev-1".to_string(), String::new()));
}

/// A record the version control refuses (another writer's bytes, a head that moved) is not a failed write: the step is done with no revision and the refusal's code.
#[tokio::test]
async fn test_a_refused_record_is_said_in_the_done_fact_and_never_fails_the_write() {
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let vcs = Recording_::new(&events);
    *vcs.answer.lock().unwrap() = Some(Err("worktree-git-step-changed".to_string()));
    let shape = replace("config.yaml", "a: b\n", false);
    let (made, result) = make(&shape, &[("config.yaml", &oid("a: b\n"))], Some(vcs)).await;
    result.unwrap();
    assert_eq!(
        done_of(&made),
        (String::new(), "worktree-git-step-changed".to_string())
    );
}

/// A tree that is no repository ctxloom owns answers no revision: the step is done with neither a commit nor a failure.
#[tokio::test]
async fn test_a_record_with_no_revision_leaves_the_done_fact_bare() {
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let vcs = Recording_::new(&events);
    *vcs.answer.lock().unwrap() = Some(Ok(None));
    let shape = replace("config.yaml", "a: b\n", false);
    let (made, result) = make(&shape, &[("config.yaml", &oid("a: b\n"))], Some(vcs)).await;
    result.unwrap();
    assert_eq!(done_of(&made), (String::new(), String::new()));
}

/// A removal is recorded as each file it took away, gone, with no mode to speak of.
#[tokio::test]
async fn test_a_trash_is_recorded_as_each_file_gone() {
    let shape = Shape::Trash {
        path: "content/bundles/v2/demo".to_string(),
        bases: vec![
            ctxloom_ports::Base {
                path: "content/bundles/v2/demo/bundle.yaml".to_string(),
                oid: "b1".to_string(),
            },
            ctxloom_ports::Base {
                path: "content/bundles/v2/demo/fragments/a.md".to_string(),
                oid: "b2".to_string(),
            },
        ],
    };
    let (made, result) = make(&shape, &[], None).await;
    result.unwrap();
    let steps = made.vcs.steps.lock().unwrap();
    let left = &steps[0].1.left;
    assert_eq!(
        left.iter()
            .map(|l| (l.path.as_str(), l.oid.as_str()))
            .collect::<Vec<_>>(),
        [
            ("content/bundles/v2/demo/bundle.yaml", ""),
            ("content/bundles/v2/demo/fragments/a.md", "")
        ]
    );
    assert!(left
        .iter()
        .all(|l| l.executable.is_none() && l.like.is_none()));
}

/// A new directory is recorded as the files its intent lists, each with the content id and the executable bit its plan gave it.
#[tokio::test]
async fn test_a_created_directory_is_recorded_as_its_files_with_their_plans_modes() {
    let shape = Shape::Create {
        path: "content/bundles/v2/demo".to_string(),
        files: vec![
            ctxloom_ports::Put {
                path: "bundle.yaml".to_string(),
                bytes: b"v: 1\n".to_vec(),
                executable: false,
            },
            ctxloom_ports::Put {
                path: "skills/s/run.sh".to_string(),
                bytes: b"echo\n".to_vec(),
                executable: true,
            },
        ],
    };
    let live = [
        ("content/bundles/v2/demo/bundle.yaml", oid("v: 1\n")),
        ("content/bundles/v2/demo/skills/s/run.sh", oid("echo\n")),
    ];
    let live: Vec<(&str, &str)> = live.iter().map(|(p, o)| (*p, o.as_str())).collect();
    let (made, result) = make(&shape, &live, None).await;
    result.unwrap();
    let steps = made.vcs.steps.lock().unwrap();
    let modes: Vec<(&str, Option<bool>)> = steps[0]
        .1
        .left
        .iter()
        .map(|l| (l.path.as_str(), l.executable))
        .collect();
    assert_eq!(
        modes,
        [
            ("content/bundles/v2/demo/bundle.yaml", Some(false)),
            ("content/bundles/v2/demo/skills/s/run.sh", Some(true))
        ]
    );
}

/// A move within a tree is recorded as its sources gone and its targets arrived, each target keeping the mode of the path it came from (the plan carries none).
#[tokio::test]
async fn test_a_move_within_a_tree_is_recorded_with_targets_that_keep_their_sources_modes() {
    let shape = Shape::Move {
        from: "content/bundles/v2/demo".to_string(),
        to: "content/bundles/v2/renamed".to_string(),
        bases: vec![ctxloom_ports::Base {
            path: "content/bundles/v2/demo/skills/s/run.sh".to_string(),
            oid: "s1".to_string(),
        }],
        into: None,
    };
    let (made, result) = make(&shape, &[], None).await;
    result.unwrap();
    let steps = made.vcs.steps.lock().unwrap();
    let left = &steps[0].1.left;
    assert!(left.contains(&ctxloom_ports::Left {
        path: "content/bundles/v2/demo/skills/s/run.sh".to_string(),
        oid: String::new(),
        executable: None,
        like: None,
    }));
    assert!(left.contains(&ctxloom_ports::Left {
        path: "content/bundles/v2/renamed/skills/s/run.sh".to_string(),
        oid: "s1".to_string(),
        executable: None,
        like: Some("content/bundles/v2/demo/skills/s/run.sh".to_string()),
    }));
    assert!(steps[0].1.destination.is_none());
}

/// A move into another tree is recorded in the source as its files gone and, apart, in the destination tree (the directory the move names, taken as it is) as the files arrived, each keeping the mode of its source path.
#[tokio::test]
async fn test_a_move_into_another_tree_is_recorded_in_its_destination_too() {
    let shape = Shape::Move {
        from: "content/bundles/v2/demo".to_string(),
        to: "content/bundles/v2/demo".to_string(),
        bases: vec![ctxloom_ports::Base {
            path: "content/bundles/v2/demo/skills/s/run.sh".to_string(),
            oid: "s1".to_string(),
        }],
        into: Some("/other/.ctxloom".to_string()),
    };
    let (made, result) = make(&shape, &[], None).await;
    result.unwrap();
    let steps = made.vcs.steps.lock().unwrap();
    let step = &steps[0].1;
    assert_eq!(
        step.left,
        vec![ctxloom_ports::Left {
            path: "content/bundles/v2/demo/skills/s/run.sh".to_string(),
            oid: String::new(),
            executable: None,
            like: None,
        }]
    );
    let destination = step.destination.as_ref().expect("a destination");
    assert_eq!(
        destination.tree, "/other/.ctxloom",
        "the tree's own directory, not joined"
    );
    assert_eq!(destination.change.request_id, STEP_REQUEST);
    assert_eq!(
        destination.left,
        vec![ctxloom_ports::Left {
            path: "content/bundles/v2/demo/skills/s/run.sh".to_string(),
            oid: "s1".to_string(),
            executable: None,
            like: Some("content/bundles/v2/demo/skills/s/run.sh".to_string()),
        }]
    );
}

/// A tree with no version control records no revision and asks nothing of one.
#[tokio::test]
async fn test_a_step_with_no_version_control_is_done_with_no_revision() {
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut record = Record::new(true);
    record.events = Some(Arc::clone(&events));
    let tree = project_tree();
    let shape = replace("config.yaml", "a: b\n", false);
    let intended = intent_of(
        &tree.to_string(),
        "config set",
        &shape,
        library_tree::Evidence {
            tree_reads: true,
            plan_rejection: None,
            builtin: false,
            writer: String::new(),
        },
        STEP_REQUEST,
    );
    let steps = intended.steps(STEP_REQUEST);
    let pipeline = Pipeline {
        recording: &record,
        scanner: Arc::new(crate::fakes::Tree::default().file("config.yaml", &oid("a: b\n"))),
        operations: Some(Arc::new(Doing(Arc::clone(&events))) as Arc<dyn Operations>),
        vcs: None,
        dies_at: &|_: &str| {},
        say: &|_: &str| {},
    };
    let made = Made {
        tree: &tree,
        dir: "/work/demo/.ctxloom",
        request_id: STEP_REQUEST,
    };
    pipeline
        .make_step(
            &made,
            pipeline.operations.as_ref().unwrap().as_ref(),
            (0, &steps[0]),
            &shape,
        )
        .await
        .unwrap();
    assert_eq!(*events.lock().unwrap(), ["operate", "send"]);
}
