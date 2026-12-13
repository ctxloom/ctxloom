//! The write pipeline's steps as a station performs them, over the
//! [`Recording`] port: a step's command is intended, its one atomic operation
//! made, the tree read back, and the step recorded done (or failed). The
//! daemon calls this in process; a runner or the site station will call it
//! beside its own files.
//!
//! The version control's revision is evidence, never the decision: a step
//! made on disk is recorded done with no revision when the version control
//! fails, and the failure is said.

use std::sync::Arc;

use ctxloom_ports::{Commit, Destination, Left, LibraryScanner, LibraryVcs, Operated, Operations};
use library_checkout::End;
use library_tree::{
    Evidence, LibraryTreeRejection, RecordStepDone, RecordStepFailed, Step, TreeName,
};

use crate::recording::Recording;
use crate::writes::{self, Lands};
use crate::{Observed, Site, StationError, StationNotice};

/// The tree a write lands in, as it was observed.
pub struct Landing<'a> {
    pub site: &'a Site,
    pub observed: &'a Observed,
}

/// The write a step is of: its tree's stream, its directory, its request.
pub struct Made<'a> {
    pub tree: &'a TreeName,
    pub dir: &'a str,
    pub request_id: &'a str,
}

/// A recording port's failure, in the station's words.
fn read_failed(error: crate::ReadError) -> StationError {
    match error {
        crate::ReadError::Failed(failure) => StationError::diagnosed(failure.as_ref()),
    }
}

/// The request id as the command id's bytes: the client's UUID, or (a
/// client that named none) one minted for this call alone.
pub fn request_bytes(request_id: &str) -> Result<[u8; 16], StationError> {
    Ok(sessions::request_id(request_id)
        .map_err(StationError::RequestIdInvalid)?
        .into_bytes())
}

