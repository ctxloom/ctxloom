//! The daemon's destroy (slice 2 step 6, owner 2026-11-12): `DeleteSession`
//! (`session remove`) and `SweepSessions` (`session remove --older-than`), run INSIDE the
//! daemon, the one owner of the store (T1, ruling 131), so no client opens
//! the store to destroy a session.
//!
//! A removal is a T28 sequence on the SESSION's own stream (O2, step 10b U9;
//! ruling "Homes"): the domain's `RemoveSession`, its command id the request
//! id, decided on the
//! evidence gathered here ([`sessions::removal_refused`], the one judgement
//! a preview shares) and recorded as `SessionRemovalIntended` with its
//! steps ([`sessions::RemovalStep`]); then each step carried out and
//! recorded done (`RecordRemovalStepDone`): the worktrees (reclaim's, made
//! just before the intent, so recorded done at once), the directory and
//! its lock beside it renamed into the ctxloom home's `state/trash/<request id>/`
//! ([`Places::operations`]), the trash slot removed, and LAST the streams
//! purged, which destroys the stream the record is on, so that step is not
//! recorded: the stream's tombstone is the record that it is done. A retry of
//! a removal still open resumes it at the first step not done, never judged
//! again; one done is answered applied from the store's facts (its stream
//! closed).
//!
//! A removal is reclaim-application's [`reclaim_application::remove`], the
//! one safe order both verbs share: the session's scratch worktrees
//! classified first, the whole removal refused if one is not safe, else the
//! worktrees removed, then the session destroyed. What it takes is
//! [`Removing`], over the session index the daemon keeps warm, the daemon's
//! one store ([`Purges`]) and the session's own project ([`Places`]: its
//! files and lock, its worktrees, its configuration read from its
//! REGISTERED root). A refused removal answers [`v1::RemovalRefusal`],
//! which carries its plan, so the client says what was not done.

use crate::answered::Accepted as _;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use angzarr_embedded::v1::{Cover, DeliveryOutcome, Uuid};
use angzarr_embedded::{Failure, Payload, Timestamp};
use daemon_proto::v1;
use daemon_proto::Carries as _;
use isolation_application::{IsolationError, Report, Verdict as Worktree, WorktreeUse};
use reclaim_application::{
    parse_age, purge_cutoff, ReclaimError, Removals, SweepConfig, SweepRequest,
};
use run_ports::Edge;
use session_index::{Retained, Retention, SessionRecord, View};
use session_ports::{FileItem, SessionFiles};
use sessions::{ProjectName, SessionName, SessionRef, SESSION_DOMAIN};
use sessions_application::{
    AppError, Class, FilePlan, PlanItem, Refusal, Removal, RemoveRequest, State,
    DEFAULT_RETENTION_DAYS, REMOVE_VERB,
};

use crate::server::{invalid, Answer, Api, EVERY_PROJECT};
use daemon_api_contract::{ApiError, ApiRefusal};

/// The code of a prune's refusal of a session with a live run.
pub const PRUNE_LIVE_RUN: &str = "prune-live-run";

/// The code of a prune's refusal the session's own removal made.
pub const PRUNE_REFUSED: &str = "prune-refused";

/// A project's places a removal reaches, by its directory (the root's):
/// its sessions' files and locks, its scratch worktrees, its configuration.
pub trait Places: Send + Sync {
    /// The session directories of the project `project_id`, in the ctxloom
    /// home.
    fn files(&self, project_id: &str) -> Box<dyn SessionFiles + Send>;
    /// The id `project_id`'s directories are named by now
    /// (`session_ports::ProjectDirs`): its harp once they moved.
    fn dir_of(&self, project_id: &str) -> String;
    /// The ctxloom home: the tree a session's directory is trashed within,
    /// so the rename stays on the directory's own filesystem tree.
    fn home(&self) -> std::path::PathBuf;
    /// The scratch worktrees of the project `project_id` at `project_dir`
    /// (its checkouts are under ctxloom's home, by the id), git run in the
    /// caller's environment `env` (S7).
    fn worktrees(
        &self,
        project_dir: &str,
        project_id: &str,
        env: &[(String, String)],
    ) -> Box<dyn WorktreeUse + Send>;
    /// The configuration of the project registered at `root`, its
    /// overrides the caller's environment `env`.
    fn settings(&self, root: &str, env: &[(String, String)]) -> Box<dyn SweepConfig + Send>;
    /// Now: the retention's and the purge age's instant.
    fn now(&self) -> Timestamp;
    /// The atomic operations on a tree (the ctxloom home): a
    /// removal's trash, and the purge of its slot (O2).
    fn operations(&self) -> std::sync::Arc<dyn ctxloom_ports::Operations>;
}

/// A session's directory, relative to the ctxloom home
/// (`session_ports::session_dir` under it).
fn session_dir_rel(project_id: &str, harp: &str) -> String {
    rel_of(&session_ports::session_dir(Path::new(""), project_id, harp))
}

/// A session's lock, relative to the ctxloom home.
fn lock_rel(project_id: &str, harp: &str) -> String {
    rel_of(&session_ports::lock_path(Path::new(""), project_id, harp))
}

fn rel_of(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The daemon's one store, as a destroy purges a stream of it whole.
pub trait Purges: Send + Sync {
    /// Purge the stream `domain`/`root` at the head just read (retried on a
    /// conflict), announced: every read model registered on the stream hears
    /// its tombstone before this answers, and the caller feeds none; how many
    /// events it removed.
    fn purge<'a>(&'a self, domain: &'a str, root: Uuid) -> Answer<'a, u64>;
}

/// What a removal takes, for the sessions `records`: the daemon's warm
/// index, its one store and each session's own project.
pub(crate) struct Removing<'a, E> {
    api: &'a Api<E>,
    records: Vec<SessionRecord>,
    env: Vec<(String, String)>,
    /// The retention cutoff of each record's project, by its id: a
    /// transcript last active after it is kept.
    retention: BTreeMap<String, Timestamp>,
    /// The request's id (AIP-155), and whether each removal is keyed by it
    /// with its harp (a sweep's, `{request_id}:{harp}`) or by it alone.
    request_id: String,
    per_harp: bool,
}

