//! The run, folded from its events.

use crate::{EndCause, Face, Grant, Lease, RunEvent, RunMode, RunnerStartedRecorded, TurnDelivery};

/// The runs domain's name: every run stream's `Cover.domain`.
pub const RUN_DOMAIN: &str = "runs";

/// The run, folded from its events.
///
/// The footprint rides in `grant` (stamped at the enqueue, then extended in
/// order by each `GrantExtended`), so the gate's record is this state's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunState {
    pub session: String,
    /// The session's owner and own name, as the enqueue recorded them: what
    /// the turn-end events copy for the policy that tells the owner.
    pub owner: Option<crate::Requester>,
    pub harp: String,
    /// The engine the run is for, as the enqueue recorded it.
    pub engine: String,
    /// What the run's context was last assembled from, and the epoch of that
    /// recording: path → content id, re-recorded within the run when its
    /// context is replaced.
    pub loadout: Option<crate::Loadout>,
    pub loadout_epoch: u32,
    /// Every tree a recorded loadout drew on, sorted: the run's views, which
    /// its end closes.
    pub viewed_trees: Vec<String>,
    pub incarnation: u32,
    pub mode: Option<RunMode>,
    /// How the run is faced, as its enqueue recorded it; none reads as
    /// driven.
    pub face: Option<Face>,
    /// What the launcher said of the runner it started (runtime, workspace,
    /// pid), once it did.
    pub runner_started: Option<RunnerStartedRecorded>,
    /// A terminal launch was prepared for the run's frontend.
    pub launch_prepared: bool,
    /// The sequence of the `TurnQueued` event of the turn in flight (plan
    /// 4.3: the turn number is a per-stream position, the cause): the first
    /// of `turns`.
    pub turn_in_flight: Option<u64>,
    /// Every turn queued and not yet ended, oldest first (S-b): the one in
    /// flight, then the cuts queued behind it.
    pub turns: Vec<OpenTurn>,
    pub stop_requested: bool,
    /// Why the stop was asked (`closed`, `stopped`, `drained`) and by whom
    /// (absent, the user); empty until it was.
    pub stop_cause: String,
    pub stop_requester: Option<crate::Requester>,
    /// The ids of the clears queued on the run, so one is queued once.
    pub clears: Vec<String>,
    /// How many times in a row the engine refused each message, by id.
    pub refusals: std::collections::BTreeMap<String, u32>,
    /// The ids of the messages the feed gave up on: undeliverable, owed to no run again.
    pub given_up: Vec<String>,
    pub ended: Option<EndCause>,
    /// What the run was given, as its `RunEnqueued` journaled it (step 9):
    /// none on a run enqueued before the record existed.
    pub grant: Option<Grant>,
    /// The lease the run is held by: none until one was taken.
    pub lease: Option<Lease>,
    /// What the run is for when it is a distill's, as its `RunEnqueued`
    /// recorded it (the spec's purpose).
    pub distill: Option<crate::DistillPurpose>,
    /// The answer of the last turn that completed.
    pub answer: Option<String>,
    /// A distill's answer was written, or refused, and recorded as such.
    pub distill_written: bool,
    /// What the run is for when it is a session's titler, as its
    /// `RunEnqueued` recorded it.
    pub title: Option<crate::TitlePurpose>,
    /// What the daemon said of the run after its end was recorded.
    pub noticed: bool,
    /// The digest of the bootstrap token minted for the run's runner, once
    /// recorded.
    pub bootstrap_digest: Option<Vec<u8>>,
    /// The digest of the attach key the bootstrap exchange issued, once
    /// recorded: what the runner's gate admits the runner by.
    pub attach_digest: Option<Vec<u8>>,
    /// A completed turn named a native session: the engine's session was
    /// bound.
    pub native_bound: bool,
    /// The permission asks the run holds, oldest first, settled ones included.
    pub asks: Vec<crate::RunAsk>,
}

