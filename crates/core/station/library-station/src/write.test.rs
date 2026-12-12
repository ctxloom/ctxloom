//! A write served whole, over a recording that holds what it is told and a library the port hands
//! over: a preview that changes nothing is answered without a word to the record, and the retry of a
//! write already done is answered from the record, never planned again.

use std::sync::{Arc, Mutex};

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

// ------------------------------------------------------------ an export

use ctxloom_ports::{Failure, Put, TreeFiles, UserFiles};
use library_application::fakes::{declared, plain, Mem, ENVELOPE};
use library_application::WritePorts;

/// The user files as the real adapter keeps them: a tree is put in NOREPLACE, so a directory already there refuses it.
struct NoReplace(Arc<Mem>);

impl UserFiles for NoReplace {
    fn exists(&self, path: &str) -> Result<bool, Failure> {
        self.0.exists(path)
    }

    fn is_dir(&self, path: &str) -> Result<bool, Failure> {
        self.0.is_dir(path)
    }

    fn read_file(&self, path: &str) -> Result<Vec<u8>, Failure> {
        self.0.read_file(path)
    }

    fn read_tree(&self, dir: &str) -> Result<TreeFiles, Failure> {
        self.0.read_tree(dir)
    }

    fn write_file(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<bool, Failure> {
        self.0.write_file(path, bytes, overwrite)
    }

    fn write_tree(&self, dir: &str, files: &[Put]) -> Result<(), Failure> {
        if self.0.exists(dir)? {
            return Err(Box::new(StationError::Failed {
                detail: format!("{dir} exists"),
            }));
        }
        self.0.write_tree(dir, files)
    }
}

/// The library the export reads, built over user files that persist from one read to the next, and what the record held each time a read began.
struct Exporting<'a> {
    mem: Arc<Mem>,
    record: &'a Record,
    sent_at_read: Mutex<Vec<usize>>,
}

impl LibraryAccess for Exporting<'_> {
    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        read: &mut dyn FnMut(&Library),
    ) -> Result<(), StationError> {
        let sent = self.record.sent.lock().unwrap().len();
        self.sent_at_read.lock().unwrap().push(sent);
        let library = Library::new(self.mem.clone(), self.mem.clone(), Vec::new(), declared())
            .with_write_ports(WritePorts {
                user: Arc::new(NoReplace(Arc::clone(&self.mem))),
                scaffold: self.mem.clone(),
                editor: self.mem.clone(),
            })
            .with_companions(self.mem.clone());
        read(&library);
        Ok(())
    }
}

const EXPORT: &str = "0190a4c2-7d1e-7c3a-9b5f-0123456789ab";

fn project() -> ProjectName {
    ProjectName::parse("projects/amber-quiet-heron").unwrap()
}

/// The export of `demo` to `/out/demo` served over `record` and `exporting`, the project's checkout observed and holding the bundle's manifest.
async fn export(
    record: &Record,
    exporting: &Exporting<'_>,
    (request_id, validate_only): (&str, bool),
) -> Result<crate::Wrote<library_application::BundleExported>, StationError> {
    let manifest = "content/bundles/v2/demo/bundle.yaml";
    let pipeline = Pipeline {
        recording: record,
        scanner: Arc::new(Tree::default().file(manifest, "id")),
        operations: None,
        vcs: None,
        dies_at: &|_: &str| {},
        say: &|_: &str| {},
    };
    let trees = Trees {
        seen: vec![(
            Site::checkout(project(), "/work/demo"),
            crate::Observed {
                tree: TreeName::checkout(project(), "brisk-copper-moth").unwrap(),
                notices: Vec::new(),
            },
        )],
        notices: Vec::new(),
    };
    let site = WriteSite {
        pipeline: &pipeline,
        reading: Reading {
            access: exporting,
            at: "/work/demo",
            env: &[],
        },
        parent: "projects/amber-quiet-heron",
        trees: &trees,
    };
    let flags = plain();
    let ask = WriteAsk {
        request_id,
        etag: "",
        verb: "bundle export",
        validate_only,
        bundle: "demo".to_string(),
        flags: &flags,
    };
    write(
        &site,
        &ask,
        |library, flags, _| library.bundle_export(flags, "demo", "/out/demo"),
        &|error| StationError::failed(error),
    )
    .await
}

