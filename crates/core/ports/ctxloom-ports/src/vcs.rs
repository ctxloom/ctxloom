//! The library's version control, behind a seam (D-vcs): what a station or
//! the daemon asks of whatever keeps the library's history, git today, and
//! never a git word. A [`Revision`] is the VCS's own id for one recorded
//! change; the library stream carries it beside the content ids, and no
//! bytes (D-ids-only).
//!
//! A tree is named by its directory (its `.ctxloom`, or the home library's
//! root), as for [`crate::Operations`]. Every operation answers for a tree
//! that is a repository ctxloom owns, which is one whose root IS the tree's
//! directory (the home library, when it is a repository): a tree inside the
//! human's own repository (a project's `.ctxloom`) is the human's, and ctxloom
//! adds no commit to their history (D-cli-commit). For such a tree
//! [`LibraryVcs::open`] says `None`, and every other operation does nothing
//! and says nothing: no revision.
//!
//! Content ids here are ctxloom's (the SHA-256 of a file's bytes, never git's
//! object id), so what the VCS lists is comparable with what the aggregate
//! folded.

use crate::{Base, Failure};

/// One recorded change in the VCS: its own id for it (git's commit id).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(String);

impl Revision {
    /// The revision the VCS names `id`.
    pub fn new(id: impl Into<String>) -> Revision {
        Revision(id.into())
    }

    /// The id as the VCS spells it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One change to record: the paths of ONE step and who asked for it. The VCS
/// adds only these paths, whatever else the tree holds changed, and carries
/// the request and the run as metadata (git trailers `Ctxloom-Request` and
/// `Ctxloom-Run`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    /// The request the change was made for.
    pub request_id: String,
    /// The run it was made for, when it was made for one.
    pub run: Option<String>,
    /// A line saying what the change is (the intent's verb).
    pub subject: String,
    /// The paths the step wrote, took away or moved, below the tree.
    pub paths: Vec<String>,
}

/// What a step left at one path: the file's path below the tree, the content id of the bytes it
/// wrote there (empty: it took the file away) and its executable bit.
///
/// The bytes and the bit are the PLAN's, never a read of the live file (which another writer may
/// have changed). A plan that says nothing about the bit (a move: it carries ids, not modes) leaves
/// `executable` None: the file then keeps the mode the revision being replaced held, for `like`
/// (default: this very path), read from that revision and from no live file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub path: String,
    pub oid: String,
    /// `Some`: the plan's say, which wins. None: the mode of `like` in the revision being replaced
    /// (a plain file where it held none).
    pub executable: Option<bool>,
    /// The path whose mode a None `executable` keeps, when it is not `path` itself: where a move
    /// came from. For a step's destination it names a path of the SOURCE tree's revision being
    /// replaced.
    pub like: Option<String>,
}

/// One step to record, with what it left: [`LibraryVcs::record`]'s argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The change in the tree the step wrote in.
    pub change: Commit,
    /// What the step left at its paths ([`Left`]). The VCS records a path
    /// only while it still holds what the step wrote: another writer's
    /// bytes are never recorded under this step's request, and the file's
    /// mode is the plan's, not the tree's.
    pub left: Vec<Left>,
    /// Where the step's change lands in ANOTHER tree (a move out of this
    /// tree), recorded there too.
    pub destination: Option<Destination>,
}

/// The part of a step that landed in another tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    /// The other tree's directory.
    pub tree: String,
    /// The change as recorded there.
    pub change: Commit,
    /// What the step left there, as [`Step::left`].
    pub left: Vec<Left>,
}

/// What [`LibraryVcs::record`] made: the revision of the step's own tree, and apart from it
/// the outcome of the destination's, which fails on its own without losing the first.
pub struct Recorded {
    /// The step's change in its own tree: none where there was nothing to record there (the tree is
    /// not a repository ctxloom owns, or its paths hold what the last revision held).
    pub revision: Option<Revision>,
    /// The step's change in the destination tree; `Ok(None)` where the step had none or nothing
    /// was recorded there, `Err` where recording it failed (the source's revision stands).
    pub destination: Result<Option<Revision>, Failure>,
}

