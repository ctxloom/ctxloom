//! What a write came to, and the answer of one tried before: a retry of a
//! write done answers the token and the place it changed from its tree as
//! observed now; an export made, from its record (AIP-155); a superseded one
//! is refused stale; one that did not complete, failed.

use daemon_proto::v1;
use library_checkout::End;
use library_tree::LibraryTreeRejection;

use crate::pipeline::{planned_on, step_path};
use crate::recording::Recording;
use crate::{Observed, Site, StationError, Trees};

/// What a write came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrote<T> {
    /// The use case's answer: a preview's, or a write's planned in this
    /// call; none for the retry of a write already applied.
    pub answer: Option<T>,
    /// Whether the write is applied (by this call or the one it repeats).
    pub applied: bool,
    /// The token of the path the write changes (or, on a preview, would):
    /// the etag a confirmed apply sends back (AIP-154).
    pub etag: String,
    /// The path the write changes, where it is on disk; empty when nothing
    /// was to change.
    pub at: String,
    /// The parent its resources are named under (`projects/{harp}`,
    /// `users/me`).
    pub parent: String,
    /// What the observation and the use case said, in order.
    pub notices: Vec<v1::Notice>,
    /// Where a write done before read from, when it was an export (its
    /// retry's answer, AIP-155: the record's); empty otherwise.
    pub source: String,
    /// The tree the write lands in, by its resource name (what a `ReplaceFile`
    /// on it names); empty when nothing lands.
    pub tree: String,
}

/// Where an export read its bundle's manifest, `manifest` (`/`-separated)
/// under the tree's directory `tree`: spelled as content-fs spells the
/// manifest path the export answered, the directory joined segment by
/// segment, so the platform's separator throughout (AIP-155: a retry answers
/// what the export answered, on Windows too).
pub fn export_source(tree: &str, manifest: &str) -> String {
    manifest
        .split('/')
        .fold(std::path::PathBuf::from(tree), |path, part| path.join(part))
        .display()
        .to_string()
}

/// The answer of a write tried before under `request_id` (its intent
/// `known`, if any): a write done, from its tree as observed now; an export
/// made, from its record (AIP-155: its destination is there now, which a
/// fresh plan would refuse); one that did not complete, failed. None: plan
/// it (a fresh write, or one owed more steps).
pub fn answered_before<T>(
    (trees, recording): (&Trees, &impl Recording),
    (request_id, known): (&str, Option<&library_checkout::Known>),
    parent: &str,
    notices: &mut Vec<v1::Notice>,
) -> Option<Result<Wrote<T>, StationError>> {
    let done = |etag: String, at: String, source: String, notices: Vec<v1::Notice>| Wrote {
        tree: String::new(),
        answer: None,
        applied: true,
        etag,
        at,
        parent: parent.to_string(),
        notices,
        source,
    };
    if let Some(known) = known {
        match known.end {
            End::Done => {
                let (etag, at) = done_before(&trees.seen, known, recording);
                return Some(Ok(done(etag, at, String::new(), std::mem::take(notices))));
            }
            End::Superseded => {
                // An outside change overtook it (step 10c U13): its retry
                // is refused stale, and performs nothing.
                return Some(Err(superseded(&trees.seen, known, recording)));
            }
            End::Failed => {
                return Some(Err(StationError::Failed {
                    detail: format!("the write {request_id} was tried before and did not complete"),
                }));
            }
            End::Pending { .. } => return None,
        }
    }
    let exported = (!request_id.is_empty())
        .then(|| recording.exported(request_id))
        .flatten()?;
    Some(Ok(done(
        String::new(),
        exported.destination,
        exported.source,
        std::mem::take(notices),
    )))
}

/// The refusal of a retry whose intent was superseded (step 10c U13,
/// protos.md §1.3): `PlanStale` of its first step's path, `expected` what
/// the intent was planned on and `found` what its tree holds there now.
fn superseded(
    seen: &[(Site, Observed)],
    known: &library_checkout::Known,
    recording: &impl Recording,
) -> StationError {
    let step = known.intent.steps.first();
    let path = step.map(step_path).unwrap_or_default();
    let decided = step.map(planned_on).unwrap_or_default();
    let now = seen
        .iter()
        .find(|(_, observed)| observed.tree.root().value.to_vec() == known.root)
        .map(|(_, observed)| recording.held(&observed.tree).etag_at(&path))
        .unwrap_or_default();
    StationError::Refused(LibraryTreeRejection::PlanStale {
        path,
        expected: decided,
        found: now,
    })
}

/// The token and the place of the path a write already done changed (its
/// retry's answer): from its tree as observed now.
pub fn done_before(
    seen: &[(Site, Observed)],
    known: &library_checkout::Known,
    recording: &impl Recording,
) -> (String, String) {
    let landing = seen
        .iter()
        .find(|(_, observed)| observed.tree.root().value.to_vec() == known.root);
    landing.map_or_else(Default::default, |(site, observed)| {
        let path = known
            .intent
            .steps
            .first()
            .map(step_path)
            .unwrap_or_default();
        let etag = recording.held(&observed.tree).etag_at(&path);
        (etag, format!("{}/{path}", site.tree()))
    })
}
