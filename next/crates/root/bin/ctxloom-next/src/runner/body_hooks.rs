//! The hooks of the agent as its body hears them, and the guidance that they give.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use futures::future::BoxFuture;
use worker_runner::RunnerBody;

use super::door::HookSink;
use crate::programs;

/// The hooks of the agent, as the body hears them: read by Claude's adapter into what the agent's stream would say.
pub(super) struct BodyHooks(
    pub(super) Arc<RunnerBody>,
    pub(super) Arc<Guidance>,
    /// Where what hooks gave of the guidance is told before it is given: the run's own stream of a worker; nothing for a request.
    pub(super) Arc<dyn Fn(Vec<String>) + Send + Sync>,
);

/// What the role loads, as the agent has it: the text it was launched with, and what the library says now.
/// [inferred] The runner reads the role's files itself (the daemon's own reader, in the same data folder), so that it needs no call of
/// the daemon to know what changed.
pub(super) struct Guidance {
    config: crate::real::FileConfig,
    role: String,
    /// The folder whose library the role is read from.
    folder: std::path::PathBuf,
    /// The name each fragment (by its reference) has in the block the agent was given: kept, so that a block given again after a
    /// correction has the name it had, also where its short name has stopped being unique since.
    names: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    state: std::sync::Mutex<super::guidance::Had>,
    /// A compaction began and what hooks gave is not in the conversation any more: a child's home registers no `SessionStart` (it fires
    /// at every process of `claude -p`), so its next prompt's hook gives it again.
    compacted: std::sync::atomic::AtomicBool,
}

impl Guidance {
    pub(super) fn new(
        config: crate::real::FileConfig,
        role: &str,
        folder: &str,
        names: std::collections::BTreeMap<String, String>,
        launched: Vec<String>,
    ) -> Guidance {
        Guidance {
            config,
            role: role.to_owned(),
            folder: folder.into(),
            names: std::sync::Mutex::new(names),
            state: std::sync::Mutex::new(super::guidance::Had::launched_with(launched)),
            compacted: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// What one hook gives now: see [`super::guidance::Had::give`]. Claude Code takes at most [`HOOK_LIMIT`] characters from one hook.
    /// With it, what the conversation holds from hooks afterwards, when that is not what it held before: to be recorded first.
    pub(super) fn due(&self, lost: bool) -> (Option<String>, Option<Vec<String>>) {
        let kept = self
            .names
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(items) = self.config.guidance_items(&self.role, &self.folder, &kept) else {
            return (None, None);
        };
        // What is given now has its names, and a fragment that is new takes the name it was given by the items above.
        self.names
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(
                items
                    .iter()
                    .filter(|i| !i.reference.is_empty())
                    .map(|i| (i.reference.clone(), i.name.clone())),
            );
        let now: Vec<String> = items.into_iter().map(|i| i.block).collect();
        let mut had = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = had.held_digests();
        let text = had.give(&now, lost, super::guidance::HOOK_LIMIT);
        let after = had.held_digests();
        (text, (after != before).then_some(after))
    }

    /// What an earlier run of the conversation recorded as given by hooks (by digest) is held, for the items that the library still has.
    #[allow(
        dead_code,
        reason = "kept for the typed clear and the resume of an own worker (F1, part A item 3): what hooks gave is recorded, so that a resume gives it once"
    )]
    pub(super) fn after_earlier_runs(&self, now: &[String], recorded: &[String]) {
        let mut had = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let current = std::mem::take(&mut *had);
        *had = current.after_earlier_runs(now, recorded);
    }
}

impl HookSink for BodyHooks {
    fn heard(&self, event: String, payload: Vec<u8>) -> BoxFuture<'static, Vec<u8>> {
        let (body, guidance, record) = (
            Arc::clone(&self.0),
            Arc::clone(&self.1),
            Arc::clone(&self.2),
        );
        Box::pin(async move {
            // The body tells the record from the thread it is on, which waits: not a thread of the runtime's.
            tokio::task::spawn_blocking(move || {
                let payload = String::from_utf8_lossy(&payload);
                let heard = programs::chosen().hear(&event, &payload, &worker_ports::ids_in);
                // A new conversation begins empty: what the library says now is given into it, if it differs from what the agent has.
                if heard.compaction {
                    guidance.compacted.store(true, Ordering::SeqCst);
                }
                let cleared = heard.context_lost;
                if let Some(seen) = heard.seen {
                    body.observe(seen);
                }
                // The mark of a compaction is taken by the first hook that can give something, whichever it is.
                let gives = cleared || heard.takes_context;
                let lost = gives && (guidance.compacted.swap(false, Ordering::SeqCst) || cleared);
                match gives {
                    true => {
                        let (text, held) = guidance.due(lost);
                        // Recorded before it is given, and when a clear or a compaction took what hooks had given.
                        if let Some(held) = held {
                            record(held);
                        }
                        text.map(|text| programs::chosen().hook_answer(&event, &text))
                            .unwrap_or_default()
                    }
                    false => Vec::new(),
                }
            })
            .await
            .unwrap_or_default()
        })
    }
}