/// What a write that took paths into the trash to keep says: each path and
/// the slot it is kept in, as the tree shows them (the tree directory's own
/// name first, `.ctxloom/...`): a lone trash's, and each of a sequence's that
/// purges no slot of its own (`clean`'s); none for any other step.
pub fn trashed_notice(tree: &str, shape: &writes::Shape, made_under: &str) -> Vec<StationNotice> {
    let kept: Vec<&str> = match shape {
        writes::Shape::Trash { path, .. } => vec![path.as_str()],
        writes::Shape::Sequence(steps) if !steps.contains(&writes::Shape::Purge) => steps
            .iter()
            .filter_map(|step| match step {
                writes::Shape::Trash { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let base = tree
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    kept.into_iter()
        .map(|path| StationNotice::Trashed {
            path: format!("{base}/{path}"),
            slot: format!("{base}/state/trash/{made_under}/"),
        })
        .collect()
}

/// Why an operation made no change, as the domain refuses it: something at
/// the path it creates (`ResourceExists`, NOREPLACE), or nothing at the path
/// it takes (`NoSuchResource`), or content there other than the plan read
/// (`PlanStale`: the file was left as it is). None when it is made.
pub fn not_made(operated: Operated) -> Option<StationError> {
    let rejection = match operated {
        Operated::Done => return None,
        Operated::Exists { path } => LibraryTreeRejection::ResourceExists { path },
        Operated::Missing { path } => LibraryTreeRejection::NoSuchResource { path },
        Operated::Stale {
            path,
            expected,
            found,
        } => LibraryTreeRejection::PlanStale {
            path,
            expected,
            found,
        },
    };
    Some(StationError::Refused(rejection))
}

/// The change `step` of the write `request_id` is, for the version control:
/// its verb and the paths it wrote, took away or moved, below the tree.
fn commit_of(request_id: &str, step: &Step) -> ctxloom_ports::Commit {
    let mut paths = Vec::new();
    let mut verb = String::new();
    if let Some(replace) = &step.replace {
        verb.clone_from(&replace.verb);
        paths.push(replace.path.clone());
    }
    if let Some(create) = &step.create {
        verb.clone_from(&create.verb);
        paths.extend(
            create
                .entries
                .iter()
                .map(|entry| format!("{}/{}", create.path.trim_end_matches('/'), entry.path)),
        );
    }
    if let Some(trash) = &step.trash {
        verb.clone_from(&trash.verb);
        paths.push(trash.path.clone());
    }
    if let Some(moved) = &step.r#move {
        verb.clone_from(&moved.verb);
        paths.push(moved.from.clone());
        if moved.to_tree.is_empty() {
            paths.push(moved.to.clone());
        }
    }
    ctxloom_ports::Commit {
        request_id: request_id.to_string(),
        run: None,
        subject: verb,
        paths,
    }
}

/// The etag of what a recorded step was planned on.
pub fn planned_on(step: &library_tree::Step) -> String {
    if let Some(replace) = &step.replace {
        return library_tree::etag_of(&[library_tree::DirtyPath {
            path: replace.path.clone(),
            oid: replace.base_oid.clone(),
        }]);
    }
    if let Some(trash) = &step.trash {
        return library_tree::etag_of(&trash.bases);
    }
    step.r#move
        .as_ref()
        .map(|moved| library_tree::etag_of(&moved.bases))
        .unwrap_or_default()
}

/// The path a recorded step changes.
pub fn step_path(step: &library_tree::Step) -> String {
    if let Some(replace) = &step.replace {
        return replace.path.clone();
    }
    if let Some(create) = &step.create {
        return create.path.clone();
    }
    if let Some(trash) = &step.trash {
        return trash.path.clone();
    }
    if let Some(purged) = &step.purge {
        return format!("{}/{}", ctxloom_ports::TRASH_DIR, purged.request_id);
    }
    step.r#move
        .as_ref()
        .map(|moved| moved.from.clone())
        .unwrap_or_default()
}

/// What a step left, as the version control records it: in its own tree (each path with the
/// content id and executable bit the PLAN gave it, or gone), and, for a move into another tree,
/// in that tree too. A file the plan says nothing of the mode of (a move's) is None and keeps
/// the mode of the path it came from in the revision being replaced.
fn lefts_of(
    request_id: &str,
    step: &Step,
    shape: Option<&crate::writes::Shape>,
) -> (Vec<Left>, Option<Destination>) {
    use crate::writes::Shape;
    let gone = |path: String| Left {
        path,
        oid: String::new(),
        executable: None,
        like: None,
    };
    let under = |dir: &str, files: Vec<(String, String)>| -> Vec<(String, String)> {
        if files.is_empty() {
            vec![(dir.to_string(), String::new())]
        } else {
            files
        }
    };
    if let Some(replace) = &step.replace {
        let executable = match shape {
            Some(Shape::Replace { executable, .. }) => Some(*executable),
            _ => None,
        };
        let left = Left {
            path: replace.path.clone(),
            oid: replace.new_oid.clone(),
            executable,
            like: None,
        };
        return (vec![left], None);
    }
    if let Some(create) = &step.create {
        let puts: &[ctxloom_ports::Put] = match shape {
            Some(Shape::Create { files, .. }) => files,
            _ => &[],
        };
        let left = create
            .entries
            .iter()
            .map(|entry| {
                let path = if create.path.is_empty() {
                    entry.path.clone()
                } else {
                    format!("{}/{}", create.path, entry.path)
                };
                Left {
                    executable: puts
                        .iter()
                        .find(|put| put.path == entry.path)
                        .map(|put| put.executable),
                    path,
                    oid: entry.oid.clone(),
                    like: None,
                }
            })
            .collect();
        return (left, None);
    }
    if let Some(trash) = &step.trash {
        let files: Vec<(String, String)> = trash
            .bases
            .iter()
            .map(|base| (base.path.clone(), base.oid.clone()))
            .collect();
        let left = under(&trash.path, files)
            .into_iter()
            .map(|(path, _)| gone(path))
            .collect();
        return (left, None);
    }
    if let Some(moved) = &step.r#move {
        let files: Vec<(String, String)> = moved
            .bases
            .iter()
            .map(|base| (base.path.clone(), base.oid.clone()))
            .collect();
        let files = under(&moved.from, files);
        let arrived = |(path, oid): &(String, String)| Left {
            path: format!("{}{}", moved.to, &path[moved.from.len()..]),
            oid: oid.clone(),
            executable: None,
            like: Some(path.clone()),
        };
        let source = files.iter().map(|(path, _)| gone(path.clone())).collect();
        if moved.to_tree.is_empty() {
            let mut left: Vec<Left> = files.iter().map(|(path, _)| gone(path.clone())).collect();
            left.extend(files.iter().map(arrived));
            return (left, None);
        }
        let destination = Destination {
            tree: moved.to_tree.clone(),
            change: Commit {
                request_id: request_id.to_string(),
                run: None,
                subject: moved.verb.clone(),
                paths: files.iter().map(|file| arrived(file).path).collect(),
            },
            left: files.iter().map(arrived).collect(),
        };
        return (source, Some(destination));
    }
    (Vec::new(), None)
}

/// The observed tree a write landing `lands` changes: the content's is the
/// project's checkout (else the home's), a layer's its scope's.
pub fn landing_of(seen: &[(Site, Observed)], lands: Lands) -> Option<Landing<'_>> {
    let checkout = || {
        seen.iter()
            .find(|(site, _)| matches!(site, Site::Checkout { .. }))
    };
    let home = || {
        seen.iter()
            .find(|(site, _)| matches!(site, Site::Home { .. }))
    };
    let found = match lands {
        Lands::Content => checkout().or_else(home),
        Lands::Layer(writes::Scope::Project) => checkout(),
        Lands::Layer(writes::Scope::Home) => home(),
    };
    found.map(|(site, observed)| Landing { site, observed })
}

/// A station's write pipeline, over what it records through and the files it
/// reads back with.
pub struct Pipeline<'a, R: Recording> {
    pub recording: &'a R,
    pub scanner: Arc<dyn LibraryScanner>,
    /// The atomic operations a step is made through; none, no write is made.
    pub operations: Option<Arc<dyn Operations>>,
    /// The version control a step is recorded as a revision in; none, no
    /// revision is recorded.
    pub vcs: Option<Arc<dyn LibraryVcs>>,
    /// The test-support kill point a step reaches, told its word.
    pub dies_at: &'a (dyn Fn(&str) + Send + Sync),
    /// One line of the station's log.
    pub say: &'a (dyn Fn(&str) + Send + Sync),
}