impl RunState {
    /// The ids of the messages the run's end owes a run again: those of the
    /// turns queued and not ended, oldest first, once each, that were never
    /// fed. A message recorded fed was handed to the engine (rule 6: recorded
    /// before the hand), so it is consumed and never owed again; the messages
    /// of a turn the engine started are taken too.
    pub fn unfinished(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for open in &self.turns {
            let own: &[String] = if open.started { &[] } else { &open.message_ids };
            for id in own {
                if !open.fed.contains(id) && !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        ids
    }

    /// The ids of the messages of the turns queued and not ended, oldest first, once each, fed or
    /// started or not: what a LOST run's turns never answered. A turn the engine started may have
    /// been partly done; its messages are owed too, as a retry ([`RunState::lost_messages`]). A
    /// message the feed gave up on is owed to no run.
    pub fn unanswered(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for open in &self.turns {
            for id in &open.message_ids {
                if !ids.contains(id) && !self.given_up.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        ids
    }

    /// The messages `ids` with the delivery and requester each came with, and the retry mark of
    /// the turn that carried it: set for `lost` ones whose turn the engine had started.
    fn owed_with(&self, ids: Vec<String>, lost: bool) -> Vec<crate::OwedMessage> {
        ids.into_iter()
            .map(|id| {
                self.turns
                    .iter()
                    .flat_map(|open| open.messages.iter().map(move |message| (open, message)))
                    .find(|(_, message)| message.message_id == id)
                    .map(|(open, message)| crate::OwedMessage {
                        retry: message.retry || (lost && open.started),
                        ..message.clone()
                    })
                    .unwrap_or(crate::OwedMessage {
                        message_id: id,
                        delivery: crate::TurnDelivery::Wake,
                        requester: None,
                        retry: false,
                    })
            })
            .collect()
    }

    /// [`RunState::unanswered`] with the delivery and requester each message came with, those of
    /// a started turn marked as a retry of a lost turn: what a LOST run's end owes again.
    pub fn lost_messages(&self) -> Vec<crate::OwedMessage> {
        self.owed_with(self.unanswered(), true)
    }

    /// [`RunState::unfinished`] with the delivery and requester each message
    /// came with, so what the run's end owes is handed back as it was sent.
    pub fn unfinished_messages(&self) -> Vec<crate::OwedMessage> {
        self.owed_with(self.unfinished(), false)
    }
}

/// A turn queued and not yet ended (S-b).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenTurn {
    /// The sequence of its `TurnQueued` event.
    pub turn: u64,
    /// The session's messages it carries: its key.
    pub message_ids: Vec<String>,
    pub delivery: TurnDelivery,
    /// Whether the engine started it: its own messages are taken.
    pub started: bool,
    /// The messages of it recorded fed: handed to the engine, so consumed.
    pub fed: Vec<String>,
    /// Each message of it with the delivery and requester it came with: what
    /// the run's end owes again keeps both.
    pub messages: Vec<crate::OwedMessage>,
}

/// The turn `queued` opens, queued at `sequence`.
fn opened(sequence: u64, queued: &crate::TurnQueued) -> OpenTurn {
    OpenTurn {
        turn: sequence,
        message_ids: queued.message_ids.clone(),
        delivery: queued.delivery,
        started: false,
        fed: Vec::new(),
        messages: queued
            .message_ids
            .iter()
            .map(|id| crate::OwedMessage {
                message_id: id.clone(),
                delivery: queued.delivery,
                requester: queued.requester.clone(),
                retry: queued.retry,
            })
            .collect(),
    }
}

/// The messages `refused` names were not handed to the engine after all: each
/// is fed no more, so a run's end owes it again.
fn mark_refused(state: &mut RunState, refused: &crate::FeedRefused) {
    for open in &mut state.turns {
        open.fed.retain(|id| !refused.message_ids.contains(id));
    }
    for id in &refused.message_ids {
        *state.refusals.entry(id.clone()).or_insert(0) += 1;
    }
}

/// The messages `fed` names were handed to the engine: each is consumed by
/// the open turn that holds it.
fn mark_fed(state: &mut RunState, fed: &crate::TurnFed) {
    consume(state, &fed.message_ids);
}

/// `message_ids` are consumed (handed to the engine, or given up on) by the open turn that holds
/// each, and the refusals counted against them start again.
fn consume(state: &mut RunState, message_ids: &[String]) {
    for id in message_ids {
        state.refusals.remove(id);
    }
    for open in &mut state.turns {
        let held: Vec<String> = message_ids
            .iter()
            .filter(|id| open.message_ids.contains(id))
            .filter(|id| !open.fed.contains(id))
            .cloned()
            .collect();
        open.fed.extend(held);
    }
}

/// The engine took the turn's own messages: the turn named by its number,
/// else by them, is started.
fn mark_started(state: &mut RunState, started: &crate::TurnStartedRecorded) {
    for open in &mut state.turns {
        if (started.turn != 0 && open.turn == started.turn)
            || open
                .message_ids
                .iter()
                .any(|id| started.message_ids.contains(id))
        {
            open.started = true;
        }
        // Whatever message the start names, own or a steer once held, is
        // taken: consumed, never owed again.
        let taken: Vec<String> = started
            .message_ids
            .iter()
            .filter(|id| open.message_ids.contains(id))
            .filter(|id| !open.fed.contains(id))
            .cloned()
            .collect();
        open.fed.extend(taken);
    }
}

/// Fold `event`, the page at `sequence` of the run's stream, into `state`:
/// what the aggregate's appliers do, one place, so a reader of the stream
/// (a launcher's, the daemon's) folds as the aggregate does. Pure.
pub fn apply(
    state: &mut RunState,
    event: &RunEvent,
    sequence: u64,
    recorded: Option<angzarr_embedded::Timestamp>,
) {
    fold(state, event, sequence, recorded);
    state.turn_in_flight = state.turns.first().map(|open| open.turn);
}

fn fold(
    state: &mut RunState,
    event: &RunEvent,
    sequence: u64,
    recorded: Option<angzarr_embedded::Timestamp>,
) {
    match event {
        RunEvent::RunEnqueued(enqueued) => {
            state.session = enqueued.session.clone();
            state.incarnation = enqueued.incarnation;
            state.mode = Some(enqueued.mode);
            state.face = enqueued.face;
            state.owner = enqueued.owner.clone();
            state.harp = enqueued.harp.clone();
            state.engine = enqueued.engine.clone();
            state.grant = enqueued.grant.clone();
            state.distill = enqueued.spec.as_ref().and_then(|spec| spec.distill.clone());
            state.title = enqueued.spec.as_ref().and_then(|spec| spec.title.clone());
        }
        RunEvent::RunCredentialIssued(issued) => match issued.kind {
            crate::CredentialKind::Bootstrap => {
                state.bootstrap_digest = Some(issued.digest.clone())
            }
            crate::CredentialKind::Attach => state.attach_digest = Some(issued.digest.clone()),
        },
        RunEvent::LaunchPrepared(_) => state.launch_prepared = true,
        RunEvent::RunnerStartedRecorded(started) => state.runner_started = Some(started.clone()),
        // The turn in flight is the sequence of its `TurnQueued` event (plan 4.3).
        RunEvent::TurnQueued(queued) => state.turns.push(opened(sequence, queued)),
        // The pending-messages model folds it; the run's own state does not.
        RunEvent::TurnStartedRecorded(started) => mark_started(state, started),
        RunEvent::TurnFed(fed) => mark_fed(state, fed),
        RunEvent::ClearQueued(queued) => state.clears.push(queued.clear_id.clone()),
        RunEvent::ClearFed(_) => {}
        // What the engine reported of a feed: said to the sender, folded by nothing.
        RunEvent::InterruptObserved(_) => {}
        // The runner holds the right; the run's state keeps nothing of it.
        RunEvent::OutageWarnGated(_) => {}
        // Given up: the run owes them no more, and the count starts again.
        // The message is consumed as undeliverable, so the run's end never owes it to another
        // run: given up is terminal.
        RunEvent::FeedGaveUp(gave) => {
            consume(state, &gave.message_ids);
            state.given_up.extend(gave.message_ids.iter().cloned());
        }
        RunEvent::FeedRefused(refused) => mark_refused(state, refused),
        // A later epoch replaces the loadout; an earlier one (a recording
        // that arrived late) leaves it.
        RunEvent::LoadoutRecorded(recorded) => {
            state
                .viewed_trees
                .extend(recorded.loadout.trees.iter().cloned());
            state.viewed_trees.sort();
            state.viewed_trees.dedup();
            if state.loadout.is_none() || recorded.epoch >= state.loadout_epoch {
                state.loadout = Some(recorded.loadout.clone());
                state.loadout_epoch = recorded.epoch;
            }
        }
        RunEvent::TurnConcluded(concluded) => turn_concluded(state, concluded),
        RunEvent::DistillWritten(_) => state.distill_written = true,
        // Addressed to the answer's target: no state of the run's own.
        RunEvent::TitleAnswered(_) | RunEvent::DistillAnswered(_) => {}
        // What the engine's hooks observed: transcript, no state of the run.
        RunEvent::PromptSubmitted(_)
        | RunEvent::AssistantTextShown(_)
        | RunEvent::ToolCalled(_)
        | RunEvent::ToolStarted(_)
        | RunEvent::TurnEnded(_)
        | RunEvent::Compacted(_)
        | RunEvent::CaptureGapped(_)
        | RunEvent::ConversationCleared(_)
        | RunEvent::ToolFailed(_)
        | RunEvent::TurnFailed(_)
        | RunEvent::SubagentStarted(_)
        | RunEvent::SubagentStopped(_)
        | RunEvent::Notified(_)
        | RunEvent::DrainRequested(_)
        | RunEvent::ToolDenied(_)
        | RunEvent::EngineSessionEnded(_)
        | RunEvent::ElicitationAsked(_)
        | RunEvent::ElicitationAnswered(_)
        | RunEvent::PromptExpanded(_)
        | RunEvent::InstructionsLoaded(_)
        | RunEvent::TaskCreated(_)
        | RunEvent::TaskCompleted(_) => {}
        RunEvent::StopRequested(stop) => stop_requested(state, stop),
        RunEvent::RunEnded(ended) => state.ended = Some(ended.cause),
        RunEvent::LeaseTaken(taken) => state.lease = Some(lease_taken(taken, recorded)),
        RunEvent::RunNoticed(_) => state.noticed = true,
        RunEvent::GrantExtended(extended) => crate::grants::fold_extended(state, extended),
        RunEvent::RunAsked(_) | RunEvent::RunAskSettled(_) => {
            crate::asks::fold(state, event, recorded)
        }
    }
}

/// A turn concluded: it is no longer open, whatever its outcome; a completed one also says its
/// answer and whether a native session was bound.
fn turn_concluded(state: &mut RunState, concluded: &crate::TurnConcluded) {
    if let crate::TurnConcludedOutcome::Completed(completed) = &concluded.outcome {
        state.answer = Some(completed.answer.clone());
        state.native_bound |= !completed.native_key.is_empty();
    }
    free_the_gate(state, concluded.turn, &concluded.message_ids);
}

/// Whether a stop of this `cause` leaves the child to be re-hosted (the daemon's
/// own hand-over, `drained`, or restart, `restarted`): every other cause, an
/// empty one included (a plain stop), ends it for good.
pub fn rehosts_after(cause: &str) -> bool {
    matches!(cause, "drained" | "restarted")
}

/// A stop asked: why, and by whom (a stop with no cause is a plain one).
fn stop_requested(state: &mut RunState, stop: &crate::StopRequested) {
    state.stop_requested = true;
    state.stop_cause = if stop.cause.is_empty() {
        "stopped".to_string()
    } else {
        stop.cause.clone()
    };
    state.stop_requester = stop.requester.clone();
}

/// The lease a take records, expiring a time to live after the page's instant.
fn lease_taken(taken: &crate::LeaseTaken, recorded: Option<angzarr_embedded::Timestamp>) -> Lease {
    Lease {
        holder: taken.holder.clone(),
        ttl_seconds: taken.ttl_seconds,
        expires: recorded.map(|at| crate::lease_expires(at, taken.ttl_seconds)),
    }
}

/// A turn that completed or failed is no longer open: the one holding the
/// first of its messages, else (a turn of no message, the one-shot's) the one
/// of its number; an end matching no open turn frees nothing. So is every
/// other open turn whose messages the end names all ([`rode`]): a steer the
/// engine read inside the turn it ended. The turn in flight is then the first
/// still open.
fn free_the_gate(state: &mut RunState, turn: u64, message_ids: &[String]) {
    let at = match message_ids.first() {
        Some(id) => state.turns.iter().position(|t| t.message_ids.contains(id)),
        None => state.turns.iter().position(|t| t.turn == turn),
    };
    let Some(at) = at else {
        return;
    };
    state.turns.remove(at);
    state
        .turns
        .retain(|open| !rode(&open.message_ids, message_ids));
}

/// Whether a turn queued for `own` rode the turn that ended naming `ended`:
/// the end names every message of it. The engine alone knows a steer joined
/// the turn in flight, and says so by that end; one it did not read in time
/// starts the next turn, and is named by that turn's start and end instead.
pub fn rode(own: &[String], ended: &[String]) -> bool {
    !own.is_empty() && own.iter().all(|id| ended.contains(id))
}