/// A tree's working checkout, as [`LibraryVcs::open`] found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    /// Its directory.
    pub dir: String,
    /// The revision it stands at; none before the first change is recorded.
    pub head: Option<Revision>,
}

/// What an integration came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Integrated {
    /// The canonical branch is now at the revision: its head.
    Integrated(Revision),
    /// The canonical branch has moved on by changes of its own to these
    /// paths, which the revision changed too: nothing was changed, and the
    /// work replans on what is there. Never merged.
    Conflict(Vec<String>),
    /// The repository could not be reached.
    Unreachable,
}

/// The library's version control.
pub trait LibraryVcs: Send + Sync {
    /// The working checkout of `tree`, standing at `base` when one is named
    /// (the same run's checkout, entered again on a re-host, is the same;
    /// moving to a base is under the tree's lock).
    /// None where the tree is not a repository ctxloom owns.
    fn open(&self, tree: &str, base: Option<&Revision>) -> Result<Option<Checkout>, Failure>;

    /// The library's files at `at` (the checkout's own state when none is
    /// named), each with its content id, sorted by path.
    fn list(&self, tree: &str, at: Option<&Revision>) -> Result<Vec<Base>, Failure>;

    /// `change` recorded as ONE revision of `tree`, adding only its paths
    /// (what else is staged or changed is left as it is), under the tree's
    /// lock so two steps never record at once. None where there is nothing
    /// to record: the tree is not a repository ctxloom owns, or the paths
    /// hold what the last revision held.
    fn commit(&self, tree: &str, change: &Commit) -> Result<Option<Revision>, Failure>;

    /// `step` recorded, as [`LibraryVcs::commit`] records a change but built from what the step
    /// LEFT: exactly the paths of `step.left`, each as the bytes whose content id the step wrote,
    /// read once and checked, so another writer's bytes at the same path are never recorded under
    /// this step's request (they are left in the tree for that writer's own record). A path that no
    /// longer holds what the step wrote is refused, nothing recorded. For a move out of the tree the
    /// destination tree is recorded too, after the source, apart: see [`Recorded`]. An `Err` is the
    /// source's alone, with nothing recorded in either tree.
    ///
    /// A refusal is not a failed write: the file change was made and the other writer records it, so
    /// the adopter records its step done with no revision (and the refusal's code as the revision's
    /// failure), and never fails the write. The default records the change as `commit` does, with no
    /// check and no destination, for a VCS that has none to make.
    fn record(&self, tree: &str, step: &Step) -> Result<Recorded, Failure> {
        Ok(Recorded {
            revision: self.commit(tree, &step.change)?,
            destination: Ok(None),
        })
    }

    /// The canonical branch fast-forwarded to `revision`: for a tree
    /// several runs share (the home library). Never a merge. Under the locks
    /// of `tree` and of the primary checkout it moves, and unreachable (and
    /// nothing moved) where the primary is not a repository ctxloom owns.
    fn integrate(&self, tree: &str, revision: &Revision) -> Result<Integrated, Failure>;

    /// The checkout moved forward to `to`, a descendant of where it stands
    /// (a station's replan after another's change was integrated), under the
    /// tree's lock; where it then stands.
    fn advance(&self, tree: &str, to: &Revision) -> Result<Revision, Failure>;

    /// The files that differ between `from` and `to`, each with its content
    /// id at `to` (empty: gone there), sorted by path.
    fn diff(&self, tree: &str, from: &Revision, to: &Revision) -> Result<Vec<Base>, Failure>;

    /// The bytes of `path` as `revision` held them; none when it held no
    /// such file.
    fn show(&self, tree: &str, revision: &Revision, path: &str)
        -> Result<Option<Vec<u8>>, Failure>;

    /// The checkout given up, WIP-safe and never forced: a checkout that
    /// is the tree itself (every one today) is given up by doing nothing.
    fn release(&self, tree: &str) -> Result<(), Failure>;
}

#[cfg(test)]
#[path = "vcs.test.rs"]
mod tests;