impl<E: Edge + 'static> Removing<'_, E> {
    /// The record of `harp` of the project `project` names (any, when none).
    fn find(&self, project: Option<&str>, harp: &str) -> Result<SessionRecord, AppError> {
        self.records
            .iter()
            .find(|r| r.harp == harp && project.is_none_or(|id| r.project_id == id))
            .cloned()
            .ok_or_else(|| AppError::NoSession {
                harp: harp.to_string(),
            })
    }

    /// Before a destroy's purge (rulings 94, 98; D28 K3, M3): a purge emits
    /// no event, so each child `record` holds is closed and its owner
    /// forgets it first, each a keyed command through the core. A refusal
    /// (a child already destroyed holds no session) is passed over.
    async fn unlink(&self, record: &SessionRecord) -> Result<(), AppError> {
        let target = SessionRef {
            project_id: record.project_id.clone(),
            session: record.id.clone(),
        };
        let plan = session_policies::destroy(&target, record.owner.as_ref(), &record.children);
        let books: Vec<_> = plan
            .close
            .iter()
            .map(|keyed| keyed.book())
            .chain(plan.forget.iter().map(|keyed| keyed.book()))
            .collect();
        for book in books {
            match self.api.parts.edge.handle(book).await {
                Ok(_) | Err(Failure::Rejected(_)) => {}
                Err(other) => return Err(app_failed(&format!("{other:?}"))),
            }
        }
        Ok(())
    }

    /// Before a destroy's purge, end what is still live of `record` THROUGH
    /// THE KERNEL, so every registered model (the pending launches, the board)
    /// folds the end as it folds any other and no purge is left to
    /// hand-deliver it: each run of the session not ended is ended as the
    /// sweep ends a run whose holder is gone (`run_launcher::Reaper`: its open
    /// turns failed `runner-lost`, `RecordRunnerLost` or
    /// `RecordLaunchOrphaned`, which releases its lease, then its
    /// incarnation's end), each fact keyed by its run, so a retried or resumed
    /// removal's are DUPLICATES. A run already ended, or never enqueued, is
    /// passed over: a finished session's destroy is as it was. The daemon's
    /// loop ends the engine it hosts for such a run (`Daemon::hear`).
    async fn end_live_runs(&self, record: &SessionRecord) -> Result<(), AppError> {
        let live = self.open_runs(record).await?;
        run_launcher::Reaper::new(Arc::clone(&self.api.parts.edge))
            .reap(&live)
            .await
            .map(drop)
            .map_err(|e| app_failed(&e.to_string()))
    }

    /// The runs of `record` that were enqueued and never ended, each
    /// incarnation's run read from its own stream: a live session's. A run
    /// already ended, or never enqueued, is not one.
    async fn open_runs(
        &self,
        record: &SessionRecord,
    ) -> Result<Vec<run_launcher::LostRun>, AppError> {
        use angzarr_embedded::v1::event_page;
        let mut live = Vec::new();
        for incarnation in 1..=record.incarnation.max(1) {
            let run = runs::run_root(&record.id, incarnation);
            let cover = Cover {
                aggregate: runs::RUN_DOMAIN.to_string(),
                root: Some(run.clone()),
                edition: None,
            };
            let pages = self
                .api
                .parts
                .edge
                .events(&cover, 0)
                .await
                .map_err(|e| app_failed(&e.to_string()))?;
            let said = |suffix: &str| {
                pages.iter().any(|page| match &page.body {
                    Some(event_page::Body::Event(any)) => any.type_url.ends_with(suffix),
                    _ => false,
                })
            };
            if pages.is_empty() || said(".RunEnded") {
                continue;
            }
            live.push(run_launcher::LostRun {
                run,
                session: record.id.clone(),
                incarnation,
                harp: record.harp.clone(),
                project_dir: record.project_dir.clone(),
                started: said(".RunnerStartedRecorded"),
                ended: false,
            });
        }
        Ok(live)
    }

    /// Purge `record`'s streams (owner rulings 94, 94b, 98): its children
    /// closed and its owner told, its stream and each of its runs'
    /// (UUIDv5(session, 1..=n)) purged from the one store through the
    /// kernel, which hands each tombstone to every read model registered on
    /// the stream (`Purges`); how many events.
    async fn purge_streams(&self, record: &SessionRecord) -> Result<u64, AppError> {
        let session = uuid::Uuid::parse_str(&record.id)
            .map_err(|e| app_failed(&format!("the session id {}: {e}", record.id)))?;
        let mut roots = vec![(SESSION_DOMAIN, Uuid::from_bytes(session.into_bytes()))];
        for incarnation in 1..=record.incarnation.max(1) {
            roots.push((runs::RUN_DOMAIN, runs::run_root(&record.id, incarnation)));
        }
        self.end_live_runs(record).await?;
        self.unlink(record).await?;
        let mut destroyed = 0;
        for (domain, root) in &roots {
            destroyed += self
                .api
                .purges()
                .purge(domain, root.clone())
                .await
                .map_err(|e| app_failed(&e.to_string()))?;
        }
        Ok(destroyed)
    }

    /// The key of `harp`'s removal: the request's id, a sweep's with the
    /// harp (`{request_id}:{harp}`); a request with none, one of its own.
    fn removal_key(&self, harp: &str) -> String {
        let request = match self.request_id.as_str() {
            "" => uuid::Uuid::now_v7().to_string(),
            given => given.to_string(),
        };
        match self.per_harp {
            true => format!("removal:{request}:{harp}"),
            false => format!("removal:{request}"),
        }
    }

