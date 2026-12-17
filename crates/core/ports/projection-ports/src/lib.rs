//! A projector's own database, as the core sees it (the projector-databases
//! design): documents in collections the projector declares, each under a text
//! key with a few typed index columns a query filters and orders on, and, with
//! the documents, the mark of each stream the projector has folded, moved in
//! the SAME commit. The core names no SQL and does no I/O: an adapter (a SQLite
//! file per projector) implements [`Projection`].
//!
//! A projection is DERIVED data (the stored-data ruling): when its [`Shape`]
//! changes, the adapter clears it and the projector refolds from the event
//! store; nothing is upcast.
//!
//! The marks are the position (a projector's database holds its view and its
//! marks in one transaction), so a crash leaves either both or neither of a
//! commit, and a restart resumes from what the rows say.

mod error;
#[cfg(any(test, feature = "test-support"))]
mod memory;
mod shape;

#[cfg(any(test, feature = "test-support"))]
pub use memory::MemoryProjection;

pub use error::ProjectionError;
pub use shape::{Cell, Collection, ColumnKind, IndexColumn, Shape, StateType};

/// One document: a body (the projector's own encoding) under a key, with its
/// index cells, in the order its collection declares its index columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    pub collection: &'static str,
    pub key: String,
    pub index: Vec<Cell>,
    pub body: Vec<u8>,
}

/// One change to the documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// The document, replacing any of its key.
    Put(Doc),
    /// The document of `key`, if any.
    Delete {
        collection: &'static str,
        key: String,
    },
    /// Every document of the collection whose index column `column` is
    /// `equals`: a stream's documents, forgotten at its tombstone.
    DeleteWhere {
        collection: &'static str,
        column: &'static str,
        equals: Cell,
    },
}

/// Where the projector is on one stream: the next sequence it is owed, and the
/// newest instant it folded there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamMark {
    pub domain: String,
    pub root: Vec<u8>,
    pub edition: Option<String>,
    pub next: u64,
    /// `recorded_at` as (seconds, nanos).
    pub at: Option<(i64, i32)>,
}

/// What one fold changed: the documents, and where the projector now is on
/// the stream it folded. Committed whole or not at all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    pub ops: Vec<Op>,
    pub mark: Option<StreamMark>,
}

/// Documents wanted: those of `collection` whose index columns equal each of
/// `equals` and, when `after` is given, whose integer column is past its value,
/// ordered by `order` (then by key), oldest key first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub collection: &'static str,
    pub equals: Vec<(&'static str, Cell)>,
    pub after: Option<(&'static str, i64)>,
    pub order: Option<&'static str>,
}

impl Query {
    /// Every document of `collection`.
    pub fn all(collection: &'static str) -> Query {
        Query {
            collection,
            equals: Vec::new(),
            after: None,
            order: None,
        }
    }

    /// Narrowed to documents whose `column` equals `value`.
    pub fn whose(mut self, column: &'static str, value: Cell) -> Query {
        self.equals.push((column, value));
        self
    }

    /// Narrowed to documents whose integer `column` is past `value`.
    pub fn past(mut self, column: &'static str, value: i64) -> Query {
        self.after = Some((column, value));
        self
    }

    /// Ordered by `column`.
    pub fn ordered_by(mut self, column: &'static str) -> Query {
        self.order = Some(column);
        self
    }
}

/// Everything a projection holds: each collection's documents and every stream
/// mark.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub docs: Vec<Doc>,
    pub marks: Vec<StreamMark>,
}

/// A projector's database. Calls block: the caller is on the blocking side (a
/// fold runs there), and an adapter serialises them on its one writer.
pub trait Projection: Send + Sync {
    /// Every document and mark: what a start restores the model from.
    fn load(&self) -> Result<Snapshot, ProjectionError>;

    /// Every stream mark alone: where a catch-up resumes, read without the
    /// documents.
    fn marks(&self) -> Result<Vec<StreamMark>, ProjectionError>;

    /// Apply `commit`: its documents and its mark, atomically.
    fn commit(&self, commit: Commit) -> Result<(), ProjectionError>;

    /// The documents `query` asks for.
    fn query(&self, query: &Query) -> Result<Vec<Doc>, ProjectionError>;

    /// Whether opening cleared the projection because its shape changed (or it
    /// could not be read): the projector refolds from the event store.
    fn was_cleared(&self) -> bool;
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(ProjectionError::Unavailable {
            projection: "run-feed".to_string(),
            ext_err_txt: "disk full".to_string(),
        }),
        Box::new(ProjectionError::Undeclared {
            projection: "run-feed".to_string(),
            collection: "owed".to_string(),
            column: "sequence".to_string(),
        }),
        Box::new(ProjectionError::Malformed {
            projection: "run-feed".to_string(),
            collection: "owed".to_string(),
            ext_err_txt: "2 index cells for 1 column".to_string(),
        }),
        Box::new(ProjectionError::Corrupt {
            projection: "run-feed".to_string(),
            ext_err_txt: "a negative sequence".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
