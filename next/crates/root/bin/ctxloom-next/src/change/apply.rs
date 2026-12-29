//! A shaped change made in a tree, whole or not at all.
//!
//! Under the tree's write lock (`state/locks/write.lock`, the one today's program takes too), each step is one atomic operation of
//! `content-fs`: a file is staged and renamed over its target, a directory is built whole and renamed in, a path is renamed into the
//! request's trash. Every operation that overwrites or takes away compares the ids the plan read with what is there, and refuses
//! ([`ChangeError::Stale`]) when they differ, so a file changed since the command read it is never written over. The several trashes
//! of one item are checked together first, so that a stale second file leaves the first where it was.
//!
//! A kill at any moment leaves each file as it was or as the change makes it, never between; what a kill cut short in a sequence is
//! made good from the intent at the next use ([`super::intent`]).

use std::path::Path;

use ctxloom_ports::{Failure, Operated, Operation, Operations, Point};
use file_system::Fs;

use super::error::ChangeError;
use super::shape::{content_id, Shaped, Step, Touch};

/// A moment of a change that a test may stop the process at: what a kill finds. In production nothing is done at one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The files of a step are built under the staging, not yet renamed in.
    Staged,
    /// A path is in the trash slot of the request.
    Trashed,
    /// Step `n` (from 0) is made, and the next not yet.
    Made(usize),
    /// Every step is made and the trash slot is not yet purged.
    Stepped,
    /// The daemon has been told of the change, and the intent is not yet taken away.
    Told,
}

/// Where the moments are told.
pub trait Moments {
    fn at(&self, moment: Moment);
}

/// The moments of production: nothing happens at them.
pub struct Quiet;

impl Moments for Quiet {
    fn at(&self, _moment: Moment) {}
}

/// What the file layer failed with, as a change's error.
fn failed(path: &str, why: &Failure) -> ChangeError {
    ChangeError::Failed {
        path: path.to_string(),
        why: worker_cli::plain::line(&crate::messages::say(why.as_ref())),
    }
}

/// The path a step is about, below the tree.
fn path_of(step: &Step) -> &str {
    match step {
        Step::Replace { path, .. } | Step::Create { path, .. } | Step::Trash { path, .. } => path,
    }
}

/// What an operation came to, as the change's error where it did not do it.
fn done(operated: Operated) -> Result<(), ChangeError> {
    match operated {
        Operated::Done => Ok(()),
        Operated::Exists { path } => Err(ChangeError::Exists { path }),
        Operated::Missing { path } => Err(ChangeError::Missing { path }),
        Operated::Stale { path, .. } => Err(ChangeError::Stale { path }),
    }
}

/// Whether a step puts something in the place of what an earlier step took away: such a sequence is made whole or not at all, and
/// is taken back from the slot when its end is not reached, never forward from what is left.
pub fn replaces(steps: &[Step]) -> bool {
    let mut taken = false;
    for step in steps {
        match step {
            Step::Trash { .. } => taken = true,
            _ if taken => return true,
            _ => {}
        }
    }
    false
}

/// A change to make in `tree`: the lock is held by the caller.
pub struct Making<'a> {
    pub ops: &'a dyn Operations,
    pub fs: &'a dyn Fs,
    pub tree: &'a Path,
    pub request_id: &'a str,
    pub moments: &'a dyn Moments,
}

impl Making<'_> {
    fn tree(&self) -> &str {
        self.tree.to_str().unwrap_or_default()
    }

    /// Whether the files the trashes of `steps` take are as the plan read them: checked before anything is moved.
    fn unchanged(&self, steps: &[Step]) -> Result<(), ChangeError> {
        for step in steps {
            let Step::Trash { bases, .. } = step else {
                continue;
            };
            for base in bases {
                let found = match self.fs.read(&self.tree.join(&base.path)) {
                    Ok(bytes) => content_id(&bytes),
                    Err(_) => String::new(),
                };
                if found != base.oid {
                    return Err(ChangeError::Stale {
                        path: base.path.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// The steps, in order, and the trash slot of the request purged: the ids of the files they touched.
    pub fn make(&self, shaped: &Shaped) -> Result<Vec<Touch>, ChangeError> {
        self.unchanged(&shaped.steps)?;
        let at = |point: Point| {
            self.moments.at(match point {
                Point::Staged => Moment::Staged,
                Point::Trashed => Moment::Trashed,
            });
        };
        for (n, step) in shaped.steps.iter().enumerate() {
            let operated = self
                .ops
                .operate(self.tree(), self.request_id, &step.operation(), &at)
                .map_err(|why| failed(path_of(step), &why))
                .and_then(done);
            if let Err(refused) = operated {
                // A sequence that put the old away to make room for the new, and could not make the new: the old goes back.
                if n > 0 && replaces(&shaped.steps) {
                    self.restore(&shaped.steps)?;
                }
                return Err(refused);
            }
            self.moments.at(Moment::Made(n));
        }
        self.moments.at(Moment::Stepped);
        self.purge()?;
        Ok(shaped.touches())
    }

    /// What the steps took away put back from the request's trash slot, and the slot purged: the way back of a sequence that put
    /// something in the place of what it took, when the end was not reached. What is back already is left, so it can be made twice.
    pub fn restore(&self, steps: &[Step]) -> Result<(), ChangeError> {
        let slot = format!("{}/{}", ctxloom_ports::TRASH_DIR, self.request_id);
        for step in steps {
            let Step::Trash { path, bases } = step else {
                continue;
            };
            let in_slot = |rel: &str| format!("{slot}/{rel}");
            let move_back = Operation::Move {
                from: in_slot(path),
                to: path.clone(),
                into: None,
                bases: bases
                    .iter()
                    .map(|b| ctxloom_ports::Base {
                        path: in_slot(&b.path),
                        oid: b.oid.clone(),
                    })
                    .collect(),
            };
            let operated = self
                .ops
                .operate(self.tree(), self.request_id, &move_back, &|_| {})
                .map_err(|why| failed(path, &why))?;
            match operated {
                // Missing: nothing in the slot, so it was never taken or is back already.
                Operated::Done | Operated::Missing { .. } => {}
                other => return done(other),
            }
        }
        self.purge()
    }

    /// The request's trash slot removed whole: a removal leaves no trash.
    pub fn purge(&self) -> Result<(), ChangeError> {
        let operated = self
            .ops
            .operate(self.tree(), self.request_id, &Operation::Purge, &|_| {})
            .map_err(|why| failed("state/trash", &why))?;
        done(operated)
    }
}

#[cfg(test)]
#[path = "apply.test.rs"]
mod tests;