    /// Remove `record` (O2): the domain's `RemoveSession` sent under its
    /// removal's key, then each of its steps carried out and recorded done.
    /// A refusal is the removal's, said as it is today; a duplicate (its key
    /// intended before, its removal no longer open) was removed already.
    async fn removed(
        &self,
        record: &SessionRecord,
        files: &mut (dyn SessionFiles + Send),
        mut removal: Removal,
        (evidence, even_if_live): (sessions::RemovalEvidence, bool),
    ) -> Result<Removal, AppError> {
        let command = sessions::RemoveSession {
            harp: record.harp.clone(),
            even_if_live,
            evidence,
        };
        let key = self.removal_key(&record.harp);
        let book = sessions::keyed_book(session_cover(&record.id), &command, &key);
        match self.api.parts.edge.handle(book).await {
            Ok(answered) if answered.delivery() == DeliveryOutcome::Duplicate => {
                removal.applied = true;
                return Ok(removal);
            }
            Ok(_) => {}
            Err(Failure::Rejected(rejected)) => {
                removal.refusal = rejected
                    .rejection::<angzarr_embedded::markup::TypedRefusal>()
                    .and_then(|typed| sessions::SessionRejection::try_from(typed).ok())
                    .and_then(refusal_of);
                if removal.refusal.is_none() {
                    return Err(app_failed(&format!("{rejected:?}")));
                }
                return Ok(removal);
            }
            Err(other) => return Err(app_failed(&format!("{other:?}"))),
        }
        removal.files.bytes_freed = files.size(&record.harp).map_err(AppError::Files)?;
        let removing = Removed {
            request_id: removal_id(&key),
            session: record.id.clone(),
            project_id: record.project_id.clone(),
            project_dir: record.project_dir.clone(),
            harp: record.harp.clone(),
        };
        removal.events_destroyed = self
            .api
            .removal_steps(&removing, (Some(record), false), 0, self)
            .await?;
        removal.applied = true;
        Ok(removal)
    }
}

impl<E: Edge + 'static> Removals for Removing<'_, E> {
    async fn remove(&mut self, request: RemoveRequest) -> Result<Removal, AppError> {
        let record = self.find(request.project.as_deref(), &request.harp)?;
        let mut files = self.api.places().files(&record.project_id);
        let plan = plan(files.survey(&record.harp).map_err(AppError::Files)?);
        let last_active = files.last_active(&record.harp).map_err(AppError::Files)?;
        let lock = self
            .api
            .parts
            .states
            .state(&record.project_id, &record.harp);
        let now = self.api.places().now();
        let captured = self.api.last_captured(&record.id);
        let evidence = evidence(
            &record,
            lock,
            (last_active, captured),
            (now, self.retention.get(&record.project_id).copied()),
        );
        let removal = Removal {
            harp: record.harp.clone(),
            applied: false,
            files: plan,
            events_destroyed: 0,
            refusal: sessions::removal_refused(&evidence, request.even_if_live)
                .and_then(refusal_of),
            dead_letters: Vec::new(),
        };
        if removal.refusal.is_some() || !request.yes {
            return Ok(removal);
        }
        self.removed(
            &record,
            files.as_mut(),
            removal,
            (evidence, request.even_if_live),
        )
        .await
    }

    fn worktrees(
        &mut self,
        project: Option<&str>,
        harp: &str,
        apply: bool,
    ) -> Result<Report, IsolationError> {
        let Ok(record) = self.find(project, harp) else {
            return Err(IsolationError::NoSession {
                harp: harp.to_string(),
            });
        };
        self.api
            .places()
            .worktrees(&record.project_dir, &record.project_id, &self.env)
            .worktrees(Some(harp), apply)
    }
}

/// What removing a session destroys of its files: the whole directory, the
/// machine-written conversation (the engine's native history, and a
/// transcript an older ctxloom left) and everything else, each named by its
/// class.
fn plan(survey: Vec<FileItem>) -> FilePlan {
    let destroy = survey
        .into_iter()
        .map(|file| {
            let machine = file.rel.starts_with("transcripts/") || file.rel.starts_with("native/");
            PlanItem {
                path: file.path,
                rel: file.rel,
                class: if machine {
                    Class::Machine
                } else {
                    Class::Authored
                },
                bytes: file.bytes,
            }
        })
        .collect();
    FilePlan {
        destroy,
        bytes_freed: 0,
    }
}

/// Why `lock` does not prove its owner ended; empty for one that does.
// The domain reads this text only for evidence whose `ended` is false, so
// the `Ended` arm's empty text is unobservable: a mutant of it is equivalent.
#[cfg_attr(test, mutants::skip)]
fn not_ended_reason(lock: State) -> String {
    match lock {
        State::Ended => String::new(),
        State::Live => "its run is open: the owner is alive and running".to_string(),
        _ => "nothing on its record proves the owner ended".to_string(),
    }
}

/// What `record`'s removal is judged on (O2): its lock (`lock`, the
/// daemon's reading of it) as a verdict, its kept flag, and its transcript's
/// retention, from the newest of its engine's native history (`native`)
/// and its own capture, kept after `cutoff` (its project's; none known,
/// [`DEFAULT_RETENTION_DAYS`] before `now`). Its worktrees are reclaim's,
/// judged before it (none keeps it by the time it is sent).
fn evidence(
    record: &SessionRecord,
    lock: State,
    (native, captured): (Option<Timestamp>, Option<Timestamp>),
    (now, cutoff): (Timestamp, Option<Timestamp>),
) -> sessions::RemovalEvidence {
    let not_ended = not_ended_reason(lock);
    let last_active = [native, captured]
        .into_iter()
        .flatten()
        .max_by_key(|at| (at.seconds, at.nanos));
    let retention = Retention {
        cutoff: Some(cutoff.unwrap_or_else(|| default_cutoff(now))),
    };
    let (kept, retained) = match retention.retains(Some(record), last_active) {
        None => (false, String::new()),
        Some(Retained::Kept) => (true, String::new()),
        Some(Retained::Recent { ended }) => (
            false,
            match ended {
                Some(at) => format!("it ended {}", session_index::stamp::rfc3339(at)),
                None => "nothing records when it ended".to_string(),
            },
        ),
        Some(Retained::NoBound) => (false, "no retention is configured".to_string()),
    };
    sessions::RemovalEvidence {
        harp: record.harp.clone(),
        ended: lock == State::Ended,
        not_ended,
        kept,
        retained,
        spared: 0,
        skipped: 0,
    }
}

