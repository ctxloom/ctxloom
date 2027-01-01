//! The door's part in guidance that changes while an agent runs (`runs-design`, "Guidance that changes during a run"). At a prompt's hook, or
//! at the hook after a tool's call, it reads the role's files (reading is the outside's part, and the runner needs no daemon for it), asks
//! the run what is due, and answers the hook with the text that the run recorded for that call. It keeps nothing: what the agent holds is the
//! run's, and what the run recorded is read from the reply to its own fact.
//!
//! What is asked of the library is read afresh at each hook, in the time that a hook has: a reading that takes over [`READ_WITHIN`] asks
//! nothing, and the guidance is due at the next prompt. The companions are not asked again in a run: their blocks stay as at the start.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use engine_ports::GuidanceHook;
use run_app::{Facts, GuidanceAsk};
use run_v2::default_run::DefaultRun;
use run_v2::domain::{RunBegun, RunEvent};
use words_v2::domain::Piece;

use super::run_life::Opened;
use crate::real::FileConfig;

/// How long the reading of the files may take before nothing is asked.
pub(super) const READ_WITHIN: Duration = Duration::from_secs(3);
/// How long the record is given to take the ask.
const RECORD_WITHIN: Duration = Duration::from_secs(4);
/// How long a hook waits for the run to begin (the first prompt of a conversation that the person cleared comes at once).
const BEGIN_WITHIN: Duration = Duration::from_secs(3);
/// How long a hook waits for the run that goes on after a typed clear to be the current one.
const HELD_FOR: Duration = Duration::from_secs(5);
/// How soon the run's record is looked at again while the run has not begun.
const AGAIN: Duration = Duration::from_millis(25);

/// The door's means for one run: its record, its facts, and where the role's files are read from.
pub(super) struct Guide {
    opened: Arc<Opened>,
    facts: Arc<Facts>,
    at: crate::asked::Where,
}

impl Guide {
    pub(super) fn new(opened: Arc<Opened>, facts: Arc<Facts>, at: crate::asked::Where) -> Guide {
        Guide { opened, facts, at }
    }

    /// The events of the run once it has begun, and none if it has not in [`BEGIN_WITHIN`] or is over.
    async fn begun(&self) -> Option<(RunBegun, DefaultRun)> {
        let run = self.facts.run();
        let waited = tokio::time::timeout(BEGIN_WITHIN, async {
            loop {
                let events = self.opened.events(run).await.ok()?;
                if events.iter().any(|e| matches!(e, RunEvent::RunEnded(_))) {
                    return None;
                }
                let begun = events.iter().find_map(|e| match e {
                    RunEvent::RunBegun(b) => Some(b.clone()),
                    _ => None,
                });
                if let Some(begun) = begun {
                    return Some((begun, DefaultRun::folded(events)));
                }
                tokio::time::sleep(AGAIN).await;
            }
        })
        .await;
        waited.ok().flatten()
    }

    /// What the agent is to be told now, as the run recorded it for `call`: none if nothing is due, or nothing could be asked.
    pub(super) async fn answer(&self, call: &str, hook: GuidanceHook) -> Option<String> {
        let (begun, run) = self.begun().await?;
        let launch = begun.launch;
        // Guidance that does not come from a library has no role to read.
        if launch.library_home.is_empty() {
            return None;
        }
        let held: BTreeSet<String> = run.guidance_names();
        let config = FileConfig::new(Arc::clone(&self.at.fs), self.at.root.clone())
            .with_libraries(self.at.libraries(&launch.library_home));
        let (role, folder) = (launch.opening.role, launch.opening.directory);
        let reading = tokio::time::timeout(
            READ_WITHIN,
            tokio::task::spawn_blocking(move || {
                config.guidance_reading(&role, Path::new(&folder), &held)
            }),
        )
        .await
        .ok()?
        .ok()??;
        let ask = GuidanceAsk {
            call: call.to_owned(),
            mid_turn: hook.mid_turn,
            blocks: reading
                .blocks
                .iter()
                .map(|block| Piece {
                    name: block.name.clone(),
                    id: crate::session_making::id_of(&block.block),
                    text: block.text.clone(),
                    files: Vec::new(),
                })
                .collect(),
            out: reading.out,
            room: u32::try_from(hook.room).unwrap_or(u32::MAX),
        };
        self.facts
            .guidance_asked(ask, RECORD_WITHIN)
            .await
            .ok()
            .flatten()
    }

    /// A compaction is done: the run is told, so that what it took is due again.
    pub(super) async fn shortened(&self) {
        let _ = tokio::time::timeout(RECORD_WITHIN, self.facts.conversation_shortened()).await;
    }
}

/// The guide of the run that is the agent's now: a run that goes on after a typed clear puts another in its place, and a hook that comes
/// between the clear and that run waits for it.
pub(super) struct Guides {
    state: Mutex<State>,
    changed: tokio::sync::Notify,
}

enum State {
    Is(Arc<Guide>),
    /// A clear was typed and the run that goes on is not made yet; the guide that was, if it is known, for a clear that proves to be
    /// told twice.
    Held(Option<Arc<Guide>>),
}

impl Guides {
    pub(super) fn new(guide: Arc<Guide>) -> Guides {
        Guides {
            state: Mutex::new(State::Is(guide)),
            changed: tokio::sync::Notify::new(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A clear was typed: what is asked from now on waits for the guide of the run that goes on.
    pub(super) fn hold(&self) {
        let mut state = self.state();
        let before = match &*state {
            State::Is(guide) => Some(Arc::clone(guide)),
            State::Held(before) => before.clone(),
        };
        *state = State::Held(before);
    }

    /// The clear proved to be one that was told before: what is asked is answered by the guide that was, unless the run that goes on has
    /// put its own in its place.
    pub(super) fn unhold(&self) {
        let mut state = self.state();
        if let State::Held(Some(guide)) = &*state {
            *state = State::Is(Arc::clone(guide));
            self.changed.notify_waiters();
        }
    }

    /// The run that goes on has its guide.
    pub(super) fn switch(&self, guide: Arc<Guide>) {
        *self.state() = State::Is(guide);
        self.changed.notify_waiters();
    }

    /// The guide of the run that is the agent's now; none if the run that goes on is not there in [`HELD_FOR`].
    pub(super) async fn current(&self) -> Option<Arc<Guide>> {
        tokio::time::timeout(HELD_FOR, async {
            loop {
                let changed = self.changed.notified();
                if let State::Is(guide) = &*self.state() {
                    return Arc::clone(guide);
                }
                changed.await;
            }
        })
        .await
        .ok()
    }
}
