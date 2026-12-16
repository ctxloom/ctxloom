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
    pub runner_attached: bool,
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
    /// How many summary claims the model has recorded: advisory evidence, no
    /// transition (owner ruling 2026-11-04, item 16).
    pub summaries: u32,
    /// The ids of the clears queued on the run, so one is queued once.
    pub clears: Vec<String>,
    /// How many times in a row the engine refused each message, by id.
    pub refusals: std::collections::BTreeMap<String, u32>,
    /// The turn of the model's final claim, if it made one. A CLAIM: the run
    /// stays live and its next turn queueable.
    pub final_reported: Option<u64>,
    pub ended: Option<EndCause>,
    /// What the run was given, as its `RunEnqueued` journaled it (step 9):
    /// none on a run enqueued before the record existed.
    pub grant: Option<Grant>,
    /// The lease the run is held by: none until one was taken and after it
    /// was released.
    pub lease: Option<Lease>,
    /// The last text its holder was told.
    pub told: Option<String>,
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
    /// A titler's answer was offered, or found unusable, and recorded as such.
    pub title_written: bool,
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
    /// turns queued and not ended, oldest first, each turn's own then the
    /// steers taken into it, once each, that were never fed. A message
    /// recorded fed was handed to the engine (rule 6: recorded before the
    /// hand), so it is consumed and never owed again; the own messages of a
    /// turn the engine started are taken too.
    pub fn unfinished(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for open in &self.turns {
            let own: &[String] = if open.started { &[] } else { &open.message_ids };
            for id in own.iter().chain(open.joined.iter()) {
                if !open.fed.contains(id) && !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        ids
    }

    /// [`RunState::unfinished`] with the delivery and requester each message
    /// came with, so what the run's end owes is handed back as it was sent.
    pub fn unfinished_messages(&self) -> Vec<crate::OwedMessage> {
        self.unfinished()
            .into_iter()
            .map(|id| {
                self.turns
                    .iter()
                    .flat_map(|open| open.messages.iter())
                    .find(|message| message.message_id == id)
                    .cloned()
                    .unwrap_or(crate::OwedMessage {
                        message_id: id,
                        delivery: crate::TurnDelivery::Wake,
                        requester: None,
                    })
            })
            .collect()
    }
}

/// A turn queued and not yet ended (S-b).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenTurn {
    /// The sequence of its `TurnQueued` event.
    pub turn: u64,
    /// The session's messages it carries: its key.
    pub message_ids: Vec<String>,
    /// The messages of steers taken into it, in order: they ride this turn,
    /// and an end naming one ends it.
    pub joined: Vec<String>,
    pub delivery: TurnDelivery,
    /// Whether an interrupt or an urgent asked it to be cut.
    pub interrupt_requested: bool,
    /// Whose message asked it (absent, the user).
    pub interrupted_by: Option<crate::Requester>,
    /// Whether the engine started it: its own messages are taken.
    pub started: bool,
    /// The messages of it (its own and its joined steers) recorded fed: handed
    /// to the engine, so consumed.
    pub fed: Vec<String>,
    /// Each message of it (its own and its joined steers) with the delivery
    /// and requester it came with: what the run's end owes again keeps both.
    pub messages: Vec<crate::OwedMessage>,
}

/// The turn `queued` opens, queued at `sequence`.
fn opened(sequence: u64, queued: &crate::TurnQueued) -> OpenTurn {
    OpenTurn {
        turn: sequence,
        message_ids: queued.message_ids.clone(),
        joined: Vec::new(),
        delivery: queued.delivery,
        interrupt_requested: false,
        interrupted_by: None,
        started: false,
        fed: Vec::new(),
        messages: queued
            .message_ids
            .iter()
            .map(|id| crate::OwedMessage {
                message_id: id.clone(),
                delivery: queued.delivery,
                requester: queued.requester.clone(),
            })
            .collect(),
    }
}