impl<R: Recording> Pipeline<'_, R> {
    /// The write `shaped` intended under `request_id` (unless its intent is
    /// recorded already: `pending`, the step it got to and its recorded
    /// steps), made one step at a time from the first not done, each step one
    /// atomic operation recorded done (a sequence resumed on a retry where it
    /// stopped): the path's new token, and, for a lone step that took a path
    /// into the trash, the notice of where it is kept.
    pub async fn carry_out(
        &self,
        landing: &Landing<'_>,
        (verb, etag): (&str, &str),
        shaped: &writes::Shaped,
        (request_id, pending): (&str, Option<(u32, Vec<Step>)>),
    ) -> Result<(String, Vec<StationNotice>), StationError> {
        let path = shaped.shape.path().to_string();
        let evidence = Evidence {
            tree_reads: true,
            plan_rejection: None,
            builtin: false,
            writer: String::new(),
        };
        let id = request_bytes(request_id)?;
        let request_id = uuid::Uuid::from_bytes(id).to_string();
        // A retry's plan reads the tree as the earlier try left it, so only
        // a fresh write is held to the etag its preview named.
        if pending.is_none() && !etag.is_empty() && etag != shaped.shape.etag() {
            return Err(StationError::Refused(LibraryTreeRejection::PlanStale {
                path,
                expected: etag.to_string(),
                found: shaped.shape.etag(),
            }));
        }
        // The tree is this write's from its intent to its last step.
        let _held = self.hold(landing.site.tree())?;
        let intended = writes::intent_of(
            &landing.observed.tree.to_string(),
            verb,
            &shaped.shape,
            evidence,
            &request_id,
        );
        let (start, steps) = match pending {
            Some((done, steps)) => {
                self.resume(&landing.observed.tree, &request_id, &steps)
                    .await?;
                (done, steps)
            }
            None => {
                self.send_intent(&landing.observed.tree, &intended, id)
                    .await?;
                let done = self
                    .recording
                    .known(&request_id)
                    .and_then(|known| match known.end {
                        End::Pending { done } => Some(done),
                        _ => None,
                    })
                    .unwrap_or(0);
                (done, intended.steps(&request_id))
            }
        };
        (self.dies_at)("intended");
        let tree = &landing.observed.tree;
        let operations = self
            .operations
            .as_ref()
            .ok_or_else(|| StationError::Failed {
                detail: "this daemon makes no library write".to_string(),
            })?;
        for (at, step) in steps.iter().enumerate().skip(start as usize) {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            let step_of = Made {
                tree,
                dir: landing.site.tree(),
                request_id: &request_id,
            };
            self.make_step(&step_of, operations.as_ref(), (at, step), &shaped.shape)
                .await?;
        }
        let notices = trashed_notice(landing.site.tree(), &shaped.shape, &request_id);
        (self.dies_at)("done");
        Ok((self.recording.held(tree).etag_at(&path), notices))
    }

    /// The write lock of the tree at `dir`, taken for a whole write and let
    /// go when the guard drops. A station that makes no write holds none.
    pub fn hold(&self, dir: &str) -> Result<ctxloom_ports::WriteHold, StationError> {
        let operations = self
            .operations
            .as_ref()
            .ok_or_else(|| StationError::Failed {
                detail: "this daemon makes no library write".to_string(),
            })?;
        operations
            .hold(dir)
            .map_err(|failure| StationError::diagnosed(failure.as_ref()))
    }

    /// The pending intent `request_id` of `tree` (its recorded `steps`)
    /// taken up by this writer's generation before its retry goes on. A
    /// resume that lost the race to an abandon is no resume: the intent was
    /// superseded, the retry is refused stale and replans.
    pub async fn resume(
        &self,
        tree: &TreeName,
        request_id: &str,
        steps: &[Step],
    ) -> Result<(), StationError> {
        let held = self
            .recording
            .resume(tree, request_id)
            .await
            .map_err(read_failed)?;
        if held {
            Ok(())
        } else {
            Err(self.superseded(tree, steps))
        }
    }

    /// The refusal of a retry whose intent was superseded: `PlanStale` of its
    /// first step's path, `expected` what the intent was planned on and
    /// `found` what the tree holds there now.
    fn superseded(&self, tree: &TreeName, steps: &[Step]) -> StationError {
        let step = steps.first();
        let path = step.map(step_path).unwrap_or_default();
        StationError::Refused(LibraryTreeRejection::PlanStale {
            expected: step.map(planned_on).unwrap_or_default(),
            found: self.recording.held(tree).etag_at(&path),
            path,
        })
    }

    /// `intended` sent to `tree`. A path another request's intent still
    /// covers (`PathPending`) is held against it only if that intent's writer
    /// is alive: one a daemon that is gone left (recorded before this daemon
    /// began, the daemon being the one writer) is decided abandoned,
    /// superseded by a recorded fact naming this request, and the intent sent
    /// again; each such decision frees one more intent, so this ends.
    pub async fn send_intent(
        &self,
        tree: &TreeName,
        intended: &writes::Intended,
        id: [u8; 16],
    ) -> Result<(), StationError> {
        let request_id = uuid::Uuid::from_bytes(id).to_string();
        let intended = intended.clone().by_writer(self.recording.generation());
        // Each decision frees one pending intent, so the tree's pending ones
        // and one more send are all there can be; a read model and an
        // aggregate that disagree end here, refused.
        let mut sends = self.recording.pending(tree) + 1;
        loop {
            let book = writes::command_book(tree, &intended, id);
            let failure = match self.recording.send(book).await {
                Ok(_) => return Ok(()),
                Err(failure) => failure,
            };
            let angzarr_embedded::Failure::Rejected(rejected) = failure else {
                return Err(StationError::failed(failure));
            };
            let left = rejected
                .rejection::<angzarr_embedded::markup::TypedRefusal>()
                .and_then(|typed| LibraryTreeRejection::try_from(typed).ok())
                .and_then(|why| match why {
                    LibraryTreeRejection::PathPending { request_id, .. } => Some(request_id),
                    _ => None,
                })
                .filter(|pending| self.recording.abandoned(tree, pending));
            sends = sends.saturating_sub(1);
            let Some(left) = left.filter(|_| sends > 0) else {
                return Err(StationError::Rejected(Box::new(rejected)));
            };
            let superseded = self
                .recording
                .abandon(tree, &left, &request_id)
                .await
                .map_err(read_failed)?;
            // Its writer is live (the aggregate's word): it holds the path.
            if !superseded {
                return Err(StationError::Rejected(Box::new(rejected)));
            }
        }
    }

    /// The step `step` (number `at`) of the write `made` makes: its one
    /// atomic operation, its content the plan `planned`'s step for it, then
    /// what it left read back and recorded done. A step that cannot be made,
    /// or made nothing, is recorded failed (final).
    pub async fn make_step(
        &self,
        made: &Made<'_>,
        operations: &dyn ctxloom_ports::Operations,
        (at, step): (u32, &Step),
        planned: &writes::Shape,
    ) -> Result<(), StationError> {
        let request_id = made.request_id;
        // The plan's step for it (this call's plan: a fresh write's, or the
        // retry's re-plan of the tree as the earlier try left it).
        let shape = writes::content_for(step, planned);
        let Some(operation) = writes::operation_of(step, shape) else {
            let why = StationError::Failed {
                detail: format!(
                    "the write {request_id} cannot be resumed: its step {at} writes what the plan no longer holds"
                ),
            };
            self.step_failed(made.tree, request_id, at, &why).await?;
            return Err(why);
        };
        let operated = operations
            .operate(made.dir, request_id, &operation, &|point| {
                (self.dies_at)(point.word());
            })
            .map_err(|failure| StationError::diagnosed(failure.as_ref()));
        let refused = match operated {
            Ok(operated) => not_made(operated),
            Err(failure) => Some(failure),
        };
        if let Some(why) = refused {
            self.step_failed(made.tree, request_id, at, &why).await?;
            return Err(why);
        }
        (self.dies_at)("renamed");
        // Recorded as a revision before the step is recorded done, so the
        // record carries it: by the tree's own version control, adding only
        // this step's paths (none where the tree is under none). The revision
        // is evidence, never the decision: the file is made, so a version
        // control that fails (a lock held, a rebase under way) leaves the step
        // recorded with none, and the log says so.
        let (commit, revision_failed) = self.recorded(made, step, shape);
        let observed = writes::left_by(
            self.scanner.as_ref(),
            made.dir,
            &writes::expected_step(step, shape),
        )
        .map_err(|failure| StationError::diagnosed(failure.as_ref()))?;
        let fact = RecordStepDone {
            request_id: request_id.to_string(),
            step: at,
            observed,
            commit,
            revision_failed,
        };
        let key = format!("done:{request_id}:{at}");
        self.recording
            .send(writes::step_book(made.tree, &fact, &key))
            .await
            .map_err(StationError::failed)?;
        Ok(())
    }

    /// The step recorded as a revision by the version control, built from what the PLAN says it
    /// left (never from the live files, which another writer may have changed): the revision's id
    /// and the code of the refusal, as the step's done fact carries them. The revision is
    /// evidence, never the decision: a step made on disk is done whatever the version control
    /// says, so a refusal (another writer's bytes at a path, a head that moved) or a failure is
    /// said in the log and in the fact, and fails nothing. A tree that is no repository ctxloom
    /// owns answers no revision. A step's destination in another tree is recorded apart, and
    /// said in the log alone.
    fn recorded(
        &self,
        made: &Made<'_>,
        step: &Step,
        shape: Option<&crate::writes::Shape>,
    ) -> (String, String) {
        let request_id = made.request_id;
        let Some(vcs) = self.vcs.as_ref() else {
            return (String::new(), String::new());
        };
        let (left, destination) = lefts_of(request_id, step, shape);
        if left.is_empty() && destination.is_none() {
            return (String::new(), String::new());
        }
        let recorded = vcs.record(
            made.dir,
            &ctxloom_ports::Step {
                change: commit_of(request_id, step),
                left,
                destination,
            },
        );
        match recorded {
            Ok(recorded) => {
                match recorded.destination {
                    Ok(Some(revision)) => (self.say)(&format!(
                        "{request_id}: recorded in the destination tree as {}",
                        revision.as_str()
                    )),
                    Ok(None) => {}
                    Err(failure) => (self.say)(&format!(
                        "{request_id}: made, but not recorded in the destination tree ({}): {failure}",
                        failure.code()
                    )),
                }
                (
                    recorded
                        .revision
                        .map(|revision| revision.as_str().to_string())
                        .unwrap_or_default(),
                    String::new(),
                )
            }
            Err(failure) => {
                let code = failure.code().to_string();
                (self.say)(&format!(
                    "{request_id}: step was made but not recorded as a revision ({code}): {failure}"
                ));
                (String::new(), code)
            }
        }
    }

    /// The step `step` of the write `request_id` failed (final): recorded, so
    /// no intent stays owed.
    pub async fn step_failed(
        &self,
        tree: &TreeName,
        request_id: &str,
        step: u32,
        why: &StationError,
    ) -> Result<(), StationError> {
        let fact = RecordStepFailed {
            request_id: request_id.to_string(),
            step,
            ext_err_txt: format!("{why:?}"),
        };
        let key = format!("failed:{request_id}:{step}");
        self.recording
            .send(writes::step_book(tree, &fact, &key))
            .await
            .map(|_| ())
            .map_err(StationError::failed)
    }
}

#[cfg(test)]
#[path = "pipeline.test.rs"]
mod tests;
