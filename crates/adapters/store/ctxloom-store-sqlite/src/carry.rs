//! The carry of a store across a generation: a store the previous generation of ctxloom wrote
//! (the build that wrote it exported it, `ctxloom store export`) is rewritten and imported into a
//! fresh store of this build's, and the old store is kept beside it, never deleted.
//!
//! The adapter judges a store ([`crate::judge`]) and does the file work; what the rewrite does to
//! a record is the caller's, handed in as a [`Rewrite`] (the daemon composes `store-carry`'s,
//! which this driven adapter may not depend on).

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use crate::{CarryError, Stores};

/// What a rewrite refuses a record with: its coded error's code and its words.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RewriteRefused {
    pub code: String,
    pub text: String,
}

/// One record of an export in, one out: how an old store's records become what this build reads.
pub type Rewrite = Arc<dyn Fn(&Value) -> Result<Value, RewriteRefused> + Send + Sync>;

/// How a backup is stamped: the text after `ctxloom.db.pre-<level>-`.
pub type Stamp = Arc<dyn Fn() -> String + Send + Sync>;

/// What a carry did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Carried {
    /// The old store, kept: `ctxloom.db.pre-<level>-<stamp>` beside the new one.
    pub kept: PathBuf,
    /// The pages the new store holds.
    pub pages: u64,
    /// Records an older version of the export format holds that this one cannot (dead letters of
    /// kinds the spec dropped), by their lines in the export: left in the kept store.
    pub left_out: Vec<u64>,
}

impl Stores {
    /// The same, an old store carried by `rewrite` when one is opened.
    pub fn with_carry(self, rewrite: Rewrite) -> Stores {
        Stores {
            carry: Some(rewrite),
            ..self
        }
    }

    /// The same, a kept store stamped as `stamp` says (the time, by default).
    pub fn with_stamp(self, stamp: Stamp) -> Stores {
        Stores {
            stamp: Some(stamp),
            ..self
        }
    }

    /// Where the previous generation's export is found: `<home>/ctxloom.db.export.jsonl`, the
    /// name `ctxloom store export` writes.
    pub fn export_path_for_carry(&self) -> PathBuf {
        self.export_path()
    }

    /// Carry the store if it is of the previous generation: `None` for a store that is current or
    /// absent. Needs the export beside the store; refused, the store untouched, without it.
    pub async fn carry(&self) -> Result<Option<Carried>, CarryError> {
        todo!("the carry: judge, rewrite, check, import, verify, swap")
    }
}

#[cfg(test)]
#[path = "carry.test.rs"]
mod tests;