/// The removal's refusal `rejection` (the domain's judgement of its
/// evidence) in the words a person is told today (`session remove`'s
/// refusals); none for one that is not a removal's.
fn refusal_of(rejection: sessions::SessionRejection) -> Option<Refusal> {
    use sessions::SessionRejection as R;
    Some(match rejection {
        R::SessionLive { harp, reason } => Refusal::NotProvenDead {
            harp,
            reason,
            verb: REMOVE_VERB.to_string(),
        },
        R::SessionKept { harp } => Refusal::Kept { harp },
        R::WithinRetention { harp, detail } => Refusal::Retained { harp, detail },
        R::SessionLockHeld { harp, lock } => Refusal::LockHeld { harp, lock },
        _ => return None,
    })
}

/// The retention cutoff where none is configured: 30 days before `now`.
fn default_cutoff(now: Timestamp) -> Timestamp {
    session_index::stamp::days_before(now, DEFAULT_RETENTION_DAYS)
}

/// The configuration key of the transcript retention.
const RETENTION_KEY: &str = "session_transcript_retention";

/// The removal a key names, as the domain records it: its command's id.
fn removal_id(key: &str) -> String {
    let id = sessions::command_id(key);
    uuid::Uuid::from_slice(&id.value)
        .map(|id| id.to_string())
        .unwrap_or_default()
}

/// The stream of the session whose id is `session`.
fn session_cover(session: &str) -> Cover {
    Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(
            uuid::Uuid::parse_str(session)
                .unwrap_or_default()
                .into_bytes(),
        )),
        edition: None,
    }
}

/// A removal being carried out: its id (the domain's, its slot's name), its
/// session, its project and harp.
struct Removed {
    request_id: String,
    session: String,
    project_id: String,
    project_dir: String,
    harp: String,
}

impl<E: Edge + 'static> Api<E> {
    /// The projects' places a destroy reaches; wired by [`Api::destroying`].
    fn places(&self) -> &dyn Places {
        self.destroyers
            .as_ref()
            .map(|(places, _)| places.as_ref())
            .expect("a destroy runs on an Api built with destroying()")
    }

    /// The daemon's one store, as a destroy purges it.
    fn purges(&self) -> &dyn Purges {
        self.destroyers
            .as_ref()
            .map(|(_, purges)| purges.as_ref())
            .expect("a destroy runs on an Api built with destroying()")
    }
}

impl<E: Edge + 'static> Api<E> {
    /// The steps of the removal `removed` from `start` (O2,
    /// [`sessions::RemovalStep`]), each recorded done: its worktrees
    /// (reclaim's, already made when it was intended: made again, WIP-safe,
    /// only by a resume), its directory into its checkout's trash, its
    /// streams purged (`record`'s; none left, nothing to purge), the trash
    /// slot removed; how many events were purged.
    async fn removal_steps(
        &self,
        removed: &Removed,
        (record, resumed): (Option<&SessionRecord>, bool),
        start: u32,
        removing: &Removing<'_, E>,
    ) -> Result<u64, AppError> {
        let tree = self.places().home().display().to_string();
        let operations = self.places().operations();
        let operate = |operation: ctxloom_ports::Operation| {
            operations
                .operate(&tree, &removed.request_id, &operation, &|point| {
                    self.dies_at(point.word());
                })
                .map_err(|failure| app_failed(&failure.to_string()))
                .and_then(|operated| match operated {
                    ctxloom_ports::Operated::Exists { path } => {
                        Err(app_failed(&format!("{path} is in the way of the removal")))
                    }
                    _ => Ok(()),
                })
        };
        let mut destroyed = 0;
        for (at, step) in sessions::RemovalStep::ALL
            .into_iter()
            .enumerate()
            .skip(start as usize)
        {
            match step {
                sessions::RemovalStep::Worktrees => {
                    // A worktree that holds work is left, as reclaim leaves
                    // it; the removal goes on (it was judged whole).
                    if resumed {
                        let _ = self
                            .places()
                            .worktrees(&removed.project_dir, &removed.project_id, &removing.env)
                            .worktrees(Some(&removed.harp), true);
                    }
                }
                sessions::RemovalStep::Trash => {
                    let dir = self.places().dir_of(&removed.project_id);
                    for path in [
                        session_dir_rel(&dir, &removed.harp),
                        lock_rel(&dir, &removed.harp),
                    ] {
                        operate(ctxloom_ports::Operation::Trash { path, bases: None })?;
                    }
                }
                sessions::RemovalStep::PurgeStreams => {
                    if let Some(record) = record {
                        destroyed += removing.purge_streams(record).await?;
                    }
                }
                sessions::RemovalStep::PurgeTrash => operate(ctxloom_ports::Operation::Purge)?,
            }
            // The purge destroyed the stream the record is on.
            if !step.is_recorded() {
                continue;
            }
            let fact = sessions::RecordRemovalStepDone {
                request_id: removed.request_id.clone(),
                step: at as u32,
            };
            let key = format!("removal:{}:{at}", removed.request_id);
            self.parts
                .edge
                .record(fact_book(session_cover(&removed.session), &fact, &key))
                .await
                .map_err(|failure| app_failed(&format!("{failure:?}")))?;
        }
        self.dies_at("done");
        Ok(destroyed)
    }

    /// The removal of `name` its request id `request_id` keyed, still open
    /// on its project's stream: its project and how far it got.
    async fn open_removal(
        &self,
        name: &SessionName,
        request_id: &str,
    ) -> Result<Option<(String, String, sessions::OpenRemoval)>, ApiError> {
        let row = self
            .parts
            .index
            .index()
            .project_identified_by(name.project().harp());
        let Some(row) = row else {
            return Ok(None);
        };
        let pages = self
            .parts
            .edge
            .events(&session_cover(&name.uid()), 0)
            .await
            .map_err(ApiError::failed)?;
        let mut state = sessions::SessionState::default();
        for page in pages {
            let Some(angzarr_embedded::v1::event_page::Body::Event(event)) = page.body else {
                continue;
            };
            // A purged stream holds a tombstone, which is no session event.
            if let Ok(event) = sessions::SessionEvent::from_any(&event) {
                sessions::apply(&mut state, &event, Timestamp::default());
            }
        }
        let id = removal_id(&format!("removal:{request_id}"));
        Ok(state
            .removal
            .filter(|open| open.request_id == id)
            .map(|open| (row.project_id.clone(), row.root.clone(), open)))
    }
}

