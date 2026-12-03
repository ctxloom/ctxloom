//! The ensure step: what the launcher makes before the engine creates the
//! container. The plan lists each absent protected directory a container
//! could otherwise create ([`Ensure::Leaf`]) and writes nothing; this makes
//! ONE level of each, as the daemon's user, so the host owns it and it can be
//! mounted read-only over itself.
//!
//! Each leaf is checked before and after: its parent must be a real
//! directory (a leaf is never made through an absent parent or a link), the
//! leaf must be absent or a real directory, and after the create it must be a
//! real directory (a mkdir never follows a final-component link, but a
//! container running beside the launch may have raced one in). The plan is
//! then made again from a fresh read, and the second plan has nothing left to
//! make, else the launch is refused: the tree moved under it.

use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use coded_diagnostic::{code, Arg, Diagnostic};

use crate::{Ensure, HostTree, MountPlan, PlanRefusal, TreeError, TreeKind, WalkRefusal};

/// Why the ensure step refused the launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnsureRefusal {
    /// The parent or the leaf is a link or another kind than a directory.
    LeafNotDirectory { path: String },
    /// The directory could not be made.
    LeafCreateFailed { path: String, error: String },
    /// The second plan still has leaves to make.
    DidNotSettle { leaves: usize },
    /// The tree could not be read.
    Tree(WalkRefusal),
    /// The plan made again after the ensure was refused.
    Replan(PlanRefusal),
}

fn unreadable(e: TreeError) -> EnsureRefusal {
    EnsureRefusal::Tree(WalkRefusal::Unreadable {
        path: e.path,
        error: e.error,
    })
}

/// Make every leaf `plan.ensure` lists.
pub fn ensure_leaves(tree: &dyn HostTree, plan: &MountPlan) -> Result<(), EnsureRefusal> {
    for Ensure::Leaf { parent, name } in &plan.ensure {
        ensure_leaf(tree, Path::new(parent), name)?;
    }
    Ok(())
}

fn ensure_leaf(tree: &dyn HostTree, parent: &Path, name: &str) -> Result<(), EnsureRefusal> {
    let not_dir = |path: &Path| EnsureRefusal::LeafNotDirectory {
        path: path.display().to_string(),
    };
    let leaf = parent.join(name);
    if tree.kind(parent).map_err(unreadable)? != Some(TreeKind::Dir) {
        return Err(not_dir(parent));
    }
    match tree.kind(&leaf).map_err(unreadable)? {
        Some(TreeKind::Dir) => return Ok(()),
        Some(_) => return Err(not_dir(&leaf)),
        None => {}
    }
    tree.ensure_dir(parent, OsStr::new(name))
        .map_err(|e| EnsureRefusal::LeafCreateFailed {
            path: leaf.display().to_string(),
            error: e.error,
        })?;
    match tree.kind(&leaf).map_err(unreadable)? {
        Some(TreeKind::Dir) => Ok(()),
        _ => Err(not_dir(&leaf)),
    }
}

/// Ensure `first`'s leaves, then make the plan again from a fresh read with
/// `replan`; that second plan, which is the one the launcher validates and
/// mounts, must list nothing to make.
pub fn ensure_and_replan(
    tree: &dyn HostTree,
    first: &MountPlan,
    replan: &mut dyn FnMut() -> Result<MountPlan, PlanRefusal>,
) -> Result<MountPlan, EnsureRefusal> {
    ensure_leaves(tree, first)?;
    let second = replan().map_err(EnsureRefusal::Replan)?;
    match second.ensure.len() {
        0 => Ok(second),
        leaves => Err(EnsureRefusal::DidNotSettle { leaves }),
    }
}

impl fmt::Display for EnsureRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for EnsureRefusal {}

impl Diagnostic for EnsureRefusal {
    fn code(&self) -> &str {
        match self {
            EnsureRefusal::LeafNotDirectory { .. } => code!("protected-leaf-not-directory"),
            EnsureRefusal::LeafCreateFailed { .. } => code!("protected-leaf-create-failed"),
            EnsureRefusal::DidNotSettle { .. } => code!("ensure-did-not-settle"),
            EnsureRefusal::Tree(w) => w.code(),
            EnsureRefusal::Replan(p) => p.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            EnsureRefusal::LeafNotDirectory { path } => vec![("path", path.as_str().into())],
            EnsureRefusal::LeafCreateFailed { path, error } => vec![
                ("path", path.as_str().into()),
                ("error", error.as_str().into()),
            ],
            EnsureRefusal::DidNotSettle { leaves } => {
                vec![("leaves", i64::try_from(*leaves).unwrap_or(i64::MAX).into())]
            }
            EnsureRefusal::Tree(w) => w.args(),
            EnsureRefusal::Replan(p) => p.args(),
        }
    }
}

/// One value of every error this module raises, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(EnsureRefusal::LeafNotDirectory {
            path: "/w/p/.ctxloom/cache".to_string(),
        }),
        Box::new(EnsureRefusal::LeafCreateFailed {
            path: "/w/p/.ctxloom/cache".to_string(),
            error: "permission denied".to_string(),
        }),
        Box::new(EnsureRefusal::DidNotSettle { leaves: 1 }),
    ]
}

#[cfg(test)]
#[path = "ensure.test.rs"]
mod tests;
