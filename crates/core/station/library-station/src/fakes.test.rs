//! A library tree's files as the scanner finds them, from a table, counting
//! what it is asked.

use std::collections::BTreeMap;
use std::sync::Mutex;

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::{Answered, Failure, Rejected};
use library_tree::TreeName;

use crate::{ReadError, Recording};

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

/// A record that holds what it is told, and keeps each book it is sent.
pub(crate) struct Record {
    pub(crate) generation: String,
    pub(crate) pending: usize,
    pub(crate) resume_holds: bool,
    /// The intent a retry finds recorded, if any.
    pub(crate) known: Option<library_checkout::Known>,
    pub(crate) sent: Mutex<Vec<CommandBook>>,
    /// What happened, in order, when a test asks the record to say so.
    pub(crate) events: Option<std::sync::Arc<Mutex<Vec<String>>>>,
}

impl Record {
    pub(crate) fn new(resume_holds: bool) -> Record {
        Record {
            generation: "gen-2".to_string(),
            pending: 0,
            resume_holds,
            known: None,
            sent: Mutex::default(),
            events: None,
        }
    }
}

impl Recording for Record {
    async fn send(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        if let Some(events) = &self.events {
            events.lock().unwrap().push("send".to_string());
        }
        self.sent.lock().unwrap().push(book);
        Ok(Answered::default())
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
}
