//! A write planned: the use case run over the recording library, which
//! writes nothing, and what it recorded shaped into the one step it is. The
//! station reads the library through its own narrow port, and passes the
//! caller's flags through unseen: what the use case needs of them is the
//! caller's type `F`, never a CLI vocabulary of the station's.

use ctxloom_ports::Put;
use library_application::write::recording::Planned as Recorded;
use library_application::{Library, Outcome};
use library_tree::LibraryTreeRejection;

use crate::writes;
use crate::{StationError, Trees};

/// How a station opens the library as a process at a directory does: the
/// narrow port the plan reads through (the daemon's own `Libraries` is its
/// implementation).
pub trait LibraryAccess: Send + Sync {
    /// `read` over the library a process at `dir`, in `env`, opens.
    fn read(
        &self,
        dir: &str,
        env: &[(String, String)],
        read: &mut dyn FnMut(&Library),
    ) -> Result<(), StationError>;
}

/// Where a plan reads the library: a directory and the environment of the
/// process whose library it is.
#[derive(Clone, Copy)]
pub struct Reading<'a> {
    pub access: &'a dyn LibraryAccess,
    pub at: &'a str,
    pub env: &'a [(String, String)],
}

/// A tree written outside ctxloom's trees: its directory and its files.
pub type Outside = (String, Vec<Put>);

/// What a use case planned: its outcome, its recorded writes shaped, and a
/// tree it writes outside ctxloom's trees, if any (D2's EXCEPTION:
/// `bundle export`).
pub struct Planned<T> {
    pub outcome: Outcome<T>,
    pub shaped: Result<Option<writes::Shaped>, LibraryTreeRejection>,
    pub outside: Option<Outside>,
}

/// A use case's recorded writes, a tree it writes outside ctxloom's trees
/// taken aside: one such tree alone is the write (no step, no intent);
/// beside anything else it is more than one change, refused
/// `OneChangePerCall`.
pub fn outside_of(
    written: Vec<Recorded>,
) -> (Vec<Recorded>, Result<Option<Outside>, LibraryTreeRejection>) {
    let (outside, inside): (Vec<_>, Vec<_>) = written
        .into_iter()
        .partition(|planned| matches!(planned, Recorded::Outside { .. }));
    let mut trees: Vec<Outside> = outside
        .into_iter()
        .filter_map(|planned| match planned {
            Recorded::Outside { dir, files } => Some((dir, files)),
            _ => None,
        })
        .collect();
    match (trees.len(), inside.is_empty()) {
        (0, _) => (inside, Ok(None)),
        (1, true) => (inside, Ok(trees.pop())),
        _ => {
            let paths = trees.into_iter().map(|(dir, _)| dir).collect();
            (
                Vec::new(),
                Err(LibraryTreeRejection::OneChangePerCall { paths }),
            )
        }
    }
}

/// The use case `plan` planned over the recording library `reading` opens:
/// its outcome, and what it would write shaped into its one step. A
/// preview's etag is its apply's path's, so its apply is planned too
/// (recorded, never performed) to name that path.
pub fn planned<F, T>(
    reading: Reading<'_>,
    flags: &F,
    apply: bool,
    plan: &impl Fn(&Library, &F, bool) -> Outcome<T>,
) -> Result<Planned<T>, StationError> {
    let mut planned = None;
    reading
        .access
        .read(reading.at, reading.env, &mut |library| {
            if planned.is_some() {
                return;
            }
            let (recording, recorder) = library.clone().recording();
            let outcome = plan(&recording, flags, apply);
            let mut written = recorder.take();
            if !apply && outcome.result.is_ok() {
                let (recording, recorder) = library.clone().recording();
                let _ = plan(&recording, flags, true);
                written = recorder.take();
            }
            let (written, outside) = outside_of(written);
            let (shaped, outside) = match outside {
                Ok(outside) => (writes::shape(written), outside),
                Err(rejection) => (Err(rejection), None),
            };
            planned = Some(Planned {
                outcome,
                shaped,
                outside,
            });
        })?;
    planned.ok_or_else(|| StationError::Failed {
        detail: "the library was not read".to_string(),
    })
}

/// The tree `files` put in at `dir`, outside ctxloom's trees, through the
/// library `reading` opens (its user files): the use case's own refusal, if
/// it gives one, inside the outer result.
pub fn write_outside(
    reading: Reading<'_>,
    dir: &str,
    files: &[Put],
) -> Result<Result<(), library_application::AppError>, StationError> {
    let mut made = None;
    reading
        .access
        .read(reading.at, reading.env, &mut |library| {
            if made.is_none() {
                made = Some(library.write_outside(dir, files));
            }
        })?;
    made.ok_or_else(|| StationError::Failed {
        detail: "the library was not read".to_string(),
    })
}

/// What `trees` holds a bundle's manifest at: the first observed tree whose
/// directory holds `manifest` (the checkout's first), as the scanner sees it.
pub fn tree_holding<'a>(
    trees: &'a Trees,
    scanner: &dyn ctxloom_ports::LibraryScanner,
    manifest: &str,
) -> Option<&'a (crate::Site, crate::Observed)> {
    trees.seen.iter().find(|(seen, _)| {
        scanner
            .content_ids(seen.tree(), &[manifest])
            .is_ok_and(|ids| ids.contains_key(manifest))
    })
}

#[cfg(test)]
#[path = "plan.test.rs"]
mod tests;
