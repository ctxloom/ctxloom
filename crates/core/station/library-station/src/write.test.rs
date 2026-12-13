//! A write served whole, over a recording that holds what it is told and a library the port hands
//! over: a preview that changes nothing is answered without a word to the record, and the retry of a
//! write already done is answered from the record, never planned again.

use std::sync::Arc;

use library_application::fakes::Setup;
use library_application::{Library, Outcome};
use library_checkout::{End, Known};
use library_tree::{Intent, TreeName};
use sessions::ProjectName;

use super::{write, WriteAsk, WriteSite};
use crate::fakes::{Record, Tree};
use crate::{LibraryAccess, Pipeline, Reading, Site, StationError, Trees};

/// A port that hands over a library with nothing in it.
struct Opens;

impl LibraryAccess for Opens {
    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        read: &mut dyn FnMut(&Library),
    ) -> Result<(), StationError> {
        read(&Setup::default().library());
        Ok(())
    }
}

fn ask<'a>(request_id: &'a str, flags: &'a ()) -> WriteAsk<'a, ()> {
    WriteAsk {
        request_id,
        etag: "",
        verb: "config set",
        validate_only: true,
        bundle: String::new(),
        flags,
    }
}

fn nothing_planned(_: &Library, _: &(), _: bool) -> Outcome<u8> {
    Outcome {
        result: Ok(7),
        notices: Vec::new(),
    }
}

fn unexpected(_: &library_application::AppError) -> StationError {
    unreachable!("the use case does not fail")
}

fn trees() -> Trees {
    Trees {
        seen: Vec::new(),
        notices: Vec::new(),
    }
}

/// A preview whose plan writes nothing is answered with the plan's answer, applied nothing, and sends the record nothing.
#[tokio::test]
async fn test_a_preview_that_writes_nothing_is_answered_and_sends_nothing() {
    let record = Record::new(true);
    let pipeline = Pipeline {
        recording: &record,
        scanner: Arc::new(Tree::default()),
        operations: None,
        vcs: None,
        dies_at: &|_: &str| {},
        say: &|_: &str| {},
    };
    let (access, trees, flags) = (Opens, trees(), ());
    let site = WriteSite {
        pipeline: &pipeline,
        reading: Reading {
            access: &access,
            at: "/work/demo",
            env: &[],
        },
        parent: "projects/p",
        trees: &trees,
    };
    let wrote = write(&site, &ask("", &flags), nothing_planned, &unexpected)
        .await
        .unwrap();
    assert_eq!(wrote.answer, Some(7));
    assert!(!wrote.applied);
    assert_eq!(wrote.parent, "projects/p");
    assert!(record.sent.lock().unwrap().is_empty());
}

/// The retry of a write already done is answered from the record as applied, with no answer of its own, and the plan never runs.
#[tokio::test]
async fn test_the_retry_of_a_write_done_is_answered_from_the_record_and_never_planned() {
    let project = ProjectName::parse("projects/amber-quiet-heron").unwrap();
    let tree = TreeName::checkout(project.clone(), "brisk-copper-moth").unwrap();
    let mut record = Record::new(true);
    record.known = Some(Known {
        root: tree.root().value.to_vec(),
        intent: Intent {
            request_id: "r-1".to_string(),
            ..Intent::default()
        },
        end: End::Done,
    });
    let pipeline = Pipeline {
        recording: &record,
        scanner: Arc::new(Tree::default()),
        operations: None,
        vcs: None,
        dies_at: &|_: &str| {},
        say: &|_: &str| {},
    };
    let access = Opens;
    let trees = Trees {
        seen: vec![(
            Site::checkout(project, "/work/demo"),
            crate::Observed {
                tree,
                notices: Vec::new(),
            },
        )],
        notices: Vec::new(),
    };
    let flags = ();
    let site = WriteSite {
        pipeline: &pipeline,
        reading: Reading {
            access: &access,
            at: "/work/demo",
            env: &[],
        },
        parent: "projects/p",
        trees: &trees,
    };
    let planned = std::cell::Cell::new(false);
    let plan = |_: &Library, _: &(), _: bool| {
        planned.set(true);
        nothing_planned(&Setup::default().library(), &(), true)
    };
    let wrote = write(&site, &ask("r-1", &flags), plan, &unexpected)
        .await
        .unwrap();
    assert!(wrote.applied);
    assert!(wrote.answer.is_none());
    assert!(!planned.get());
}
