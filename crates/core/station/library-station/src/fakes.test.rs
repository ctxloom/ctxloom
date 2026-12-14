//! A library tree's files as the scanner finds them, from a table, counting
//! what it is asked.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::{Answered, Failure, Rejected};
use library_tree::TreeName;

use crate::Recording;

/// The files on disk, by content id, and every call asked so far.
#[derive(Default)]
pub(crate) struct Tree {
    pub(crate) files: BTreeMap<String, String>,
    pub(crate) asked: Mutex<Vec<String>>,
}

impl Tree {
    /// The file `path` on disk, its id `oid`.
    pub(crate) fn file(mut self, path: &str, oid: &str) -> Tree {
        self.files.insert(path.to_string(), oid.to_string());
        self
    }
}

/// The scanner over the table (step 10c U13 rework): every file on disk,
/// by its id.
impl ctxloom_ports::LibraryScanner for Tree {
    fn scan(&self, _: &str) -> Result<BTreeMap<String, String>, ctxloom_ports::Failure> {
        self.asked.lock().unwrap().push("scan".to_string());
        Ok(self.files.clone())
    }

    fn content_ids(
        &self,
        _: &str,
        paths: &[&str],
    ) -> Result<BTreeMap<String, String>, ctxloom_ports::Failure> {
        Ok(paths
            .iter()
            .filter_map(|path| Some((path.to_string(), self.files.get(*path)?.clone())))
            .collect())
    }
}

/// A tree lock that says when it is taken and let go, and, for each point a
/// write reaches, whether it was held then.
#[derive(Default)]
pub(crate) struct Lock {
    trace: Arc<Mutex<Vec<String>>>,
    held: Arc<AtomicUsize>,
}

/// A taken lock: let go when it drops.
struct Taken(Arc<Mutex<Vec<String>>>, Arc<AtomicUsize>);

impl Drop for Taken {
    fn drop(&mut self) {
        self.1.fetch_sub(1, Ordering::SeqCst);
        self.0.lock().unwrap().push("release".to_string());
    }
}

impl Lock {
    /// The lock taken, as `Operations::hold` answers it.
    pub(crate) fn hold(&self) -> ctxloom_ports::WriteHold {
        self.held.fetch_add(1, Ordering::SeqCst);
        self.trace.lock().unwrap().push("hold".to_string());
        ctxloom_ports::WriteHold::over(Taken(Arc::clone(&self.trace), Arc::clone(&self.held)))
    }

    /// `point` reached, with how many holds were up.
    pub(crate) fn reached(&self, point: &str) {
        let held = self.held.load(Ordering::SeqCst);
        self.trace.lock().unwrap().push(format!("{point}@{held}"));
    }

    /// The write took the tree once, before anything else, made and recorded
    /// everything with it held, and let it go last.
    pub(crate) fn assert_held_throughout(&self) {
        let trace = self.trace.lock().unwrap().clone();
        assert_eq!(trace.first().map(String::as_str), Some("hold"), "{trace:?}");
        assert_eq!(
            trace.last().map(String::as_str),
            Some("release"),
            "{trace:?}"
        );
        assert_eq!(
            trace.iter().filter(|line| *line == "hold").count(),
            1,
            "{trace:?}"
        );
        let between = &trace[1..trace.len() - 1];
        assert!(!between.is_empty(), "the write reached points: {trace:?}");
        assert!(between.iter().all(|line| line.ends_with("@1")), "{trace:?}");
    }
}

/// A record that holds what it is told, and keeps each book it is sent.
pub(crate) struct Record {
    /// The intent a retry finds recorded, if any.
    pub(crate) known: Option<library_checkout::Known>,
    pub(crate) sent: Mutex<Vec<run_ports::Book>>,
    /// What happened, in order, when a test asks the record to say so.
    pub(crate) events: Option<std::sync::Arc<Mutex<Vec<String>>>>,
}

impl Record {
    pub(crate) fn new() -> Record {
        Record {
            known: None,
            sent: Mutex::default(),
            events: None,
        }
    }
}

impl Recording for Record {
    async fn send(&self, book: run_ports::Book) -> Result<Answered, Failure<Rejected>> {
        if let Some(events) = &self.events {
            events.lock().unwrap().push("send".to_string());
        }
        self.sent.lock().unwrap().push(book);
        Ok(Answered::Accepted {
            events: None,
            delivery: angzarr_embedded::v1::DeliveryOutcome::Applied,
        })
    }

    fn known(&self, _: &str) -> Option<library_checkout::Known> {
        self.known.clone()
    }

    fn held(&self, _: &TreeName) -> library_tree::Library {
        library_tree::Library::default()
    }

    fn exported(&self, _: &str) -> Option<library_tree::BundleExported> {
        None
    }
}
