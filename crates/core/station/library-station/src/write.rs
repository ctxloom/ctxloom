//! A write served whole, in a station's words: its request id looked up
//! (a retry answers as it was applied, or finishes from the step it got to),
//! its use case planned over the recording library, and then either the
//! tree outside ctxloom's trees put in (an export), a preview answered, or
//! the one step intended, made and recorded ([`Pipeline::carry_out`]). The
//! daemon calls this in process, beside the project resolution and the trees'
//! observation it does for its callers.
//!
//! The caller's flags pass through as their own type, `F`: the station never
//! names them.

use daemon_proto::v1;
use library_application::{AppError, Library, Outcome};
use library_checkout::End;
use library_tree::RecordBundleExported;

use crate::answered::{answered_before, export_source, Wrote};
use crate::pipeline::{landing_of, Pipeline};
use crate::plan::{planned, tree_holding, write_outside, Outside, Reading};
use crate::recording::Recording;
use crate::writes::{self, step_book};
use crate::{StationError, StationNotice, Trees};

/// What a write is asked: the request it answers, the etag its preview
/// named, the verb its intent is recorded under, and whether it is only a
/// preview. `bundle` is the bundle an export names (the caller resolves its
/// name), which the export's record is kept under.
pub struct WriteAsk<'a, F> {
    pub request_id: &'a str,
    pub etag: &'a str,
    pub verb: &'a str,
    pub validate_only: bool,
    pub bundle: String,
    pub flags: &'a F,
}

/// Where a write is made: the pipeline over the record and the files, the
/// library it plans over, the parent its resources are named under, and the
/// trees observed for it.
pub struct WriteSite<'a, R: Recording> {
    pub pipeline: &'a Pipeline<'a, R>,
    pub reading: Reading<'a>,
    pub parent: &'a str,
    pub trees: &'a Trees,
}

/// A notice as the wire carries it: its code, its flattened args and its text.
pub fn notice_of(notice: &dyn coded_diagnostic::Diagnostic, text: String) -> v1::Notice {
    v1::Notice {
        code: notice.code().to_string(),
        args: crate::error::flat_args(notice)
            .into_iter()
            .map(|(name, value)| v1::NeedArg { name, value })
            .collect(),
        text,
    }
}

/// The notice of a station's own: a path kept in the trash.
pub fn station_notice(notice: &StationNotice) -> v1::Notice {
    notice_of(notice, notice.to_string())
}

