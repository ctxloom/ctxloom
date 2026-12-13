//! `ctxloom test library-events [--home]` (step 10a, QUESTIONS G; built
//! with `test-support` only): the cwd checkout's library tree stream (or,
//! with `--home`, the home's), read from the ONE store as the daemon
//! recorded it, printed as library_changes.feature's description has it:
//!
//! ```text
//! {"tree": "projects/<p>/checkouts/<c>/library",
//!  "events": [{"type": "TreeObserved", "sequence": n, "baseline": bool,
//!              "head_before": "<oid>", "head_after": "<oid>",
//!              "changes": [{"path", "status", "from_path", "oid"}]}]}
//! ```
//!
//! A change's `from_path` is there for a rename alone, and its `oid` (the
//! content id of the path after it) is absent when it was deleted. A tree no read
//! has named yet (no checkout harp) is `"tree": null` with no event. It
//! reads the record; it never observes, mints or records anything.

use std::sync::Arc;

use angzarr_embedded::v1::{event_page, Cover, EventPage};
use angzarr_embedded::{EventStore, Payload, StreamRef};
use library_tree::{Change, ChangeStatus, LibraryEvent, TreeName, LIBRARY_DOMAIN};
use serde_json::{json, Value};

use crate::store_tests::Harness;
use crate::TestError;

fn read_error(detail: impl ToString) -> TestError {
    TestError::Seed {
        detail: detail.to_string(),
    }
}

/// A change's status as the record prints it.
fn status_word(status: ChangeStatus) -> &'static str {
    match status {
        ChangeStatus::Added => "added",
        ChangeStatus::Modified => "modified",
        ChangeStatus::Deleted => "deleted",
        ChangeStatus::Renamed => "renamed",
        ChangeStatus::TypeChanged => "type-changed",
    }
}

fn change_row(change: &Change) -> Value {
    let mut row = json!({"path": change.path, "status": status_word(change.status)});
    if !change.from_path.is_empty() {
        row["from_path"] = change.from_path.clone().into();
    }
    if !change.to_oid.is_empty() {
        row["oid"] = change.to_oid.clone().into();
    }
    row
}

/// An intent's step as the reader prints it (protos.md §1.4): its kind
/// (the oneof's case) and its paths.
fn step_row(step: &library_tree::Step) -> Value {
    if let Some(replace) = &step.replace {
        return json!({"kind": "replace", "path": replace.path});
    }
    if let Some(create) = &step.create {
        return json!({"kind": "create", "path": create.path});
    }
    if let Some(trash) = &step.trash {
        return json!({"kind": "trash", "path": trash.path});
    }
    if let Some(moved) = &step.r#move {
        return json!({"kind": "move", "path": moved.from, "from": moved.from, "to": moved.to});
    }
    if let Some(purged) = &step.purge {
        let slot = format!("{}/{}", ctxloom_ports::TRASH_DIR, purged.request_id);
        return json!({"kind": "purge", "path": slot});
    }
    json!({"kind": ""})
}

/// Where `--content` gets a change's bytes: the version control's revision
/// the change was made as (D-ids-only: the stream holds ids, and the file is
/// the version control's to give).
pub(crate) trait Showing {
    /// The bytes of `path` as `revision` held them; none when it held none.
    fn show(&self, revision: &str, path: &str) -> Option<Vec<u8>>;
}

/// The `contents` rows for `files` (a path and the content id the record
/// names for it) as `revision` held them, each only where the bytes are the
/// ones the id names: an id the revision cannot vouch for is not printed as
/// that change's content. None where nothing is to print.
fn contents_row(
    show: &dyn Showing,
    revision: &str,
    files: impl Iterator<Item = (String, String)>,
) -> Option<Value> {
    if revision.is_empty() {
        return None;
    }
    let rows: Vec<Value> = files
        .filter(|(_, id)| !id.is_empty())
        .filter_map(|(path, id)| {
            let bytes = show.show(revision, &path)?;
            (library_tree::content_id(&bytes) == id).then(|| {
                json!({
                    "path": path,
                    "content_id": id,
                    "content": String::from_utf8_lossy(&bytes),
                })
            })
        })
        .collect();
    (!rows.is_empty()).then(|| Value::Array(rows))
}