/// A steer joins the open turn it names: its messages ride that turn, and
/// are kept with the delivery and requester they came with.
fn join(state: &mut RunState, joined: &crate::MessagesJoined) {
    let Some(open) = state.turns.iter_mut().find(|t| t.turn == joined.turn) else {
        return;
    };
    open.joined.extend(joined.message_ids.iter().cloned());
    open.messages
        .extend(joined.message_ids.iter().map(|id| crate::OwedMessage {
            message_id: id.clone(),
            delivery: crate::TurnDelivery::Steer,
            requester: joined.requester.clone(),
        }));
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
    for id in &fed.message_ids {
        state.refusals.remove(id);
    }
    for open in &mut state.turns {
        let held: Vec<String> = fed
            .message_ids
            .iter()
            .filter(|id| open.message_ids.contains(id) || open.joined.contains(id))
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
            .filter(|id| open.message_ids.contains(id) || open.joined.contains(id))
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
        RunEvent::RunnerAttachedRecorded(_) => state.runner_attached = true,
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
        RunEvent::InterruptRequested(interrupt) => {
            if let Some(open) = state.turns.iter_mut().find(|t| t.turn == interrupt.turn) {
                open.interrupt_requested = true;
                open.interrupted_by = interrupt.requester.clone();
            }
        }
        // A joined message rides the turn it joined: the turn's end names it.
        RunEvent::MessagesJoined(joined) => join(state, joined),
        // The pending-messages model folds it; the run's own state does not.
        RunEvent::TurnStartedRecorded(started) => mark_started(state, started),
        RunEvent::TurnFed(fed) => mark_fed(state, fed),
        RunEvent::ClearQueued(queued) => state.clears.push(queued.clear_id.clone()),
        RunEvent::ClearFed(_) => {}
        // The runner holds the right; the run's state keeps nothing of it.
        RunEvent::OutageWarnGranted(_) | RunEvent::OutageWarnWithdrawn(_) => {}
        // Given up: the run owes them no more, and the count starts again.
        RunEvent::FeedGaveUp(gave) => {
            for id in &gave.message_ids {
                state.refusals.remove(id);
            }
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
        RunEvent::TurnCompletedRecorded(completed) => turn_completed(state, completed),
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
        | RunEvent::ToolDenied(_)
        | RunEvent::EngineSessionEnded(_)
        | RunEvent::ElicitationAsked(_)
        | RunEvent::ElicitationAnswered(_)
        | RunEvent::PromptExpanded(_)
        | RunEvent::InstructionsLoaded(_)
        | RunEvent::TaskCreated(_)
        | RunEvent::TaskCompleted(_) => {}
        RunEvent::TitleWritten(_) => state.title_written = true,
        RunEvent::TurnFailedRecorded(failed) => {
            free_the_gate(state, failed.turn, &failed.message_ids);
        }
        RunEvent::StopRequested(stop) => stop_requested(state, stop),
        RunEvent::TurnInterrupted(cut) => free_the_gate(state, cut.turn, &cut.message_ids),
        RunEvent::SummaryReportedRecorded(_) => state.summaries += 1,
        RunEvent::FinalReportedRecorded(reported) => state.final_reported = Some(reported.turn),
        RunEvent::RunEnded(ended) => state.ended = Some(ended.cause),
        RunEvent::LeaseTaken(taken) => state.lease = Some(lease_taken(taken, recorded)),
        // A renewal and a grace are no longer recorded: stores written before
        // that hold them, and they move nothing (liveness is the daemon's).
        RunEvent::LeaseRenewed(_) | RunEvent::LeaseGraced(_) => {}
        RunEvent::LeaseReleased(_) => state.lease = None,
        RunEvent::HolderNotified(told) => state.told = Some(told.text.clone()),
        RunEvent::RunNoticed(_) => state.noticed = true,
        RunEvent::GrantExtended(extended) => crate::grants::fold_extended(state, extended),
        RunEvent::RunAsked(_)
        | RunEvent::RunAskAnswered(_)
        | RunEvent::RunAskExpired(_)
        | RunEvent::RunAskWithdrawn(_) => crate::asks::fold(state, event, recorded),
    }
}

/// A turn completed: its answer, whether a native session was bound, and the
/// gate it held freed.
fn turn_completed(state: &mut RunState, completed: &crate::TurnCompletedRecorded) {
    state.answer = Some(completed.answer.clone());
    state.native_bound |= !completed.native_key.is_empty();
    free_the_gate(state, completed.turn, &completed.message_ids);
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
/// of its number; an end matching no open turn frees nothing. The turn in
/// flight is then the first still open.
fn free_the_gate(state: &mut RunState, turn: u64, message_ids: &[String]) {
    let at = match message_ids.first() {
        Some(id) => state
            .turns
            .iter()
            .position(|t| t.message_ids.contains(id) || t.joined.contains(id)),
        None => state.turns.iter().position(|t| t.turn == turn),
    };
    if let Some(at) = at {
        state.turns.remove(at);
    }
}
