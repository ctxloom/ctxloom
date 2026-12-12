//! The run, folded from its events.

use crate::{EndCause, Face, Grant, Lease, RunEvent, RunMode, RunnerStartedRecorded, TurnDelivery};

/// The runs domain's name: every run stream's `Cover.domain`.
pub const RUN_DOMAIN: &str = "runs";

/// The run, folded from its events.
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
    /// steers taken into it, once each. The own messages of a turn the engine
    /// started are taken, so they are not owed.
    pub fn unfinished(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for id in self.turns.iter().flat_map(|open| {
            let own: &[String] = if open.started { &[] } else { &open.message_ids };
            own.iter().chain(open.joined.iter())
        }) {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids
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
    }
}

/// The engine took the turn's own messages: the turn named by its number,
/// else by them, is started.
fn mark_started(state: &mut RunState, started: &crate::TurnStartedRecorded) {
    for open in state.turns.iter_mut().filter(|open| {
        (started.turn != 0 && open.turn == started.turn)
            || open
                .message_ids
                .iter()
                .any(|id| started.message_ids.contains(id))
    }) {
        open.started = true;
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
        RunEvent::MessagesJoined(joined) => {
            if let Some(open) = state.turns.iter_mut().find(|t| t.turn == joined.turn) {
                open.joined.extend(joined.message_ids.iter().cloned());
            }
        }
        // The buffer of unfed turns folds it; the run's own state does not.
        RunEvent::TurnStartedRecorded(started) => mark_started(state, started),
        RunEvent::TurnFed(_) | RunEvent::FeedRefused(_) => {}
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
        RunEvent::TurnCompletedRecorded(completed) => {
            state.answer = Some(completed.answer.clone());
            state.native_bound |= !completed.native_key.is_empty();
            free_the_gate(state, completed.turn, &completed.message_ids);
        }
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
        RunEvent::RunAsked(_)
        | RunEvent::RunAskAnswered(_)
        | RunEvent::RunAskExpired(_)
        | RunEvent::RunAskWithdrawn(_) => crate::asks::fold(state, event, recorded),
    }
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
