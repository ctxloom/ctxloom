//! A foreign writer's files made as one sequence of steps, each its one
//! operation recorded done: another tool's files (a project's `CLAUDE.md`,
//! the home's record), kept in the library's stream so they are observed and
//! resumed like any write, with no revision (they are in no tree of
//! ctxloom's).

use library_tree::{Evidence, ForeignFile, RecordStepDone, ReplaceFile, RunSequence, Step};

use crate::recording::Recording;
use crate::writes::step_book;
use crate::{Pipeline, StationError};

/// One file a foreign writer would leave, as it would be left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignPut {
    /// Its absolute path.
    pub path: String,
    /// Its bytes; none where it is removed.
    pub bytes: Option<Vec<u8>>,
    pub executable: bool,
    /// The directory its removal empties nothing above.
    pub keep: String,
}

/// The path a foreign step names: relative to the project's `root` when it
/// is below it (protos.md §1.1), else as it is (the home's record).
pub fn step_path(root: &str, path: &str) -> String {
    let root = root.trim_end_matches(['/', '\\']);
    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix(['/', '\\']))
        .filter(|rest| !rest.is_empty() && !root.is_empty())
        .map_or_else(|| path.to_string(), |rest| rest.replace('\\', "/"))
}

/// The removal of the foreign file a step names (`path`, as [`step_path`]
/// names it), from its intent alone: below the project's `root`, nothing
/// above the root emptied; elsewhere, nothing above its own directory.
pub fn removal(root: &str, path: &str) -> ctxloom_ports::Operation {
    let absolute = path.starts_with('/') || path.contains(":\\") || root.is_empty();
    let (path, keep) = if absolute {
        let keep = path
            .rsplit_once(['/', '\\'])
            .map_or_else(String::new, |(dir, _)| dir.to_string());
        (path.to_string(), keep)
    } else {
        let root = root.trim_end_matches(['/', '\\']);
        (format!("{root}/{path}"), root.to_string())
    };
    ctxloom_ports::Operation::Outside {
        path,
        bytes: None,
        executable: false,
        keep,
    }
}

/// Each of `puts` as its step names it: its path ([`step_path`], from the
/// project's `root`), the content id of what it leaves
/// (`library_tree::content_id`; none for a removal), and the put itself.
pub fn files_of<'a>(root: &str, puts: &'a [ForeignPut]) -> Vec<(String, String, &'a ForeignPut)> {
    puts.iter()
        .map(|put| {
            let oid = put
                .bytes
                .as_deref()
                .map(library_tree::content_id)
                .unwrap_or_default();
            (step_path(root, &put.path), oid, put)
        })
        .collect()
}

/// The sequence of a foreign writer's `files` (each its step's path, git's
/// id for what it leaves, and its put), on `tree` under `verb`: one foreign
/// `ReplaceFile` each, every one listed in the intent.
pub fn sequence_of(
    tree: &library_tree::TreeName,
    verb: &str,
    files: &[(String, String, &ForeignPut)],
    evidence: Evidence,
) -> RunSequence {
    RunSequence {
        name: tree.to_string(),
        verb: verb.to_string(),
        steps: files
            .iter()
            .map(|(path, oid, _)| Step {
                replace: Some(ReplaceFile {
                    foreign: true,
                    name: tree.to_string(),
                    verb: verb.to_string(),
                    path: path.clone(),
                    base_oid: String::new(),
                    new_oid: oid.clone(),
                    evidence: evidence.clone(),
                }),
                create: None,
                trash: None,
                r#move: None,
                purge: None,
            })
            .collect(),
        foreign: files
            .iter()
            .map(|(path, oid, _)| ForeignFile {
                path: path.clone(),
                new_oid: oid.clone(),
            })
            .collect(),
        evidence,
    }
}

/// The kill point after a foreign writer's `n`th step (one-based) is
/// recorded done (the `test-die-at` switch's word).
pub fn after_step(n: usize) -> String {
    format!("step-{n}")
}