/// The book that records `fact` on `cover`'s stream, keyed `key` (a
/// redelivery is a DUPLICATE).
fn fact_book<M: angzarr_embedded::markup::DomainMessage>(
    cover: Cover,
    fact: &M,
    key: &str,
) -> angzarr_embedded::v1::ReferenceBook {
    use angzarr_embedded::v1::{FactOrigin, ReferenceBook};
    use angzarr_embedded::ReferenceBookExt as _;
    ReferenceBook::fact(
        cover,
        angzarr_embedded::Any::from_msg(&fact.to_wire()).expect("a fact encodes"),
        FactOrigin {
            external_id: key.to_string(),
            description: "a session removal's step".to_string(),
        },
    )
}

fn app_failed(detail: &str) -> AppError {
    AppError::Failed(
        coded_diagnostic::Report::new("sessions-application-gave-up")
            .arg("attempts", 1_i64)
            .arg("error", detail.to_string()),
    )
}

/// `SessionNotFound`, naming `name`.
fn not_found(name: &str) -> ApiError {
    ApiRefusal::of(&v1::SessionNotFound {
        name: name.to_string(),
    })
    .into()
}

/// A reclaim use case's failure, as the API answers it.
fn reclaim_failed(error: &ReclaimError) -> ApiError {
    ApiError::Failed {
        detail: error.to_string(),
    }
}

/// The caller's environment (S7), as name and value pairs.
fn env_of(env: Option<&v1::EnvVars>) -> Vec<(String, String)> {
    env.map(|env| {
        env.vars
            .iter()
            .map(|var| (var.name.clone(), var.value.clone()))
            .collect()
    })
    .unwrap_or_default()
}

