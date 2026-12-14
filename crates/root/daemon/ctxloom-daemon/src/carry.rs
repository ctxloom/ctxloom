//! The daemon's store carry: the one place the store adapter's carry is composed with
//! `store-carry`'s rewrite. The adapter is a driven adapter and may not depend on the
//! application crate; the daemon, the store's one writer, may, so it hands the adapter the real
//! rewrite when it makes the store. A store of the previous generation is then carried the
//! first time it is opened.

use std::path::PathBuf;
use std::sync::Arc;

use coded_diagnostic::Diagnostic as _;
use ctxloom_store_sqlite::{Rewrite, RewriteRefused, Stores};
use file_system::Fs;

/// `store_carry::retype` as the adapter takes a rewrite.
pub(crate) fn rewrite() -> Rewrite {
    Arc::new(|record| {
        store_carry::retype(record).map_err(|error| RewriteRefused {
            code: error.code().to_string(),
            text: error.to_string(),
        })
    })
}

/// The store under `home`, on `fs`, an old one carried when it is opened.
pub(crate) fn stores(fs: Arc<dyn Fs>, home: impl Into<PathBuf>) -> Stores {
    Stores::new(fs, home.into()).with_carry(rewrite())
}

#[cfg(test)]
#[path = "carry.test.rs"]
mod tests;