/// Serve the write `ask`, its use case `plan` (given whether it is to apply:
/// false for a preview). `as_error` says a use case's own failure as the
/// station's error (the caller's classification of it).
pub async fn write<F, T, R: Recording>(
    site: &WriteSite<'_, R>,
    ask: &WriteAsk<'_, F>,
    plan: impl Fn(&Library, &F, bool) -> Outcome<T>,
    as_error: &(dyn Fn(&AppError) -> StationError + Sync),
) -> Result<Wrote<T>, StationError> {
    let recording = site.pipeline.recording;
    let mut notices: Vec<v1::Notice> = site.trees.notices.iter().map(station_notice).collect();
    let request_id = ask.request_id;
    let known = (!request_id.is_empty())
        .then(|| recording.known(request_id))
        .flatten();
    if let Some(before) = answered_before(
        (site.trees, recording),
        (request_id, known.as_ref()),
        site.parent,
        &mut notices,
    ) {
        return before;
    }
    let apply = !ask.validate_only;
    let (answer, shaped, outside) = {
        let planned = planned(site.reading, ask.flags, apply, &plan)?;
        for said in &planned.outcome.notices {
            notices.push(notice_of(said, said.to_string()));
        }
        let answer = planned.outcome.result.map_err(|error| as_error(&error));
        (answer, planned.shaped, planned.outside)
    };
    let answer = answer?;
    let shaped = shaped.map_err(StationError::Refused)?;
    if let Some(outside) = outside {
        let destination = outside.0.clone();
        let wrote = made_outside(site, apply, outside, (answer, notices), as_error)?;
        if apply && !request_id.is_empty() {
            record_export(site, ask, &destination).await?;
        }
        if apply {
            // Made and recorded, not yet answered: the kill point every
            // write's retry is forced at.
            (site.pipeline.dies_at)("done");
        }
        return Ok(wrote);
    }
    let Some(shaped) = shaped else {
        // A preview, or a write that changes nothing: nothing to intend.
        return Ok(Wrote {
            tree: String::new(),
            answer: Some(answer),
            applied: false,
            etag: String::new(),
            at: String::new(),
            parent: site.parent.to_string(),
            notices,
            source: String::new(),
        });
    };
    let landing =
        landing_of(&site.trees.seen, shaped.lands).ok_or_else(|| StationError::Failed {
            detail: "the tree this write lands in was not observed".to_string(),
        })?;
    let path = shaped.shape.path().to_string();
    let at = format!("{}/{path}", landing.site.tree());
    if !apply {
        return Ok(Wrote {
            tree: landing.observed.tree.to_string(),
            answer: Some(answer),
            applied: false,
            etag: shaped.shape.etag(),
            at,
            parent: site.parent.to_string(),
            notices,
            source: String::new(),
        });
    }
    let pending = known.as_ref().and_then(|known| match known.end {
        End::Pending { done } => Some((done, known.intent.steps.clone())),
        _ => None,
    });
    let (etag, trashed) = site
        .pipeline
        .carry_out(
            &landing,
            (ask.verb, ask.etag),
            &shaped,
            (request_id, pending),
        )
        .await?;
    notices.extend(trashed.iter().map(station_notice));
    Ok(Wrote {
        tree: landing.observed.tree.to_string(),
        answer: Some(answer),
        applied: true,
        etag,
        at,
        parent: site.parent.to_string(),
        notices,
        source: String::new(),
    })
}

/// A write that is a tree outside ctxloom's trees (D2's EXCEPTION): no step
/// of any tree's stream; made, on an apply, by the user files' staged
/// NOREPLACE put, whole or not at all.
fn made_outside<T, R: Recording>(
    site: &WriteSite<'_, R>,
    apply: bool,
    (dir, files): Outside,
    (answer, notices): (T, Vec<v1::Notice>),
    as_error: &(dyn Fn(&AppError) -> StationError + Sync),
) -> Result<Wrote<T>, StationError> {
    if apply {
        write_outside(site.reading, &dir, &files)?.map_err(|error| as_error(&error))?;
    }
    Ok(Wrote {
        tree: String::new(),
        answer: Some(answer),
        applied: apply,
        etag: String::new(),
        at: dir,
        parent: site.parent.to_string(),
        notices,
        source: String::new(),
    })
}

/// The export made into `destination` recorded on its SOURCE tree's stream
/// (AIP-155), keyed by its request id: the observed tree whose library holds
/// the bundle's manifest (the checkout's first).
async fn record_export<F, R: Recording>(
    site: &WriteSite<'_, R>,
    ask: &WriteAsk<'_, F>,
    destination: &str,
) -> Result<(), StationError> {
    let manifest = format!("{}/{}/bundle.yaml", writes::BUNDLES, ask.bundle);
    let Some((source, observed)) =
        tree_holding(site.trees, site.pipeline.scanner.as_ref(), &manifest)
    else {
        return Ok(());
    };
    let fact = RecordBundleExported {
        request_id: ask.request_id.to_string(),
        bundle: ask.bundle.clone(),
        source: export_source(source.tree(), &manifest),
        destination: destination.to_string(),
    };
    site.pipeline
        .recording
        .send(step_book(
            &observed.tree,
            &fact,
            &format!("export:{}", ask.request_id),
        ))
        .await
        .map(|_| ())
        .map_err(StationError::failed)
}

#[cfg(test)]
#[path = "write.test.rs"]
mod tests;
