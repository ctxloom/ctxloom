//! The bundles that the project has pulled, read and never fetched. Today's ctxloom pulls them (`ctxloom deps pull`) into
//! `<app dir>/cache/bundles/<host and path>/<bundle>/<commit>/`, at the commits `lock.yaml` names; the library reads them through
//! `deps_ports::RemoteLibrary`, which `deps_application::Deps` implements over the files of `deps-files`. `Deps` also holds the ports
//! that fetch; here it is handed one that refuses by name, so that nothing in `next/` speaks to a network, pins or writes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use coded_diagnostic::Report;
use content_fs::ContentFs;
use deps_application::Deps;
use deps_files::ProjectFiles;
use deps_ports::{RemoteLibrary, Remotes, RepoTree, Repository, Why};
use file_system::Fs;

use crate::error::NextError;

/// The remotes of a program that only reads what was pulled: every call that would go to the network or write is refused by its name.
struct NoRemotes;

fn refused<T>(what: &str) -> Result<T, Why> {
    Err(Report::of(&NextError::RemoteRefused {
        what: what.to_owned(),
    }))
}

impl Remotes for NoRemotes {
    fn local_repository(&self, _: &str) -> Result<String, Why> {
        refused("local_repository")
    }
    fn ensure(&self, _: &Repository) -> Result<(), Why> {
        refused("ensure")
    }
    fn refresh(&self, _: &Repository) -> Result<(), Why> {
        refused("refresh")
    }
    fn tags(&self, _: &Repository) -> Result<Vec<String>, Why> {
        refused("tags")
    }
    fn resolve_ref(&self, _: &Repository, _: &str) -> Result<String, Why> {
        refused("resolve_ref")
    }
    fn resolve_tag(&self, _: &Repository, _: &str) -> Result<String, Why> {
        refused("resolve_tag")
    }
    fn default_branch(&self, _: &Repository) -> Result<String, Why> {
        refused("default_branch")
    }
    fn read_bundle(&self, _: &Repository, _: &str, _: &str) -> Result<Option<RepoTree>, Why> {
        refused("read_bundle")
    }
    fn bundle_tree(&self, _: &Repository, _: &str, _: &str) -> Result<String, Why> {
        refused("bundle_tree")
    }
    fn list_bundles(&self, _: &Repository) -> Result<Vec<String>, Why> {
        refused("list_bundles")
    }
    fn has_bundle(&self, _: &Repository, _: &str) -> Result<bool, Why> {
        refused("has_bundle")
    }
    fn publish(
        &self,
        _: &Repository,
        _: &BTreeMap<String, Vec<u8>>,
        _: &BTreeSet<String>,
        _: &str,
    ) -> Result<String, Why> {
        refused("publish")
    }
}

/// What the library reads of the remotes for the project whose library is `app` (its `.ctxloom`): the lock, the registry and the trees
/// installed, as files; and nothing else.
pub(crate) fn pulled(fs: &Arc<dyn Fs>, app: &Path) -> Rc<dyn RemoteLibrary> {
    Rc::new(Deps::new(
        Arc::new(NoRemotes),
        Arc::new(ProjectFiles::new(Arc::clone(fs), app.to_path_buf())),
        Arc::new(ContentFs::new(Arc::clone(fs), app)),
    ))
}

#[cfg(test)]
#[path = "pulled.test.rs"]
mod tests;
