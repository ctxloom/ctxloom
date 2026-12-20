//! A held model's own position, kept in its projection (decision 14.172): the marks committed
//! with its rows ARE where it is, so angzarr keeps no position for it and asks, in batches, and a
//! restart resumes from what its file says. [`Held`] answers angzarr's [`PositionKeeper`] from
//! the file, never from memory:
//!
//! - **`Positions`** says the last sequence the file holds a mark for on each stream asked;
//! - **`ListPositions`** lists every mark, a page at a time;
//! - **`Clear`** forgets named streams (their rows and marks, as a tombstone's fold deletes them)
//!   or every stream, before a rebuild hands them from their start.
//!
//! Every ask may carry the identity of the event store the positions are read from. A projection
//! stamped with another identity, or holding rows no store stamped, is cleared before it answers,
//! and its model with it: the history under its rows was replaced, so it refolds from the start.

use std::sync::Arc;

use angzarr_embedded::angzarr_ports::{tombstone, BoxFuture};
use angzarr_embedded::angzarr_proto::v1::{reason_args, AngzarrReason};
use angzarr_embedded::angzarr_router::cpb::{
    AdvanceRequest, AdvanceResponse, ClearRequest, ClearResponse, ListPositionsRequest,
    ListPositionsResponse, PositionsRequest, PositionsResponse, StreamPosition,
};
use angzarr_embedded::angzarr_router::error::{CodedError, GrpcCode};
use angzarr_embedded::angzarr_router::router::PositionKeeper;
use angzarr_embedded::v1::{Cover, EventBook, Sequence, Uuid};
use projection_ports::{Adopted, Commit, Op, Projection, ProjectionError, StreamMark};

use crate::{key, Guarded, Held, Key, Model, Seen};

/// How many positions a `ListPositions` page holds when the ask names no size.
const PAGE: usize = 500;

/// `failed` as the keeper's own failure: its code and its text args, which angzarr reports as
/// the projector's silence (it hands the projector nothing it cannot place).
fn unanswered(failed: &ProjectionError) -> CodedError {
    use coded_diagnostic::{Arg, Diagnostic as _};
    let args = failed
        .args()
        .into_iter()
        .filter_map(|(name, arg)| match arg {
            Arg::Str(value) => Some((name.to_string(), value)),
            _ => None,
        });
    CodedError::bug(failed.code(), args)
}