impl<E: Edge + 'static> Api<E> {
    /// `DeleteSession` (`session remove`, a `purge` build's, M5):
    /// the session by its resource name, removed whole or not at all
    /// ([`reclaim_application::remove`]); `validate_only` is the plan.
    /// Refused, it answers [`v1::RemovalRefusal`] carrying the plan.
    pub async fn delete_session(
        &self,
        request: v1::DeleteSessionRequest,
    ) -> Result<v1::DeleteSessionResponse, ApiError> {
        let name = SessionName::parse(&request.name)
            .map_err(|rejection| invalid(&request.name, &rejection))?;
        let write = !request.validate_only;
        // O2: a retry of a removal still open resumes it where it got to,
        // never judged again (its own trash would refuse it: no lock).
        if write && !request.request_id.is_empty() {
            if let Some((project_id, root, open)) =
                self.open_removal(&name, &request.request_id).await?
            {
                return self
                    .resumed(&request, &name, (project_id, root), open)
                    .await;
            }
        }
        // The apply of a preview (its etag sent back, step 10c U11): what
        // the person was shown is what is destroyed, and she answered it.
        // A session already gone is a retry's, answered below.
        let known = self.parts.index.index().find_by_id(&name.uid()).is_some();
        if write && !request.etag.is_empty() && known {
            if !confirmed(&request.answers) {
                return Err(ApiError::from(ApiRefusal::of(&v1::NeedsUnanswered {
                    need_ids: vec![CONFIRM_NEED.to_string()],
                })));
            }
            let now = removal_etag(&self.judged(&request, &name, false).await?);
            if now != request.etag {
                return Err(ApiError::from(ApiRefusal::of(&v1::PlanStale {
                    seen: request.etag.clone(),
                    now,
                })));
            }
        }
        let mut plan = self.judged(&request, &name, write).await?;
        if !write {
            plan.needs = vec![removal_confirm(&plan.harp)];
            plan.etag = removal_etag(&plan);
        }
        Ok(plan)
    }

    /// `request`'s session `name` judged by the removal's own refusals, and
    /// destroyed when `write`; else its plan.
    async fn judged(
        &self,
        request: &v1::DeleteSessionRequest,
        name: &SessionName,
        write: bool,
    ) -> Result<v1::DeleteSessionResponse, ApiError> {
        let record = self.parts.index.index().find_by_id(&name.uid());
        let Some(record) = record else {
            return match write && !request.request_id.is_empty() {
                true => self.destroyed(&request.name, name).await,
                false => Err(not_found(&request.name)),
            };
        };
        let env = env_of(request.caller_env());
        let retention = self.retentions(std::slice::from_ref(&record), &env)?;
        let mut removing = Removing {
            api: self,
            records: vec![record.clone()],
            env,
            retention,
            request_id: request.request_id.clone(),
            per_harp: false,
        };
        let done = reclaim_application::remove(
            &mut removing,
            RemoveRequest {
                project: Some(record.project_id.clone()),
                harp: record.harp.clone(),
                yes: write,
                even_if_live: request.even_if_live,
            },
        )
        .await
        .map_err(|error| reclaim_failed(&error))?;
        let plan = deletion(&request.name, &done.removal, done.worktrees.as_ref());
        let refused = |reason: v1::removal_refusal::Reason, detail: String, counts: (u64, u64)| {
            ApiError::from(ApiRefusal::of(&v1::RemovalRefusal {
                name: request.name.clone(),
                reason: reason as i32,
                detail,
                plan: Some(plan.clone()),
                spared: counts.0,
                skipped: counts.1,
            }))
        };
        match (&done.removal.refusal, &done.kept) {
            (Some(Refusal::NotProvenDead { reason, .. }), _) => Err(refused(
                v1::removal_refusal::Reason::NotProvenDead,
                reason.clone(),
                (0, 0),
            )),
            (Some(Refusal::Kept { .. }), _) => Err(refused(
                v1::removal_refusal::Reason::Kept,
                String::new(),
                (0, 0),
            )),
            (Some(Refusal::Retained { detail, .. }), _) => Err(refused(
                v1::removal_refusal::Reason::Retained,
                detail.clone(),
                (0, 0),
            )),
            (Some(Refusal::LockHeld { lock, .. }), _) => Err(refused(
                v1::removal_refusal::Reason::LockHeld,
                lock.clone(),
                (0, 0),
            )),
            (
                None,
                Some(IsolationError::KeepsSession {
                    spared, skipped, ..
                }),
            ) => Err(refused(
                v1::removal_refusal::Reason::WorktreesKeep,
                String::new(),
                (*spared, *skipped),
            )),
            (None, Some(other)) => Err(ApiError::Failed {
                detail: other.to_string(),
            }),
            (None, None) => Ok(plan),
        }
    }

    /// The open removal `open` of `name` resumed (O2): its steps from the
    /// first not done, its session's record where its streams are not yet
    /// purged; answered applied.
    async fn resumed(
        &self,
        request: &v1::DeleteSessionRequest,
        name: &SessionName,
        (project_id, root): (String, String),
        open: sessions::OpenRemoval,
    ) -> Result<v1::DeleteSessionResponse, ApiError> {
        let record = self.parts.index.index().find_by_id(&name.uid());
        let project_dir = record
            .as_ref()
            .map_or(root, |record| record.project_dir.clone());
        let removing = Removing {
            api: self,
            records: record.iter().cloned().collect(),
            env: env_of(request.caller_env()),
            retention: BTreeMap::new(),
            request_id: request.request_id.clone(),
            per_harp: false,
        };
        let removed = Removed {
            request_id: open.request_id.clone(),
            session: name.uid(),
            project_id,
            project_dir,
            harp: open.harp.clone(),
        };
        let destroyed = self
            .removal_steps(&removed, (record.as_ref(), true), open.done, &removing)
            .await
            .map_err(|error| ApiError::Failed {
                detail: error.to_string(),
            })?;
        Ok(v1::DeleteSessionResponse {
            name: request.name.clone(),
            harp: open.harp,
            applied: Some(true),
            events_destroyed: destroyed,
            ..v1::DeleteSessionResponse::default()
        })
    }

    /// A destroy retried after a restart (its request id's first result
    /// gone with the daemon that applied it), answered from the store's
    /// facts: a session's stream closed (its last event a purge's tombstone)
    /// is a session destroyed; anything else names no session.
    async fn destroyed(
        &self,
        text: &str,
        name: &SessionName,
    ) -> Result<v1::DeleteSessionResponse, ApiError> {
        let cover = |domain: &str| Cover {
            aggregate: domain.to_string(),
            root: Some(name.root()),
            edition: None,
        };
        let failed = |e: angzarr_embedded::StoreError| ApiError::Failed {
            detail: e.to_string(),
        };
        let session = self
            .parts
            .edge
            .events(&cover(SESSION_DOMAIN), 0)
            .await
            .map_err(failed)?;
        match run_ports::is_closed(&session) {
            true => Ok(v1::DeleteSessionResponse {
                name: text.to_string(),
                harp: name.harp().to_string(),
                applied: Some(true),
                ..v1::DeleteSessionResponse::default()
            }),
            false => Err(not_found(text)),
        }
    }

    /// The retention cutoff of each project `records` belong to, by its
    /// id: its configured `session_transcript_retention` read from its
    /// registered root (in the caller's `env`), else the default. One that
    /// is no age, or a configuration that does not read, is refused.
    fn retentions(
        &self,
        records: &[SessionRecord],
        env: &[(String, String)],
    ) -> Result<BTreeMap<String, Timestamp>, ApiError> {
        let now = self.places().now();
        let mut cutoffs = BTreeMap::new();
        for record in records {
            if cutoffs.contains_key(&record.project_id) {
                continue;
            }
            let root = {
                let index = self.parts.index.index();
                index
                    .project_harp(&record.project_id)
                    .and_then(|harp| index.project_identified_by(harp))
                    .map(|row| row.root)
                    .filter(|root| !root.is_empty())
            };
            let cutoff = match root {
                None => default_cutoff(now),
                Some(root) => {
                    let configured =
                        self.places()
                            .settings(&root, env)
                            .retention()
                            .map_err(|failure| {
                                ApiError::from(ApiRefusal::of(&v1::ConfigUnreadable {
                                    root: root.clone(),
                                    detail: failure.to_string(),
                                }))
                            })?;
                    match configured.as_deref().map(str::trim) {
                        Some(age) if !age.is_empty() => parse_age(RETENTION_KEY, age, now)
                            .map_err(|_| {
                                ApiError::from(ApiRefusal::of(&v1::AgeInvalid {
                                    key: RETENTION_KEY.to_string(),
                                    value: age.to_string(),
                                }))
                            })?,
                        _ => default_cutoff(now),
                    }
                }
            };
            cutoffs.insert(record.project_id.clone(), cutoff);
        }
        Ok(cutoffs)
    }

    /// `SweepSessions` (`session remove --older-than`, a `purge` build's, M5):
    /// every session under `parent` by the sweep's table, its purges through
    /// the same removal as `DeleteSession`; the purge age the request's, else
    /// the `session_purge_age` of its project, read from its registered
    /// root; `validate_only` is the report.
    pub async fn sweep_sessions(
        &self,
        request: v1::SweepSessionsRequest,
    ) -> Result<v1::SweepSessionsResponse, ApiError> {
        let env = env_of(request.caller_env());
        let views: Vec<View> = self
            .under(&request.parent)
            .await?
            .into_iter()
            .map(|(_, view)| view)
            .collect();
        let names: Vec<(String, String)> = {
            let index = self.parts.index.index();
            views
                .iter()
                .map(|view| (view.record.id.clone(), index.name_of(&view.record)))
                .collect()
        };
        let now = self.places().now();
        let flag = Some(request.older_than.as_str()).filter(|age| !age.trim().is_empty());
        // The flag given, the configuration is never read (a broken one
        // cannot stop a sweep that does not need it).
        let mut settings = match flag {
            Some(_) => Box::new(Unconfigured),
            None => self.settings(&request, &env),
        };
        let cutoff = match purge_cutoff(flag, settings.as_mut(), now) {
            Ok(cutoff) => cutoff,
            Err(ReclaimError::BadAge { flag, value, .. }) => {
                return Err(ApiRefusal::of(&v1::AgeInvalid { key: flag, value }).into())
            }
            Err(ReclaimError::Config(failure)) => {
                return Err(ApiRefusal::of(&v1::ConfigUnreadable {
                    root: self.config_root(&request).unwrap_or_default(),
                    detail: failure.to_string(),
                })
                .into())
            }
            Err(other) => return Err(reclaim_failed(&other)),
        };
        let records: Vec<SessionRecord> = views.iter().map(|view| view.record.clone()).collect();
        let retention = self.retentions(&records, &env)?;
        let mut removing = Removing {
            api: self,
            records,
            env,
            retention,
            request_id: request.request_id.clone(),
            per_harp: true,
        };
        let report = reclaim_application::sweep(
            &mut removing,
            &views,
            &SweepRequest {
                purge_cutoff: cutoff,
                yes: !request.validate_only,
            },
        )
        .await
        .map_err(|error| reclaim_failed(&error))?;
        let name_of = |harp: &str| {
            views
                .iter()
                .find(|view| view.record.harp == harp)
                .and_then(|view| names.iter().find(|(id, _)| *id == view.record.id))
                .map(|(_, name)| name.clone())
                .unwrap_or_default()
        };
        let swept = v1::SweepSessionsResponse {
            sessions: report
                .rows
                .iter()
                .filter_map(|row| {
                    let removal = row.removal.as_ref()?;
                    Some(deletion(&name_of(&row.harp), removal, None))
                })
                .collect(),
            ..swept(&report)
        };
        Ok(swept)
    }

    /// `PruneSessions` (`session prune`, a `purge` build's): each session
    /// under `parent` whose data directory the filesystem says is gone has its
    /// streams destroyed through the removal `DeleteSession` runs, so its name
    /// is free to mint again; a session whose directory is there is not
    /// listed and not touched. A session with a live run is refused, its row
    /// coded [`PRUNE_LIVE_RUN`]. The two judgements are made here, from the
    /// filesystem and the run streams, and never by the session's aggregate,
    /// which is shown evidence that a removal may proceed. `validate_only`
    /// is the report.
    pub async fn prune_sessions(
        &self,
        request: v1::PruneSessionsRequest,
    ) -> Result<v1::PruneSessionsResponse, ApiError> {
        let env = env_of(request.caller_env());
        let views = self.under(&request.parent).await?;
        let removing = Removing {
            api: self,
            records: views.into_iter().map(|(_, view)| view.record).collect(),
            env,
            retention: BTreeMap::new(),
            request_id: request.request_id.clone(),
            per_harp: true,
        };
        let mut sessions = Vec::new();
        for record in removing.records.clone() {
            let mut files = self.places().files(&record.project_id);
            if files.present(&record.harp) {
                continue;
            }
            let name = self.parts.index.index().name_of(&record);
            let row = |verdict: &str, code: &str, reason: String, events: u64| v1::PrunedSession {
                name: name.clone(),
                harp: record.harp.clone(),
                verdict: verdict.to_string(),
                code: code.to_string(),
                reason,
                events_destroyed: events,
            };
            if !removing
                .open_runs(&record)
                .await
                .map_err(|error| ApiError::Failed {
                    detail: error.to_string(),
                })?
                .is_empty()
            {
                sessions.push(row(
                    "refused",
                    PRUNE_LIVE_RUN,
                    "it has a run that has not ended".to_string(),
                    0,
                ));
                continue;
            }
            if request.validate_only {
                sessions.push(row("planned", "", String::new(), 0));
                continue;
            }
            let removal = Removal {
                harp: record.harp.clone(),
                applied: false,
                files: FilePlan::default(),
                events_destroyed: 0,
                refusal: None,
                dead_letters: Vec::new(),
            };
            // Its directory is gone and no run of it is open: the evidence a
            // removal is judged on says so, whatever its lock or retention.
            let evidence = sessions::RemovalEvidence {
                harp: record.harp.clone(),
                ended: true,
                ..sessions::RemovalEvidence::default()
            };
            let done = removing
                .removed(&record, files.as_mut(), removal, (evidence, false))
                .await
                .map_err(|error| ApiError::Failed {
                    detail: error.to_string(),
                })?;
            sessions.push(match done.refusal {
                Some(refusal) => row("refused", PRUNE_REFUSED, refusal.to_string(), 0),
                None => row("pruned", "", String::new(), done.events_destroyed),
            });
        }
        Ok(v1::PruneSessionsResponse { sessions })
    }

    /// The registered root whose configuration a sweep reads: its
    /// `project`'s, else its parent's when that is one project.
    fn config_root(&self, request: &v1::SweepSessionsRequest) -> Option<String> {
        let project = [request.project.as_str(), request.parent.as_str()]
            .into_iter()
            .find(|name| !name.is_empty() && *name != EVERY_PROJECT)?;
        let harp = ProjectName::parse(project).ok()?.harp().to_string();
        let row = self.parts.index.index().project_identified_by(&harp)?;
        Some(row.root).filter(|root| !root.is_empty())
    }

    /// The sweep's configuration: its project's, read from its registered
    /// root; none outside one (the age the request names alone).
    fn settings(
        &self,
        request: &v1::SweepSessionsRequest,
        env: &[(String, String)],
    ) -> Box<dyn SweepConfig + Send> {
        match self.config_root(request) {
            Some(root) => self.places().settings(&root, env),
            None => Box::new(Unconfigured),
        }
    }
}

