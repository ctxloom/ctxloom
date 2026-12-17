//! A projection kept in memory, for the tests of a projector: the same
//! contract as a file's (atomic commits, queries over index columns, marks
//! moved with the rows), and a switch to make commits fail.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::{
    Adopted, Cell, Commit, Doc, Op, Projection, ProjectionError, Query, Shape, Snapshot, StreamMark,
};

#[derive(Default)]
struct Held {
    docs: BTreeMap<(&'static str, String), Doc>,
    marks: Vec<StreamMark>,
    /// The identity of the event store the rows were folded from, once stamped.
    identity: Option<Vec<u8>>,
}

/// A [`Projection`] with no file.
pub struct MemoryProjection {
    shape: Shape,
    held: Mutex<Held>,
    failing: AtomicBool,
}

impl MemoryProjection {
    pub fn new(shape: Shape) -> MemoryProjection {
        MemoryProjection {
            shape,
            held: Mutex::new(Held::default()),
            failing: AtomicBool::new(false),
        }
    }

    /// Make every commit fail (`true`) or succeed again (`false`): a disk
    /// that is full.
    pub fn fail_commits(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn undeclared(&self, collection: &str, column: &str) -> ProjectionError {
        ProjectionError::Undeclared {
            projection: "memory".to_string(),
            collection: collection.to_string(),
            column: column.to_string(),
        }
    }

    fn column_of(&self, collection: &str, column: &str) -> Result<usize, ProjectionError> {
        let declared = self
            .shape
            .collection(collection)
            .ok_or_else(|| self.undeclared(collection, ""))?;
        declared
            .index
            .iter()
            .position(|def| def.name == column)
            .ok_or_else(|| self.undeclared(collection, column))
    }
}

impl Projection for MemoryProjection {
    fn load(&self) -> Result<Snapshot, ProjectionError> {
        let held = self.held();
        Ok(Snapshot {
            docs: held.docs.values().cloned().collect(),
            marks: held.marks.clone(),
        })
    }

    fn marks(&self) -> Result<Vec<StreamMark>, ProjectionError> {
        Ok(self.held().marks.clone())
    }

    fn commit(&self, commit: Commit) -> Result<(), ProjectionError> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(ProjectionError::Unavailable {
                projection: "memory".to_string(),
                ext_err_txt: "commits are failing".to_string(),
            });
        }
        // Checked whole before any change, as one transaction is.
        for op in &commit.ops {
            match op {
                Op::Put(doc) => {
                    let declared = self
                        .shape
                        .collection(doc.collection)
                        .ok_or_else(|| self.undeclared(doc.collection, ""))?;
                    let fits = doc.index.len() == declared.index.len()
                        && doc
                            .index
                            .iter()
                            .zip(declared.index)
                            .all(|(cell, def)| cell.kind() == def.kind);
                    if !fits {
                        return Err(ProjectionError::Malformed {
                            projection: "memory".to_string(),
                            collection: doc.collection.to_string(),
                            ext_err_txt: "index cells do not fit the collection".to_string(),
                        });
                    }
                }
                Op::Delete { collection, .. } => {
                    self.shape
                        .collection(collection)
                        .ok_or_else(|| self.undeclared(collection, ""))?;
                }
                Op::DeleteWhere {
                    collection, column, ..
                } => {
                    self.column_of(collection, column)?;
                }
                Op::Unmark { .. } => {}
            }
        }
        let mut held = self.held();
        for op in commit.ops {
            match op {
                Op::Put(doc) => {
                    held.docs.insert((doc.collection, doc.key.clone()), doc);
                }
                Op::Delete { collection, key } => {
                    held.docs.remove(&(collection, key));
                }
                Op::DeleteWhere {
                    collection,
                    column,
                    equals,
                } => {
                    let at = self.column_of(collection, column)?;
                    held.docs
                        .retain(|(name, _), doc| *name != collection || doc.index[at] != equals);
                }
                Op::Unmark {
                    domain,
                    root,
                    edition,
                } => {
                    held.marks.retain(|kept| {
                        (&kept.domain, &kept.root, &kept.edition) != (&domain, &root, &edition)
                    });
                }
            }
        }
        if let Some(mark) = commit.mark {
            held.marks.retain(|kept| {
                (&kept.domain, &kept.root, &kept.edition)
                    != (&mark.domain, &mark.root, &mark.edition)
            });
            held.marks.push(mark);
        }
        Ok(())
    }

    fn query(&self, query: &Query) -> Result<Vec<Doc>, ProjectionError> {
        let mut wanted = Vec::new();
        for (column, cell) in &query.equals {
            wanted.push((self.column_of(query.collection, column)?, cell.clone()));
        }
        let after = match &query.after {
            Some((column, value)) => Some((self.column_of(query.collection, column)?, *value)),
            None => None,
        };
        let order = match query.order {
            Some(column) => Some(self.column_of(query.collection, column)?),
            None => None,
        };
        let held = self.held();
        let mut found: Vec<Doc> = held
            .docs
            .iter()
            .filter(|((name, _), _)| *name == query.collection)
            .map(|(_, doc)| doc)
            .filter(|doc| wanted.iter().all(|(at, cell)| doc.index[*at] == *cell))
            .filter(|doc| {
                after.is_none_or(
                    |(at, past)| matches!(doc.index[at], Cell::Integer(value) if value > past),
                )
            })
            .cloned()
            .collect();
        if let Some(at) = order {
            found.sort_by(|a, b| {
                let key = |doc: &Doc| match &doc.index[at] {
                    Cell::Integer(n) => (Some(*n), None),
                    Cell::Text(t) => (None, Some(t.clone())),
                };
                key(a).cmp(&key(b)).then_with(|| a.key.cmp(&b.key))
            });
        }
        Ok(found)
    }

    fn adopt(&self, store: &[u8]) -> Result<Adopted, ProjectionError> {
        let mut held = self.held();
        let ours = held.identity.as_deref() == Some(store);
        let empty = held.marks.is_empty() && held.docs.is_empty();
        held.identity = Some(store.to_vec());
        if ours || empty {
            return Ok(Adopted::Kept);
        }
        held.docs.clear();
        held.marks.clear();
        Ok(Adopted::Cleared)
    }

    fn clear(&self) -> Result<(), ProjectionError> {
        let mut held = self.held();
        held.docs.clear();
        held.marks.clear();
        Ok(())
    }

    fn was_cleared(&self) -> bool {
        false
    }
}