/// One page as the reader prints it: the event's type and its sequence,
/// and what each kind names, by id. With `show`, the bytes of the revision a
/// change was made as, from the version control.
pub(crate) fn event_row(page: &EventPage, show: Option<&dyn Showing>) -> Option<Value> {
    let Some(event_page::Body::Event(any)) = &page.body else {
        return None;
    };
    let kind = any.type_url.rsplit('.').next().unwrap_or_default();
    let mut row = json!({"type": kind, "sequence": page.sequence});
    match LibraryEvent::from_any(any) {
        Ok(LibraryEvent::TreeObserved(observed)) => {
            let (before, after) = observed
                .external
                .map(|external| (external.head_before, external.head_after))
                .unwrap_or_default();
            row["baseline"] = observed.baseline.into();
            row["head_before"] = before.into();
            row["head_after"] = after.into();
            if let Some(intended) = observed.intended {
                row["intended"] = intended.into();
            }
            row["changes"] = observed.changes.iter().map(change_row).collect();
            if let Some(contents) = show.and_then(|show| {
                contents_row(
                    show,
                    row["head_after"].as_str().unwrap_or_default(),
                    observed
                        .changes
                        .iter()
                        .filter(|c| c.status != ChangeStatus::Deleted)
                        .map(|c| (c.path.clone(), c.to_oid.clone())),
                )
            }) {
                row["contents"] = contents;
            }
        }
        Ok(LibraryEvent::ChangeIntended(intended)) => {
            row["request_id"] = intended.intent.request_id.into();
            row["verb"] = intended.intent.verb.into();
            row["steps"] = intended.intent.steps.iter().map(step_row).collect();
            if !intended.intent.foreign.is_empty() {
                row["foreign"] = intended
                    .intent
                    .foreign
                    .iter()
                    .map(|file| json!({"path": file.path}))
                    .collect();
            }
        }
        Ok(LibraryEvent::StepApplied(applied)) => {
            row["request_id"] = applied.request_id.into();
            row["step"] = applied.step.into();
            row["observed"] = applied
                .observed
                .iter()
                .map(|seen| json!({"path": seen.path, "oid": seen.oid}))
                .collect();
            if let Some(contents) = show.and_then(|show| {
                contents_row(
                    show,
                    &applied.commit,
                    applied
                        .observed
                        .iter()
                        .map(|seen| (seen.path.clone(), seen.oid.clone())),
                )
            }) {
                row["contents"] = contents;
            }
            if !applied.commit.is_empty() {
                row["commit"] = applied.commit.into();
            }
        }
        Ok(LibraryEvent::ChangeFailed(failed)) => {
            row["request_id"] = failed.request_id.into();
            row["step"] = failed.step.into();
        }
        Ok(LibraryEvent::IntentSuperseded(superseded)) => {
            row["request_id"] = superseded.request_id.into();
        }
        Ok(LibraryEvent::HomeRepositoryMade(_)) => {}
        Ok(LibraryEvent::TreeInstalled(installed)) => {
            row["request_id"] = installed.request_id.into();
            row["step"] = installed.step.into();
            row["identity"] = installed.identity.into();
            row["sha"] = installed.sha.into();
            row["tree"] = installed.tree.into();
        }
        Ok(LibraryEvent::BundleExported(exported)) => {
            row["request_id"] = exported.request_id.into();
        }
        Ok(LibraryEvent::IntentResumed(resumed)) => {
            row["request_id"] = resumed.request_id.into();
        }
        Err(_) => {}
    }
    Some(row)
}

/// The reader's document for `tree`'s `pages`; `"tree": null` and no
/// event for a tree not named yet.
pub(crate) fn document(tree: Option<&TreeName>, pages: &[EventPage]) -> Value {
    document_of(tree, pages, None)
}

/// [`document`] with the bytes of each change's revision (`--content`).
pub(crate) fn document_showing(
    tree: Option<&TreeName>,
    pages: &[EventPage],
    show: &dyn Showing,
) -> Value {
    document_of(tree, pages, Some(show))
}

