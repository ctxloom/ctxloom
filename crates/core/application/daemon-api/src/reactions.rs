//! A change is reacted to (step 10c U13, G5-G7; protos.md §2, §3).
//!
//! A change is seen when something needs the tree (owner, 2026-11-18, no
//! polling: observe on need, superseding G5(b)): a read, a preview or a
//! write, or a hook event of a session in it. No round, timer or watcher
//! observes a tree. A hook's observation trusts a scan of the last
//! [`HOOK_TRUST_SECONDS`]; every read, preview and write scans again
//! (through the scanner's stat memo).
//!
//! A live session whose loadout a change touched is handed its context
//! re-assembled at its next event (G6/G7, owner): its hook asks
//! ([`Api::redeliver_context`], `RedeliverContext`), the daemon judges
//! what it is owed (the session's own `ContentOwed` events, folded by its
//! index), re-assembles it as `context assemble` would for its loadout,
//! frames it (`run_launcher::redelivered_context`), records it in the
//! session's record by size and SHA-256 (`RecordContextRedelivered`, keyed
//! by the content ids it covers, so a second hook of one change is handed
//! nothing), and only then hands it to the session's engine
//! (`agent_feed_port::AgentFeed::hand_context`, the one polymorphic interface,
//! which takes the record's answer as its token). An engine that
//! cannot carry it at this hook records nothing: the session stays owed.

use crate::answered::Accepted as _;
use std::sync::Arc;

use angzarr_embedded::v1::{Cover, Uuid};
use daemon_proto::v1;
use daemon_proto::Carries as _;
use run_ports::Edge;
use session_index::SessionRecord;
use sessions::SessionName;
use sha2::{Digest, Sha256};

use crate::server::Api;
use crate::{ApiError, ApiRefusal};

/// How long a hook's re-injection trusts a tree's last scan (owner,
/// 2026-11-18): five minutes.
pub const HOOK_TRUST_SECONDS: i64 = 300;

/// The engines a re-assembled context is handed through, by name (step
/// 10c U13): the daemon's own.
pub trait Deliveries: Send + Sync {
    fn engine(&self, name: &str) -> Option<Arc<dyn run_ports::Engine>>;
}

/// The characters a hook's context may take, as its request asks: 0 is
/// the whole hook budget, and none is more.
pub(crate) fn budget_of(asked: u32) -> usize {
    match usize::try_from(asked).unwrap_or(usize::MAX) {
        0 => run_launcher::HOOK_CONTEXT_BUDGET,
        budget => budget.min(run_launcher::HOOK_CONTEXT_BUDGET),
    }
}

/// A library's changes as `WatchLibrary` reads them (step 10c G7): from a
/// cursor on the checkout model's log of what it recorded, awaited as a
/// future on the model's position (no wake callback, no thread parked): each
/// call answers those recorded since the last, oldest first, waiting while
/// none was; a cursor the log has outrun is answered with the gap
/// ([`crate::LibraryWatchGap`]) and ends. A watch is "from now on": a client that must not lose a change
/// across a restart lists again, every change carrying its tree's sequence.
pub struct LibraryTail {
    checkouts: library_checkout::LibraryCheckouts,
    parent: String,
    cursor: u64,
}

impl LibraryTail {
    /// The next changes of the watched trees, awaited.
    pub async fn next_changes(&mut self) -> Result<Vec<v1::LibraryChange>, ApiError> {
        loop {
            // The position is read before the log, so a change recorded in
            // between is awaited, not lost.
            let position = self.checkouts.position();
            let cursor = self.cursor;
            let (gapped, told) = self
                .checkouts
                .read_off_worker(move |model| (model.gapped(cursor), model.since(cursor)))
                .await;
            if gapped {
                return Err(ApiError::diagnosed(&crate::LibraryWatchGap {
                    cursor: self.cursor,
                }));
            }
            if let Some(last) = told.last() {
                self.cursor = last.at;
            }
            let ours: Vec<v1::LibraryChange> = told
                .iter()
                .filter(|recorded| watches(&self.parent, &recorded.tree))
                .map(notice_of)
                .collect();
            if !ours.is_empty() {
                return Ok(ours);
            }
            self.checkouts.changed(position).await;
        }
    }
}

/// Whether a watcher of `parent` (`projects/{p}`, or `users/me`) is told
/// of the tree `tree`'s changes: every checkout of the project, or the
/// home's library.
pub(crate) fn watches(parent: &str, tree: &str) -> bool {
    match parent {
        "users/me" => tree == "users/me/library",
        project => tree
            .strip_prefix(project)
            .is_some_and(|rest| rest.starts_with("/checkouts/")),
    }
}