fn exporting(record: &Record) -> Exporting<'_> {
    let (_, mem) = Setup {
        bundles: &[("demo", &[ENVELOPE])],
        ..Setup::default()
    }
    .fixture();
    Exporting {
        mem,
        record,
        sent_at_read: Mutex::default(),
    }
}

/// An export is made first and recorded after: the record is sent nothing until the tree is put in, so a kill between them leaves a made export, never a recorded one that was not made.
#[tokio::test]
async fn test_an_export_is_made_then_recorded_on_its_source_tree() {
    let record = Record::new(true);
    let library = exporting(&record);
    let wrote = export(&record, &library, (EXPORT, false)).await.unwrap();
    assert!(wrote.applied);
    assert_eq!(wrote.at, "/out/demo/demo");
    assert_eq!(
        *library.sent_at_read.lock().unwrap(),
        [0, 0],
        "both reads before any word to the record"
    );
    assert_eq!(
        record.sent.lock().unwrap().len(),
        1,
        "the export recorded once"
    );
}

/// A preview of an export puts nothing in and records nothing: the library is read once, to plan.
#[tokio::test]
async fn test_a_preview_of_an_export_makes_and_records_nothing() {
    let record = Record::new(true);
    let library = exporting(&record);
    let wrote = export(&record, &library, (EXPORT, true)).await.unwrap();
    assert!(!wrote.applied);
    assert_eq!(
        library.sent_at_read.lock().unwrap().len(),
        1,
        "planned, not made"
    );
    assert!(record.sent.lock().unwrap().is_empty());
}

/// An export asked under no request id is made but has no key to be recorded under, so the record is sent nothing.
#[tokio::test]
async fn test_an_export_under_no_request_id_is_made_and_not_recorded() {
    let record = Record::new(true);
    let library = exporting(&record);
    let wrote = export(&record, &library, ("", false)).await.unwrap();
    assert!(wrote.applied);
    assert_eq!(
        library.sent_at_read.lock().unwrap().len(),
        2,
        "planned, then made"
    );
    assert!(record.sent.lock().unwrap().is_empty());
}

/// An export killed after its tree was put in and before it was recorded is answered on its retry as the export it made, not failed because the directory is there.
#[tokio::test]
async fn test_an_export_killed_before_it_was_recorded_answers_on_its_retry() {
    let record = Record::new(true);
    let library = exporting(&record);
    // The first run put the tree in and was killed before it recorded: the record knows nothing.
    export(&record, &library, (EXPORT, false)).await.unwrap();
    let forgetful = Record::new(true);
    let retried = export(
        &forgetful,
        &Exporting {
            record: &forgetful,
            ..library
        },
        (EXPORT, false),
    )
    .await
    .expect("the retry answers");
    assert!(retried.applied);
    assert_eq!(retried.at, "/out/demo/demo");
}

/// An export asked again over a destination that holds something other than what it would put there is a real collision: it fails, and nothing is recorded.
#[tokio::test]
async fn test_an_export_over_a_different_tree_still_fails() {
    let record = Record::new(true);
    let library = exporting(&record);
    export(&record, &library, (EXPORT, false)).await.unwrap();
    library
        .mem
        .put_user("/out/demo/demo/extra.md", b"left over", false);
    let other = Record::new(true);
    let after = Exporting {
        mem: Arc::clone(&library.mem),
        record: &other,
        sent_at_read: Mutex::default(),
    };
    assert!(export(&other, &after, (EXPORT, false)).await.is_err());
    assert!(other.sent.lock().unwrap().is_empty());
}
