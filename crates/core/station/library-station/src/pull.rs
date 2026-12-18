//! A pull's or an upgrade's sequence made: a create step per tree installed
//! into the cache, the lock's replacement, each tree no longer kept into the
//! trash and the purge of the sequence's own slot, then the other tools'
//! files it refreshes. The caller plans it (what to install, what to take
//! away, what the lock says) and hands the station these steps as
//! [`PullPlan`]; the station makes them through its own pipeline and never
//! sees how they were planned.

use ctxloom_ports::{Base, Put};
use library_tree::{
    CreateDirectory, DirtyPath, Evidence, ForeignFile, RecordStepDone, ReplaceFile, RunSequence,
    Step,
};

use crate::foreign::{files_of, ForeignPut};
use crate::pipeline::{Landing, Made};
use crate::recording::Recording;
use crate::writes::{step_book, Intended, Shape};
use crate::{Pipeline, Site, StationError};

const LOCK: &str = "lock.yaml";

/// A tree a pull installs: its directory below the tree's `.ctxloom`
/// (`cache/bundles/<segments>/<bundle>/<sha>`), its files, and what its
/// install's `RecordStepDone` says (its directory at its tree id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepsTree {
    pub path: String,
    pub files: Vec<Put>,
    /// The version-less canonical reference it is the tree of.
    pub identity: String,
    pub sha: String,
    /// git's own id of the tree at `sha`, as remote-git reports it.
    pub tree: String,
}

/// What a pull makes, as the caller planned it.
#[derive(Clone, Debug, PartialEq)]
pub struct PullPlan {
    /// `lock.yaml` as it would be left; none where it is unchanged.
    pub lock: Option<Vec<u8>>,
    /// The content id of `lock.yaml` as the plan read it (empty: no file).
    pub lock_base: String,
    /// Each tree installed, in order.
    pub installs: Vec<DepsTree>,
    /// Each installed tree taken away, below the tree's `.ctxloom`, with
    /// every file it held when the plan recorded it taken away.
    pub removed: Vec<(String, Vec<Base>)>,
    /// The engine files a consented refresh writes.
    pub foreign: Vec<ForeignPut>,
}

/// The kill point after a pull's create step `at` (zero-based) of
/// `creates` is recorded done: the first is `tree-installed`, the last
/// `trees-installed` too (atomic_writes.feature's kill points).
pub fn tree_points(at: usize, creates: usize) -> Vec<&'static str> {
    let mut points = Vec::new();
    if at == 0 {
        points.push("tree-installed");
    }
    if at + 1 == creates {
        points.push("trees-installed");
    }
    points
}

/// A pull's library steps: its trees, its lock's new id and the id of the
/// lock it was planned on, and each tree it takes away with the files it
/// was planned on.
pub type PullParts<'a> = (
    &'a [DepsTree],
    Option<(String, String)>,
    &'a [(String, Vec<DirtyPath>)],
);