/// No project's configuration: no purge age.
struct Unconfigured;

impl SweepConfig for Unconfigured {
    // Equivalent: an empty age is none to purge_cutoff, which trims and drops it.
    #[cfg_attr(test, mutants::skip)]
    fn purge_age(&mut self) -> Result<Option<String>, reclaim_application::Failure> {
        Ok(None)
    }

    // Unreachable: a removal's retention reads its project's settings, never these.
    #[cfg_attr(test, mutants::skip)]
    fn retention(&mut self) -> Result<Option<String>, reclaim_application::Failure> {
        Ok(None)
    }
}

/// A sweep's report, as `SweepSessions` answers it: its rows, counts and
/// cutoff (its removals are the caller's, by name).
fn swept(report: &reclaim_application::SweepReport) -> v1::SweepSessionsResponse {
    let count = |verdict: &str| report.counts.get(verdict).copied().unwrap_or(0);
    v1::SweepSessionsResponse {
        rows: report
            .rows
            .iter()
            .map(|row| v1::SweepRow {
                harp: row.harp.clone(),
                action: row.action.name().to_string(),
                verdict: verdict_word(row.verdict).to_string(),
                reason: row.reason.clone(),
                command: row.command.clone(),
                bytes: row.bytes,
                authored: row.authored.clone(),
            })
            .collect(),
        purge_cutoff: report.purge_cutoff.clone().unwrap_or_default(),
        counts: Some(v1::SweepCounts {
            done: count("done"),
            planned: count("planned"),
            held: count("held"),
            left: count("left"),
            skipped: count("skipped"),
            failed: count("failed"),
        }),
        ..v1::SweepSessionsResponse::default()
    }
}