/// The refusal `ANGZARR_REASON_POSITION_MOVED` of `component` on `stream`: the next sequence the
/// caller read, and the one the projector holds. Its status is the one angzarr declares for the reason.
fn position_moved(component: &str, stream: &Cover, expected: u64, actual: u64) -> CodedError {
    CodedError {
        code: AngzarrReason::PositionMoved.as_str_name().to_string(),
        extras: [
            (reason_args::COMPONENT, component.to_string()),
            (reason_args::STREAM, stream_text(stream)),
            (reason_args::EXPECTED, expected.to_string()),
            (reason_args::ACTUAL, actual.to_string()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect(),
        errors: Vec::new(),
        grpc: GrpcCode::of_surface(AngzarrReason::PositionMoved.surface())
            .expect("POSITION_MOVED declares a status"),
    }
}

/// The stream a mark is of, as the fold tells streams apart.
fn key_of(mark: &StreamMark) -> Key {
    (mark.domain.clone(), mark.root.clone(), mark.edition.clone())
}

/// `mark` as the position angzarr is told: the last sequence applied, one before the next owed.
/// None for a mark that holds nothing applied.
fn position_of(mark: &StreamMark) -> Option<StreamPosition> {
    let applied = mark.next.checked_sub(1)?;
    Some(StreamPosition {
        stream: Some(Cover {
            aggregate: mark.domain.clone(),
            root: (!mark.root.is_empty()).then(|| Uuid {
                value: mark.root.clone().into(),
            }),
            edition: mark.edition.clone(),
        }),
        sequence: Some(Sequence::at(applied)),
    })
}

/// What an advance came to: recorded, or refused for the position the file holds.
enum Advanced {
    Recorded,
    Moved { expected: u64, actual: u64 },
}

/// The next sequence owed from the last one applied (none: nothing applied yet).
fn next_after(applied: Option<u64>) -> u64 {
    applied.map_or(0, |applied| applied + 1)
}

/// `stream` as a fault names it: `aggregate/root`, then `@edition` outside the main timeline.
fn stream_text(stream: &Cover) -> String {
    let root = stream
        .root
        .as_ref()
        .map(Uuid::to_string)
        .unwrap_or_default();
    match &stream.edition {
        Some(edition) => format!("{}/{root}@{edition}", stream.aggregate),
        None => format!("{}/{root}", stream.aggregate),
    }
}

impl<M: Model> Held<M> {
    /// The model's projection, which a model kept in memory does not have: it keeps no position
    /// of its own and is never asked.
    fn kept(&self) -> Result<&Arc<dyn Projection>, ProjectionError> {
        self.inner
            .store
            .as_ref()
            .ok_or_else(|| ProjectionError::Unavailable {
                projection: M::NAME.to_string(),
                ext_err_txt: "the model keeps no projection".to_string(),
            })
    }

    /// The projection stamped with the identity of the event store `under` an ask names, as the
    /// guard against a replaced store: one stamped with another identity, or holding rows no
    /// store stamped, is cleared and the model with it. No identity (a bus's tracker holds no
    /// store) leaves everything as it is.
    fn adopted(&self, under: Option<&Uuid>) -> Result<(), ProjectionError> {
        let (Some(store), projection) = (under, self.kept()?) else {
            return Ok(());
        };
        let mut guarded = self.guarded();
        if projection.adopt(&store.value)? == Adopted::Cleared {
            *guarded = Guarded::default();
            drop(guarded);
            Self::wake(&self.inner.following);
            Self::wake(&self.inner.revised);
        }
        Ok(())
    }

    /// The marks the projection holds, in a stable order: the positions it answers from.
    fn marks_in_order(&self) -> Result<Vec<StreamMark>, ProjectionError> {
        let mut marks = self.kept()?.marks()?;
        marks.sort_by_key(key_of);
        Ok(marks)
    }

    /// The positions of `streams`, asked under `under`.
    fn positions_of(
        &self,
        streams: &[Cover],
        under: Option<&Uuid>,
    ) -> Result<PositionsResponse, ProjectionError> {
        self.adopted(under)?;
        let marks = self.marks_in_order()?;
        let positions = streams
            .iter()
            .filter_map(|stream| {
                let wanted = key(stream);
                let mark = marks.iter().find(|mark| key_of(mark) == wanted)?;
                position_of(mark)
            })
            .collect();
        Ok(PositionsResponse { positions })
    }

    /// One page of every position, the page named by `request`'s token (the index of its first).
    fn positions_listed(
        &self,
        request: &ListPositionsRequest,
    ) -> Result<ListPositionsResponse, ProjectionError> {
        self.adopted(request.store.as_ref())?;
        let held: Vec<StreamPosition> = self
            .marks_in_order()?
            .iter()
            .filter_map(position_of)
            .collect();
        let from = request
            .page_token
            .parse::<usize>()
            .unwrap_or(0)
            .min(held.len());
        let size = match request.page_size {
            0 => PAGE,
            size => usize::try_from(size).unwrap_or(PAGE),
        };
        let to = from.saturating_add(size).min(held.len());
        Ok(ListPositionsResponse {
            positions: held[from..to].to_vec(),
            next_page_token: if to < held.len() {
                to.to_string()
            } else {
                String::new()
            },
        })
    }

    /// Everything forgotten: the projection emptied and the model with it.
    fn forgotten_all(&self) -> Result<(), ProjectionError> {
        let mut guarded = self.guarded();
        self.kept()?.clear()?;
        *guarded = Guarded::default();
        drop(guarded);
        Self::wake(&self.inner.following);
        Self::wake(&self.inner.revised);
        Ok(())
    }

    /// `ProjectorService.Advance` (decision 14.172, as amended): `request.past` recorded as applied
    /// on the stream without being handed, from the position `request.held` the caller read. At
    /// or past `past` the file holds nothing to change; at `held` the stream's mark moves to
    /// `past` in one commit that also carries any rows an earlier failed commit left unsettled,
    /// the rows themselves unchanged; anywhere else it is refused and nothing moves. The position
    /// compared is the file's mark, as `Positions` answers it.
    fn advanced(&self, request: &AdvanceRequest) -> Result<Advanced, ProjectionError> {
        self.adopted(request.store.as_ref())?;
        let stream = request.stream.clone().unwrap_or_default();
        let wanted = key(&stream);
        let past = request.past.as_ref().map_or(0, |at| at.sequence);
        let held = request.held.as_ref().map(|at| at.sequence);
        let mut guarded = self.guarded();
        let applied = self
            .kept()?
            .marks()?
            .iter()
            .find(|mark| key_of(mark) == wanted)
            .and_then(|mark| mark.next.checked_sub(1));
        if applied.is_some_and(|applied| applied >= past) {
            return Ok(Advanced::Recorded);
        }
        if applied != held {
            return Ok(Advanced::Moved {
                expected: next_after(held),
                actual: next_after(applied),
            });
        }
        let at = guarded.seen.get(&wanted).and_then(|seen| seen.at);
        let (domain, root, edition) = wanted.clone();
        let mut ops = guarded.model.row_changes();
        ops.shrink_to_fit();
        let commit = Commit {
            ops,
            mark: Some(StreamMark {
                domain,
                root,
                edition,
                next: past + 1,
                at: at.map(|at| (at.seconds, at.nanos)),
            }),
        };
        match self.kept()?.commit(commit) {
            Ok(()) => {
                guarded.model.rows_saved();
                guarded.unpersisted = None;
                guarded
                    .seen
                    .insert(wanted.clone(), Seen { next: past + 1, at });
                guarded.behind.remove(&wanted);
                drop(guarded);
                Self::wake(&self.inner.following);
                Ok(Advanced::Recorded)
            }
            Err(failed) => {
                guarded.unpersisted = Some(failed.to_string());
                Err(failed)
            }
        }
    }

    /// `stream` forgotten as a purge forgets it: the model is handed a tombstone at where it is,
    /// so it drops the stream's rows, and the mark goes with the rows in one commit.
    fn forgotten(&self, stream: &Cover) -> Result<(), ProjectionError> {
        let wanted = key(stream);
        let mut guarded = self.guarded();
        let held = guarded.seen.get(&wanted).map(|seen| seen.next);
        let marked = self
            .kept()?
            .marks()?
            .iter()
            .any(|mark| key_of(mark) == wanted);
        let Some(next) = held.or(marked.then_some(0)) else {
            return Ok(());
        };
        let book = EventBook {
            cover: Some(stream.clone()),
            pages: vec![tombstone::page(next)],
            snapshot: None,
            next_sequence: Some(Sequence::at(next + 1)),
        };
        guarded
            .model
            .project(&book)
            .map_err(|failed| ProjectionError::Corrupt {
                projection: M::NAME.to_string(),
                ext_err_txt: failed.to_string(),
            })?;
        guarded.folds += 1;
        guarded.seen.remove(&wanted);
        guarded.behind.remove(&wanted);
        let mut ops = guarded.model.row_changes();
        ops.push(Op::Unmark {
            domain: wanted.0,
            root: wanted.1,
            edition: wanted.2,
        });
        match self.kept()?.commit(Commit { ops, mark: None }) {
            Ok(()) => {
                guarded.model.rows_saved();
                guarded.unpersisted = None;
                drop(guarded);
                Self::wake(&self.inner.following);
                Self::wake(&self.inner.revised);
                Ok(())
            }
            Err(failed) => {
                guarded.unpersisted = Some(failed.to_string());
                Err(failed)
            }
        }
    }
}

impl<M: Model> PositionKeeper for Held<M> {
    fn positions<'a>(
        &'a self,
        req: &'a PositionsRequest,
    ) -> BoxFuture<'a, Result<PositionsResponse, CodedError>> {
        let (streams, store) = (req.streams.clone(), req.store.clone());
        Box::pin(async move {
            self.off_worker(move |held| held.positions_of(&streams, store.as_ref()))
                .await
                .map_err(|failed| unanswered(&failed))
        })
    }

    fn list_positions<'a>(
        &'a self,
        req: &'a ListPositionsRequest,
    ) -> BoxFuture<'a, Result<ListPositionsResponse, CodedError>> {
        let request = req.clone();
        Box::pin(async move {
            self.off_worker(move |held| held.positions_listed(&request))
                .await
                .map_err(|failed| unanswered(&failed))
        })
    }

    fn clear<'a>(
        &'a self,
        req: &'a ClearRequest,
    ) -> BoxFuture<'a, Result<ClearResponse, CodedError>> {
        let request = req.clone();
        Box::pin(async move {
            self.off_worker(move |held| {
                held.adopted(request.store.as_ref())?;
                if request.all {
                    return held.forgotten_all();
                }
                request
                    .streams
                    .iter()
                    .try_for_each(|stream| held.forgotten(stream))
            })
            .await
            .map(|()| ClearResponse {})
            .map_err(|failed| unanswered(&failed))
        })
    }

    fn advance<'a>(
        &'a self,
        req: &'a AdvanceRequest,
    ) -> BoxFuture<'a, Result<AdvanceResponse, CodedError>> {
        let request = req.clone();
        Box::pin(async move {
            let stream = request.stream.clone().unwrap_or_default();
            match self
                .off_worker(move |held| held.advanced(&request))
                .await
                .map_err(|failed| unanswered(&failed))?
            {
                Advanced::Recorded => Ok(AdvanceResponse {}),
                Advanced::Moved { expected, actual } => {
                    Err(position_moved(M::NAME, &stream, expected, actual))
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "stored.test.rs"]
mod tests;
