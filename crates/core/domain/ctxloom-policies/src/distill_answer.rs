//! The distill-answer policy: a distill run's answer, addressed to the file it
//! replaces (`DistillAnswered`), is intended on the library tree as a replacement
//! of that file.
//!
//! The policy RECORDS the intent on the tree: `ReplaceFile`, judged fresh against
//! the content id the file had at the ask (`base_oid`), so a form edited by hand
//! meanwhile is refused stale (`PlanStale`) and the form that is there survives.
//! WRITING the file is the runner client's (owner ruling Q2): it reads the
//! answer on the run, writes the file, and the tree's own observation records
//! what is there. Its command is keyed by the kernel from this policy's `NAME`
//! and the event, so a redelivery intends nothing twice. An answer addressed to
//! no tree or path (the ask could not name them) intends nothing.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use library_tree::{tree_root, Evidence, LibraryAggregate, ReplaceFile};
use runs::{DistillAnswered, RunAggregate, RunEvent};

/// `DistillAnswered` on a distill run → `ReplaceFile` on the library tree.
pub(crate) struct DistillAnswer;

impl Policy for DistillAnswer {
    const NAME: &'static str = "ctxloom-policies::distill_answer";
    type Source = RunAggregate;
    type Target = LibraryAggregate;

    fn on_event(
        &self,
        event: &Any,
        _ctx: &PolicyContext,
    ) -> Result<Option<Commands<LibraryAggregate>>, Report> {
        let RunEvent::DistillAnswered(answered) =
            RunEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(replacement(&answered).map(|(to, replace)| Commands::none().to(to, replace)))
    }
}

/// The tree's stream and the replacement `answered` intends; none when it names
/// no tree or no path.
fn replacement(answered: &DistillAnswered) -> Option<(Uuid, ReplaceFile)> {
    if answered.tree.is_empty() || answered.path.is_empty() {
        return None;
    }
    Some((
        tree_root(&answered.tree),
        ReplaceFile {
            name: answered.tree.clone(),
            verb: format!("{} distill", answered.kind),
            path: answered.path.clone(),
            new_oid: answered.content_oid.clone(),
            evidence: Evidence {
                tree_reads: true,
                plan_rejection: None,
                builtin: false,
            },
            foreign: false,
            base_oid: answered.base_oid.clone(),
        },
    ))
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(DistillAnswer)
        .expect("the distill-answer policy registers once");
}

#[cfg(test)]
#[path = "distill_answer.test.rs"]
mod tests;