fn document_of(tree: Option<&TreeName>, pages: &[EventPage], show: Option<&dyn Showing>) -> Value {
    json!({
        "tree": tree.map(ToString::to_string),
        "events": pages.iter().filter_map(|page| event_row(page, show)).collect::<Vec<_>>(),
    })
}

/// `--content`'s source: the tree's own repository, through the version
/// control port (S1's `LibraryVcs::show`).
struct VcsShowing {
    vcs: worktree_git::GitLibraryVcs,
    tree: String,
}

impl Showing for VcsShowing {
    fn show(&self, revision: &str, path: &str) -> Option<Vec<u8>> {
        use ctxloom_ports::{LibraryVcs, Revision};
        self.vcs
            .show(&self.tree, &Revision::new(revision), path)
            .ok()
            .flatten()
    }
}

impl Harness<'_> {
    /// The tree the reader reads: the home's under `home`, else the cwd's
    /// project checkout's, its project as the daemon names it (asked, never
    /// minted); none where no checkout harp was minted, or the project has
    /// no name yet. A cwd in no project reads the home's.
    fn events_tree(
        &self,
        home: bool,
        version: &str,
    ) -> Result<Option<(TreeName, String)>, TestError> {
        let (_, app) = self.locate();
        let at_home = home || app.source == ctxloom_ports::Source::Home;
        let app_dir = if at_home {
            config_files::home_library(self.home())
        } else {
            app.path
        };
        let Some(checkout) = crate::checkout_harp(self.fs().as_ref(), &app_dir)
            .map_err(|e| read_error(coded_diagnostic::Diagnostic::code(&e)))?
        else {
            return Ok(None);
        };
        let dir = app_dir.display().to_string();
        if at_home {
            return TreeName::home(&checkout)
                .map(|name| Some((name, dir)))
                .map_err(read_error);
        }
        let parent = crate::library_parent_if_named(self, version, crate::Minting::Never)
            .map_err(|failure| read_error(format!("{failure:?}")))?;
        let Some(project) = parent.and_then(|p| sessions::ProjectName::parse(&p).ok()) else {
            return Ok(None);
        };
        crate::checkout_tree(&project, &checkout)
            .map(|name| Some((name, dir)))
            .map_err(|e| read_error(coded_diagnostic::Diagnostic::code(&e)))
    }

    /// The events of the cwd checkout's (or the home's) library stream, as
    /// `ctxloom test library-events` prints them; with `content`, each
    /// change's bytes from the revision it was made as.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support `test library-events` reads the store as the daemon's composition does"
    )]
    pub fn library_events(
        &self,
        home: bool,
        content: bool,
        version: &str,
    ) -> Result<Value, TestError> {
        let located = self.events_tree(home, version)?;
        let tree = located.as_ref().map(|(name, _)| name.clone());
        let Some(name) = tree.as_ref() else {
            return Ok(document(None, &[]));
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(read_error)?;
        runtime.block_on(async {
            let stores = ctxloom_store_sqlite::Stores::new(self.fs(), self.home().to_path_buf());
            let Some(store) = stores.open_existing().await.map_err(read_error)? else {
                return Ok(document(tree.as_ref(), &[]));
            };
            let read = async {
                let cover = Cover {
                    domain: LIBRARY_DOMAIN.to_string(),
                    root: Some(name.root()),
                    edition: None,
                };
                let stream = StreamRef::try_from(&cover).map_err(read_error)?;
                let slice = store.read(stream, 0, None).await.map_err(read_error)?;
                let vcs = VcsShowing {
                    vcs: worktree_git::GitLibraryVcs::new(
                        self.fs(),
                        worktree_git::Git::on(self.fs(), Arc::clone(self.env())),
                    ),
                    tree: located
                        .as_ref()
                        .map(|(_, dir)| dir.clone())
                        .unwrap_or_default(),
                };
                Ok::<_, TestError>(match content {
                    true => document_showing(tree.as_ref(), &slice.pages, &vcs),
                    false => document(tree.as_ref(), &slice.pages),
                })
            };
            let read = read.await;
            let closed = store.close().await.map_err(read_error);
            let read = read?;
            closed?;
            Ok(read)
        })
    }
}

#[cfg(test)]
#[path = "library_events.test.rs"]
mod tests;