/// A pull's or an upgrade's sequence on `tree` under `verb`: a create
/// step per tree installed (no entries: the cache is presence and
/// identity, never content), then `lock` (`lock.yaml`'s new id, the id it
/// was planned on), then each removed tree into the trash and the
/// purge of the sequence's own slot, then each foreign file (its step
/// path and its new id, listed in the intent).
pub fn pull_sequence(
    tree: &library_tree::TreeName,
    verb: &str,
    (installs, lock, removed): PullParts<'_>,
    foreign: &[(String, String)],
    evidence: &Evidence,
) -> RunSequence {
    let name = tree.to_string();
    let step = || Step {
        replace: None,
        create: None,
        trash: None,
        r#move: None,
        purge: None,
    };
    let mut steps: Vec<Step> = installs
        .iter()
        .map(|install| Step {
            create: Some(CreateDirectory {
                name: name.clone(),
                verb: verb.to_string(),
                path: install.path.clone(),
                entries: Vec::new(),
                evidence: evidence.clone(),
            }),
            ..step()
        })
        .collect();
    if let Some((new_oid, base_oid)) = lock {
        steps.push(Step {
            replace: Some(ReplaceFile {
                foreign: false,
                name: name.clone(),
                verb: verb.to_string(),
                path: LOCK.to_string(),
                base_oid,
                new_oid,
                evidence: evidence.clone(),
            }),
            ..step()
        });
    }
    for (path, bases) in removed {
        steps.push(Step {
            trash: Some(library_tree::TrashPath {
                name: name.clone(),
                verb: verb.to_string(),
                path: path.clone(),
                bases: bases.clone(),
                evidence: evidence.clone(),
                keep: false,
            }),
            ..step()
        });
    }
    if !removed.is_empty() {
        steps.push(Step {
            purge: Some(library_tree::PurgeSlot {
                request_id: String::new(),
            }),
            ..step()
        });
    }
    for (path, new_oid) in foreign {
        steps.push(Step {
            replace: Some(ReplaceFile {
                foreign: true,
                name: name.clone(),
                verb: verb.to_string(),
                path: path.clone(),
                base_oid: String::new(),
                new_oid: new_oid.clone(),
                evidence: evidence.clone(),
            }),
            ..step()
        });
    }
    RunSequence {
        name,
        verb: verb.to_string(),
        steps,
        foreign: foreign
            .iter()
            .map(|(path, new_oid)| ForeignFile {
                path: path.clone(),
                new_oid: new_oid.clone(),
            })
            .collect(),
        evidence: evidence.clone(),
    }
}

/// The evidence a pull is decided on: the tree read (the library is
/// git-free, owner 2026-11-18, so no git evidence).
fn evidence() -> Evidence {
    Evidence {
        tree_reads: true,
        plan_rejection: None,
        builtin: false,
    }
}