/// A sweep row's verdict, by its word.
fn verdict_word(verdict: reclaim_application::Verdict) -> &'static str {
    use reclaim_application::Verdict;
    match verdict {
        Verdict::Done => "done",
        Verdict::Planned => "planned",
        Verdict::Held => "held",
        Verdict::Left => "left",
        Verdict::Skipped => "skipped",
        Verdict::Failed => "failed",
    }
}

/// A removal (and its worktrees), as `DeleteSession` answers it.
/// The id of a session removal's one need, its confirmation.
pub(crate) const CONFIRM_NEED: &str = "confirm";

/// A session removal's Confirm need (step 10c U11): its question, and its
/// target as the arg a client renders the preview's words with.
pub(crate) fn removal_confirm(harp: &str) -> v1::Need {
    let target = format!("session \"{harp}\"");
    v1::Need {
        id: CONFIRM_NEED.to_string(),
        kind: Some(v1::need::Kind::Confirm(v1::Confirm {
            text: format!("Remove {target}?"),
            code: String::new(),
            args: vec![v1::NeedArg {
                name: "target".to_string(),
                value: target,
            }],
        })),
        optional: false,
    }
}

/// Whether `answers` confirm the removal's need.
pub(crate) fn confirmed(answers: &[v1::Answer]) -> bool {
    answers.iter().any(|answer| {
        answer.need_id == CONFIRM_NEED && answer.answer == Some(v1::answer::Answer::Confirmed(true))
    })
}

/// The etag of a removal's plan (AIP-154, step 10c U11): the UUIDv5 of
/// what it destroys, each file and its size and each worktree and its
/// verdict, so a plan that changed since its preview is told apart.
pub(crate) fn removal_etag(plan: &v1::DeleteSessionResponse) -> String {
    let mut said = format!("{}\n", plan.harp);
    for file in &plan.files {
        said.push_str(&format!("f {} {} {}\n", file.rel, file.class, file.bytes));
    }
    for row in plan.worktrees.iter().flat_map(|w| &w.worktrees) {
        said.push_str(&format!("w {} {}\n", row.path, row.verdict));
    }
    sessions::root_of(&format!("ctxloom:removal-etag:{said}")).to_string()
}

pub(crate) fn deletion(
    name: &str,
    removal: &Removal,
    worktrees: Option<&Report>,
) -> v1::DeleteSessionResponse {
    v1::DeleteSessionResponse {
        name: name.to_string(),
        authored: removal.authored(),
        harp: removal.harp.clone(),
        applied: Some(removal.applied),
        files: removal
            .files
            .destroy
            .iter()
            .map(|item| v1::RemovalFile {
                path: item.path.clone(),
                rel: item.rel.clone(),
                class: match item.class {
                    Class::Machine => v1::removal_file::Class::Machine,
                    Class::Authored => v1::removal_file::Class::Authored,
                } as i32,
                bytes: item.bytes,
            })
            .collect(),
        bytes_freed: removal.files.bytes_freed,
        events_destroyed: removal.events_destroyed,
        worktrees: worktrees.map(worktree_report),
        ..v1::DeleteSessionResponse::default()
    }
}

/// A worktree leaf's report, as the API says it.
fn worktree_report(report: &Report) -> v1::WorktreeReport {
    v1::WorktreeReport {
        worktrees: report
            .worktrees
            .iter()
            .map(|row| v1::ScratchWorktree {
                harp: row.harp.clone(),
                worktree: row.worktree.clone(),
                path: row.path.clone(),
                owner_state: row.owner_state.to_string(),
                verdict: match row.verdict {
                    Worktree::Reapable => "reapable",
                    Worktree::Reaped => "reaped",
                    Worktree::Spared => "spared",
                    Worktree::Skipped => "skipped",
                }
                .to_string(),
                reason: row.reason.clone(),
            })
            .collect(),
        reaped: report.reaped,
        spared: report.spared,
        skipped: report.skipped,
        applied: Some(report.applied),
    }
}

#[cfg(test)]
#[path = "destroy.test.rs"]
pub(crate) mod tests;