/// `recorded` as the thin notice a watcher is told (protos.md §4.1).
pub(crate) fn notice_of(recorded: &library_checkout::Recorded) -> v1::LibraryChange {
    use v1::library_change::Cause;
    let (cause, request_id, verb) = match &recorded.intended {
        Some((request, verb)) => (Cause::Intended, request.clone(), verb.clone()),
        None => (Cause::External, String::new(), String::new()),
    };
    v1::LibraryChange {
        tree: recorded.tree.clone(),
        cause: cause as i32,
        request_id,
        verb,
        changes: recorded
            .changes
            .iter()
            .map(|changed| v1::ChangeSummary {
                path: changed.path.clone(),
                status: changed.status.clone(),
                from_path: String::new(),
            })
            .collect(),
        observed_at: Some(daemon_proto::google::protobuf::Timestamp {
            seconds: recorded.recorded_at.0,
            nanos: recorded.recorded_at.1,
        }),
        sequence: recorded.sequence,
    }
}

impl<E: Edge + 'static> Api<E> {
    /// `WatchLibrary` (G7): the changes of the trees `request.parent` names
    /// recorded from now on; a daemon that observes no library fails it.
    /// Never content.
    pub fn watch_library(
        &self,
        request: &v1::WatchLibraryRequest,
    ) -> Result<LibraryTail, ApiError> {
        let (observations, _) = self.observing.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon observes no library".to_string(),
        })?;
        let parent = request.parent.clone();
        if parent != "users/me" && sessions::ProjectName::parse(&parent).is_err() {
            return Err(ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: parent,
                reason: "shape".to_string(),
            })));
        }
        let checkouts = observations.checkouts().clone();
        let cursor = checkouts.checkouts().last();
        Ok(LibraryTail {
            checkouts,
            parent,
            cursor,
        })
    }

    /// `RedeliverContext`: what the live session `request.name` names is
    /// owed, COLLECTED at its engine's hook `request.carried_by`: its trees
    /// observed first (a hook event is a need; the policies announce what the
    /// observation changed to the viewing sessions, which record what it
    /// owes them), then every change its index holds owed, in one
    /// re-assembly, handed and recorded as covering the files and ids read
    /// before it was assembled, so a file changed meanwhile stays owed.
    /// Nothing when it is owed nothing, has no loadout recorded, or its
    /// engine cannot carry it at this hook (it stays owed). A session the
    /// daemon does not know is refused `SessionNotFound`.
    pub async fn redeliver_context(
        &self,
        request: v1::RedeliverContextRequest,
    ) -> Result<v1::RedeliveredContext, ApiError> {
        let none = v1::RedeliveredContext::default();
        let (Some(deliveries), Some(_)) = (self.deliveries.as_ref(), self.observing.as_ref())
        else {
            return Ok(none);
        };
        let name = SessionName::parse(&request.name).map_err(|_| {
            ApiError::from(ApiRefusal::of(&v1::NameInvalid {
                name: request.name.clone(),
                reason: "shape".to_string(),
            }))
        })?;
        let known = |api: &Self| {
            api.parts
                .index
                .index()
                .find_by_id(&name.uid())
                .ok_or_else(|| {
                    ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                        name: request.name.clone(),
                    }))
                })
        };
        let record = known(self)?;
        let parent = name.project().to_string();
        let cwd = match request.caller_cwd() {
            "" => record.project_dir.clone(),
            cwd => cwd.to_string(),
        };
        if record.loadout.is_none() {
            return Ok(none);
        }
        // A hook event is a need: the session's trees observed (trusting a
        // scan of the last five minutes); what that owes is recorded by the
        // next round's handler, and collected at a later hook. No round is
        // awaited: what is owed is read from the projection as it is.
        self.session_trees(&parent, &cwd, request.caller_env())
            .await?;
        let Some(loadout) = record.loadout.clone() else {
            return Ok(none);
        };
        if record
            .context
            .as_ref()
            .is_none_or(|handed| handed.owed.is_empty())
        {
            return Ok(none);
        }
        let Some(engine) = deliveries.engine(&record.engine) else {
            return Ok(none);
        };
        let env = request.caller_env().cloned();
        let budget = budget_of(request.budget);
        let reassemble = || self.reassembled(&loadout, (parent, cwd.clone()), env.clone());
        let fragments =
            |owed: Vec<(String, String)>| self.changed_fragments(owed, &cwd, env.clone());
        let collected = self
            .collect(
                &record,
                (engine.as_ref(), &request.carried_by, budget),
                reassemble,
                fragments,
            )
            .await?;
        Ok(
            collected.map_or(none, |(context, changed)| v1::RedeliveredContext {
                context,
                changed,
            }),
        )
    }

    /// The fragments of `owed` (each its tree and path) as the library has
    /// them now, each whole: a path that is no fragment's, or a fragment no
    /// longer there, is left out.
    async fn changed_fragments(
        &self,
        owed: Vec<(String, String)>,
        cwd: &str,
        env: Option<v1::EnvVars>,
    ) -> Vec<run_launcher::ChangedFragment> {
        let mut fragments = Vec::new();
        for (tree, path) in owed {
            let Some(name) = daemon_application::reactions::fragment_name(&tree, &path) else {
                continue;
            };
            let request = v1::GetFragmentRequest {
                name: name.clone(),
                caller: Some(v1::Caller {
                    cwd: cwd.to_string(),
                    env: env.clone(),
                    globals: Some(v1::Globals {
                        degraded: true,
                        ..v1::Globals::default()
                    }),
                    ..v1::Caller::default()
                }),
                ..v1::GetFragmentRequest::default()
            };
            let read = self
                .library_read(&request, |library, flags, parent| {
                    library_api::reads::get_fragment(library, flags, parent, &request)
                })
                .await;
            if let Ok(read) = read {
                fragments.push(run_launcher::ChangedFragment {
                    name,
                    body: read.answer.body,
                });
            }
        }
        fragments
    }

    /// Everything `record`'s session is owed, collected: what the delivery
    /// covers read BEFORE `reassemble` runs (a change recorded while it is
    /// assembled or handed is past it, and stays owed), the context framed
    /// within `budget` characters (over it, only the changed `fragments`,
    /// asked only then, else a pointer: `run_launcher::redelivered_within`),
    /// recorded keyed by the positions, and only then handed to `engine` at
    /// `carried_by` (record, then hand). The run's loadout recorded again
    /// after is tried twice; failing both, the text is handed all the same and
    /// the daemon's log says so. The text and what changed; none when nothing is owed, the
    /// budget leaves no room, the engine cannot carry it here, or another
    /// hook was handed it first.
    pub(crate) async fn collect<F, A, G, B>(
        &self,
        record: &SessionRecord,
        (engine, carried_by, budget): (&dyn run_ports::Engine, &str, usize),
        reassemble: F,
        fragments: G,
    ) -> Result<Option<(String, Vec<String>)>, ApiError>
    where
        F: FnOnce() -> A,
        A: std::future::Future<Output = Result<String, ApiError>>,
        G: FnOnce(Vec<(String, String)>) -> B,
        B: std::future::Future<Output = Vec<run_launcher::ChangedFragment>>,
    {
        let Some(handed) = record
            .context
            .as_ref()
            .filter(|handed| !handed.owed.is_empty())
        else {
            return Ok(None);
        };
        let delivered = handed.owed_files();
        let changed = handed.owed_bundles();
        let context = reassemble().await?;
        let whole = run_launcher::redelivered_context(&changed, &context);
        let framed = match whole.chars().count() <= budget {
            true => whole,
            false => {
                let changed_fragments = fragments(handed.owed_paths()).await;
                run_launcher::redelivered_within(&changed, &context, &changed_fragments, budget)
            }
        };
        if framed.is_empty() {
            return Ok(None);
        }
        let feed = engine.feed();
        if !feed.carries_context(carried_by) {
            return Ok(None);
        }
        let fact = sessions::RecordContextRedelivered {
            bundles: changed.clone(),
            cause: sessions::files_text(&delivered),
            size: u64::try_from(framed.len()).unwrap_or(u64::MAX),
            sha256: hex::encode(Sha256::digest(framed.as_bytes())),
            carried_by: carried_by.to_string(),
            files: delivered,
        };
        // Record, then hand: only a first recording of the delivery is the
        // right to feed it. Another hook of the same batch handed it first
        // when the answer is a DUPLICATE.
        let Some(recorded) = self.redelivered(record, &fact).await? else {
            return Ok(None);
        };
        let Some(text) = feed.hand_context(recorded, carried_by, &framed) else {
            return Ok(None);
        };
        // The context now holds what was delivered: the run's loadout is
        // recorded again with those ids, so a later change is judged against
        // them. The delivery was recorded already, so the text is handed
        // whatever this record does: a loadout left older than the context
        // owes the same files a second time (one repeat delivery, which
        // records its ids), and dropping the text would lose a change the
        // session holds as delivered. The keyed record is tried once more,
        // and a failure of both is said in the daemon's log.
        if let Err(first) = self.rerecord_loadout(record, &fact.files).await {
            if let Err(second) = self.rerecord_loadout(record, &fact.files).await {
                if let Some(log) = &self.log {
                    log.say(&format!(
                        "{}: its loadout was not recorded after its changed context was handed over ({first}; again: {second})",
                        record.harp
                    ));
                }
            }
        }
        Ok(Some((text, changed)))
    }

    /// The trees a session at `cwd` of the project `parent` draws on (its
    /// checkout's and the home's), observed as a hook observes them: each
    /// scanned again only past [`HOOK_TRUST_SECONDS`].
    async fn session_trees(
        &self,
        parent: &str,
        cwd: &str,
        env: Option<&v1::EnvVars>,
    ) -> Result<(), ApiError> {
        let (observations, observers) =
            self.observing.as_ref().ok_or_else(|| ApiError::Failed {
                detail: "this daemon observes no library".to_string(),
            })?;
        let (_, project) = self.resolve(parent, cwd, env, None).await?;
        observations
            .observe_trees_trusting(
                observers.as_ref(),
                project
                    .as_ref()
                    .map(|(name, root)| (name.clone(), root.as_str())),
                HOOK_TRUST_SECONDS,
            )
            .await
            .map_err(|library_station::ReadError::Failed(failure)| {
                ApiError::diagnosed(failure.as_ref())
            })
    }

    /// `loadout`'s context, assembled at `cwd` of the project `parent` as
    /// `context assemble` would assemble it (degraded: a config a strict
    /// load refuses must not silence a hook), its premise index rendered
    /// for a launch.
    async fn reassembled(
        &self,
        loadout: &sessions::Loadout,
        (parent, cwd): (String, String),
        env: Option<v1::EnvVars>,
    ) -> Result<String, ApiError> {
        let mut assembled = self
            .assemble_context(v1::AssembleContextRequest {
                name: parent,
                agent: match loadout.profiles.is_empty() {
                    true => loadout.agent.clone(),
                    false => String::new(),
                },
                profiles: loadout.profiles.clone(),
                caller: Some(v1::Caller {
                    cwd,
                    env,
                    globals: Some(v1::Globals {
                        degraded: true,
                        ..v1::Globals::default()
                    }),
                    ..v1::Caller::default()
                }),
                ..v1::AssembleContextRequest::default()
            })
            .await?;
        crate::render_premise_index(&mut assembled, crate::Shown::Launch);
        Ok(assembled.context)
    }

    /// The loadout of `record`'s run recorded again at the session's context
    /// epoch with `delivered`'s ids (a file delivered gone, with no id, leaves
    /// it): what its context holds now.
    ///
    /// A redelivery is the only place the loadout is recorded again. A clear
    /// or a compaction assembles the context afresh at the engine's
    /// SessionStart, and the loadout keeps the ids it held. The invariant is
    /// that the loadout is never NEWER than the context: a stale one can owe
    /// a file the context already holds (one repeat delivery, which records
    /// its ids), and can never miss a change.
    pub(crate) async fn rerecord_loadout(
        &self,
        record: &SessionRecord,
        delivered: &[sessions::LoadedFile],
    ) -> Result<(), ApiError> {
        let Some(held) = record.loadout.as_ref() else {
            return Ok(());
        };
        let mut files: std::collections::BTreeMap<(String, String), String> = held
            .files
            .iter()
            .map(|file| {
                (
                    (file.tree.clone(), file.path.clone()),
                    file.content_id.clone(),
                )
            })
            .collect();
        for file in delivered {
            let key = (file.tree.clone(), file.path.clone());
            match file.content_id.is_empty() {
                true => files.remove(&key),
                false => files.insert(key, file.content_id.clone()),
            };
        }
        let loadout = runs::Loadout {
            trees: held.trees.clone(),
            bundles: held.bundles.clone(),
            files: files
                .into_iter()
                .map(|((tree, path), content_id)| runs::LoadedFile {
                    tree,
                    path,
                    content_id,
                })
                .collect(),
            agent: held.agent.clone(),
            profiles: held.profiles.clone(),
        };
        let book = runs::loadout_book(
            &record.id,
            record.incarnation,
            self.context_epoch(&record.id),
            loadout,
        );
        self.parts
            .edge
            .record(book)
            .await
            .map(|_| ())
            .map_err(ApiError::failed)
    }

    /// `fact` recorded on `record`'s session, keyed by the content ids it
    /// covers: the right to hand it when this was its first delivery (a
    /// batch handed again is a DUPLICATE: none).
    async fn redelivered(
        &self,
        record: &SessionRecord,
        fact: &sessions::RecordContextRedelivered,
    ) -> Result<Option<agent_feed_port::Recorded>, ApiError> {
        let root = uuid::Uuid::parse_str(&record.id).map_err(|_| ApiError::Failed {
            detail: format!("the session id {} is not a UUID", record.id),
        })?;
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let deliveries = record
            .context
            .as_ref()
            .map_or(0, |handed| handed.deliveries);
        let key = sessions::content_redelivery_key(&record.id, deliveries, &fact.files);
        let answered = self
            .parts
            .edge
            .record(sessions::fact_book(cover, fact, &key))
            .await
            .map_err(ApiError::failed)?;
        Ok(agent_feed_port::Recorded::answered(
            agent_feed_port::Gate::ContextRedelivered,
            answered.delivery(),
        ))
    }
}

#[cfg(test)]
#[path = "reactions.test.rs"]
mod tests;