impl<R: Recording> Pipeline<'_, R> {
    /// A pull's or an upgrade's plan made as its sequence (intended under
    /// `request_id` unless `pending` holds its recorded steps already), each
    /// step from the first not done.
    pub async fn write_pull(
        &self,
        landing: &Landing<'_>,
        (verb, request_id): (&str, &str),
        plan: &PullPlan,
        pending: Option<(u32, Vec<Step>)>,
    ) -> Result<(), StationError> {
        let operations = self
            .operations
            .as_ref()
            .ok_or_else(|| StationError::Failed {
                detail: "this daemon makes no library write".to_string(),
            })?;
        let tree = &landing.observed.tree;
        let dir = landing.site.tree();
        let root = match landing.site {
            Site::Checkout { root, .. } => root.clone(),
            Site::Home { .. } => String::new(),
        };
        let foreign = files_of(&root, &plan.foreign);
        let id = sessions::request_id(request_id).map_err(StationError::RequestIdInvalid)?;
        let request_id = id.to_string();
        let _held = self.hold(dir)?;
        let (start, steps) = match pending {
            Some(pending) => pending,
            None => {
                let steps = self
                    .intend_pull((tree, &root), (verb, id), plan, &foreign)
                    .await?;
                (0, steps)
            }
        };
        (self.dies_at)("intended");
        // The plan's content for the library's own steps: the lock, and each
        // tree into the trash.
        let shape = Shape::Sequence(
            plan.lock
                .iter()
                .map(|bytes| Shape::Replace {
                    path: LOCK.to_string(),
                    bytes: bytes.clone(),
                    executable: false,
                    base_oid: plan.lock_base.clone(),
                })
                .chain(plan.removed.iter().map(|(path, bases)| Shape::Trash {
                    path: path.clone(),
                    bases: bases.clone(),
                }))
                .collect(),
        );
        let creates = steps.iter().filter(|step| step.create.is_some()).count();
        let made = Made {
            tree,
            dir,
            request_id: &request_id,
        };
        for (at, step) in steps.iter().enumerate().skip(start as usize) {
            let at_step = u32::try_from(at).unwrap_or(u32::MAX);
            if let Some(create) = &step.create {
                self.install_step(&made, operations.as_ref(), (at_step, create), plan)
                    .await?;
                for point in tree_points(at, creates) {
                    (self.dies_at)(point);
                }
            } else if step.replace.as_ref().is_some_and(|replace| replace.foreign) {
                self.foreign_step(
                    (tree, dir, &root),
                    (&request_id, operations.as_ref()),
                    (at_step, step),
                    &foreign,
                )
                .await?;
            } else {
                self.make_step(&made, operations.as_ref(), (at_step, step), &shape)
                    .await?;
            }
        }
        (self.dies_at)("done");
        Ok(())
    }

    /// A pull's plan intended as its sequence under the request `id` on
    /// `tree` (the project's root beside it unread: the library is git-free,
    /// so no evidence names it): each id taken of its content (the lock's) or
    /// given (`foreign`'s), each token the tree's now. Its recorded steps.
    async fn intend_pull(
        &self,
        (tree, _root): (&library_tree::TreeName, &str),
        (verb, id): (&str, uuid::Uuid),
        plan: &PullPlan,
        foreign: &[(String, String, &ForeignPut)],
    ) -> Result<Vec<Step>, StationError> {
        let request_id = id.to_string();
        let lock = plan
            .lock
            .as_ref()
            .map(|bytes| (library_tree::content_id(bytes), plan.lock_base.clone()));
        let removed: Vec<(String, Vec<DirtyPath>)> = plan
            .removed
            .iter()
            .map(|(path, bases)| {
                let bases = bases
                    .iter()
                    .map(|base| DirtyPath {
                        path: base.path.clone(),
                        oid: base.oid.clone(),
                    })
                    .collect();
                (path.clone(), bases)
            })
            .collect();
        let listed: Vec<(String, String)> = foreign
            .iter()
            .map(|(path, oid, _)| (path.clone(), oid.clone()))
            .collect();
        let mut sequence = pull_sequence(
            tree,
            verb,
            (&plan.installs, lock, &removed),
            &listed,
            &evidence(),
        );
        for step in &mut sequence.steps {
            if let Some(purge) = step.purge.as_mut() {
                purge.request_id.clone_from(&request_id);
            }
        }
        let steps = sequence.steps.clone();
        self.send_intent(tree, &Intended::Sequence(sequence), id.into_bytes())
            .await?;
        Ok(steps)
    }

    /// The create step `create` (number `at`): its tree put in whole, by one
    /// atomic operation into the cache (a tree already there, whole by its
    /// rename, is done), then recorded installed with git's tree id.
    async fn install_step(
        &self,
        made: &Made<'_>,
        operations: &dyn ctxloom_ports::Operations,
        (at, create): (u32, &CreateDirectory),
        plan: &PullPlan,
    ) -> Result<(), StationError> {
        let request_id = made.request_id;
        let install = plan
            .installs
            .iter()
            .find(|install| install.path == create.path)
            .ok_or_else(|| StationError::Failed {
                detail: format!(
                    "the write {request_id} cannot be resumed: its step {at} installs what the plan no longer holds"
                ),
            })?;
        let operation = ctxloom_ports::Operation::CreateDir {
            path: install.path.clone(),
            files: install.files.clone(),
        };
        // A tree already there was renamed in whole: the step is done.
        operations
            .operate(made.dir, request_id, &operation, &|point| {
                (self.dies_at)(point.word());
            })
            .map_err(|failure| StationError::diagnosed(failure.as_ref()))?;
        // The install is the step done: its directory at git's tree id of what was installed
        // (a path outside the library's pathspec, tied to the event's sequence alone).
        let fact = RecordStepDone {
            request_id: request_id.to_string(),
            step: at,
            observed: vec![DirtyPath {
                path: install.path.clone(),
                oid: install.tree.clone(),
            }],
            commit: String::new(),
            revision_failed: String::new(),
        };
        self.recording
            .send(step_book(made.tree, &fact, &format!("done:{request_id}:{at}")).into())
            .await
            .map_err(StationError::failed)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "pull.test.rs"]
mod tests;
