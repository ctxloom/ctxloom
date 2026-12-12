//! The write pipeline's pure parts: where a write lands among the trees
//! observed, its command id, what an operation that made nothing is, and
//! where a trashed path is kept.

use coded_diagnostic::Diagnostic;
use library_tree::TreeName;
use sessions::ProjectName;

use crate::writes::{Lands, Scope};
use crate::{Observed, Site, StationError};

use super::{landing_of, request_bytes, step_path, Pipeline};
use crate::Recording;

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

use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::{Answered, Failure, Rejected};
use ctxloom_ports::{LibraryVcs, Operations};

use crate::writes::Intended;
use crate::ReadError;

/// A record that holds what it is told, and keeps each book it is sent.
struct Record {
    generation: String,
    pending: usize,
    resume_holds: bool,
    sent: Mutex<Vec<CommandBook>>,
}

impl Record {
    fn new(resume_holds: bool) -> Record {
        Record {
            generation: "gen-2".to_string(),
            pending: 0,
            resume_holds,
            sent: Mutex::default(),
        }
    }
}

impl Recording for Record {
    async fn send(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        self.sent.lock().unwrap().push(book);
        Ok(Answered::default())
    }

    fn known(&self, _: &str) -> Option<library_checkout::Known> {
        None
    }

    fn held(&self, _: &TreeName) -> library_tree::Library {
        library_tree::Library::default()
    }

    fn abandoned(&self, _: &TreeName, _: &str) -> bool {
        false
    }

    async fn abandon(&self, _: &TreeName, _: &str, _: &str) -> Result<bool, ReadError> {
        Ok(true)
    }

    async fn resume(&self, _: &TreeName, _: &str) -> Result<bool, ReadError> {
        Ok(self.resume_holds)
    }

    fn generation(&self) -> &str {
        &self.generation
    }

    fn pending(&self, _: &TreeName) -> usize {
        self.pending
    }

    fn vcs(&self) -> Option<&Arc<dyn LibraryVcs>> {
        None
    }

    fn operations(&self) -> Option<&Arc<dyn Operations>> {
        None
    }
}

fn pipeline(record: &Record) -> Pipeline<'_, Record> {
    Pipeline {
        recording: record,
        scanner: Arc::new(crate::fakes::Tree::default()),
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