impl<R: Recording> Pipeline<'_, R> {
    /// A foreign writer's `puts` made as one sequence on the tree `landing`
    /// lands in, intended under `request_id` and resumed on its retry
    /// (`pending`: the step it got to and its recorded steps).
    pub async fn write_foreign(
        &self,
        landing: &crate::Landing<'_>,
        verb: &str,
        request_id: &str,
        pending: Option<(u32, Vec<Step>)>,
        puts: &[ForeignPut],
    ) -> Result<(), StationError> {
        let root = match landing.site {
            crate::Site::Checkout { root, .. } => root.clone(),
            crate::Site::Home { .. } => String::new(),
        };
        let dir = landing.site.tree();
        let files = files_of(&root, puts);
        let evidence = Evidence {
            tree_reads: true,
            plan_rejection: None,
            builtin: false,
            writer: String::new(),
        };
        let tree = &landing.observed.tree;
        let id = sessions::request_id(request_id).map_err(StationError::RequestIdInvalid)?;
        let request_id = id.to_string();
        let _held = self.hold(dir)?;
        let (start, steps) = match pending {
            Some(pending) => {
                self.resume(tree, &request_id, &pending.1).await?;
                pending
            }
            None => {
                let sequence = sequence_of(tree, verb, &files, evidence);
                let steps = sequence.steps.clone();
                self.send_intent(
                    tree,
                    &crate::writes::Intended::Sequence(sequence),
                    id.into_bytes(),
                )
                .await?;
                (0, steps)
            }
        };
        (self.dies_at)("intended");
        self.foreign_steps(tree, (dir, &root), &request_id, (start, &steps), &files)
            .await?;
        (self.dies_at)("done");
        Ok(())
    }

    /// A foreign writer's steps from `start`, each made and recorded done,
    /// the test-support kill point of each told after it.
    pub async fn foreign_steps(
        &self,
        tree: &library_tree::TreeName,
        (dir, root): (&str, &str),
        request_id: &str,
        (start, steps): (u32, &[Step]),
        files: &[(String, String, &ForeignPut)],
    ) -> Result<(), StationError> {
        let operations = self
            .operations
            .as_ref()
            .ok_or_else(|| StationError::Failed {
                detail: "this daemon makes no write".to_string(),
            })?;
        for (at, step) in steps.iter().enumerate().skip(start as usize) {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            self.foreign_step(
                (tree, dir, root),
                (request_id, operations.as_ref()),
                (at, step),
                files,
            )
            .await?;
            (self.dies_at)(&after_step(at as usize + 1));
        }
        Ok(())
    }

    /// The foreign step `step` (number `at`) of the write `request_id`
    /// made by its operation (its content the plan's `files`, or, for a
    /// removal the plan no longer holds, its intent alone) and recorded
    /// done. A step that replaces no file is none of a foreign writer's.
    pub async fn foreign_step(
        &self,
        (tree, dir, root): (&library_tree::TreeName, &str, &str),
        (request_id, operations): (&str, &dyn ctxloom_ports::Operations),
        (at, step): (u32, &Step),
        files: &[(String, String, &ForeignPut)],
    ) -> Result<(), StationError> {
        {
            let Some(path) = step.replace.as_ref().map(|replace| replace.path.clone()) else {
                return Ok(());
            };
            let intended = step
                .replace
                .as_ref()
                .map(|r| r.new_oid.clone())
                .unwrap_or_default();
            let (oid, operation) = match files.iter().find(|(named, _, _)| *named == path) {
                Some((_, oid, put)) => (
                    oid.clone(),
                    ctxloom_ports::Operation::Outside {
                        path: put.path.clone(),
                        bytes: put.bytes.clone(),
                        executable: put.executable,
                        keep: put.keep.clone(),
                    },
                ),
                // A removal the re-plan no longer holds needs no content:
                // its intent says it all.
                None if intended.is_empty() => (String::new(), removal(root, &path)),
                None => {
                    return Err(StationError::Failed {
                        detail: format!(
                            "the write {request_id} cannot be resumed: its step {at} writes what the plan no longer holds"
                        ),
                    })
                }
            };
            operations
                .operate(dir, request_id, &operation, &|_| {})
                .map_err(|failure| StationError::diagnosed(failure.as_ref()))?;
            let fact = RecordStepDone {
                request_id: request_id.to_string(),
                step: at,
                observed: vec![library_tree::DirtyPath {
                    path: path.clone(),
                    oid,
                }],
                // Another tool's file is in no tree of ctxloom's: no revision.
                commit: String::new(),
                revision_failed: String::new(),
            };
            self.recording
                .send(step_book(tree, &fact, &format!("done:{request_id}:{at}")))
                .await
                .map_err(StationError::failed)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "foreign.test.rs"]
mod tests;
