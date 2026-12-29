//! DefaultToWorker: reports the run to its worker, which is another process, as facts: what was handed over, what a turn ended
//! with, how the run ended. The worker's copy of a finished turn's text is cut at [`WORKER_TEXT_LIMIT`] and says so; the run's
//! own record is whole.
//!
//! A failed event of a policy blocks only its own stream (a run's), never another's: the runner holds one stream, or two while
//! the run before it has reports to send, so no number of failed events can reach the 128 streams that suspend a handler.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use angzarr_embedded::v1::Uuid;
use run::domain::{
    AgentStarted, AskEnd, ClearAsked, LimitWaiting, MessageHandedOver, PermissionAsked,
    PermissionEnded, RunBegun, RunOver, StopAsked, TextWritten, TurnEnded,
};
use worker::domain::{
    AskHow, RecordAgentStarted, RecordAskEnded, RecordAsked, RecordClearTaken, RecordHandedOver,
    RecordLimitWaiting, RecordRunEnded, RecordStopTaken, RecordTurnDone, WorkerRoot,
};
use worker_ports::{RunId, WorkerName};

use crate::domain::*;
use crate::facts::LIMIT_UNTIL;
use crate::{ids, WORKER_TEXT_LIMIT};

/// The moments of the process, which have no `Debug` of their own.
#[derive(Clone)]
struct Held(Arc<dyn worker_ports::Moments>);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("moments")
    }
}

/// Which worker and which run a stream of this process is: the events say neither. Built by the life of the process, for the run
/// it began and for the run before it while that one's reports are not through.
#[derive(Default)]
pub struct Names {
    named: Mutex<BTreeMap<Vec<u8>, (WorkerName, RunId)>>,
    moments: Mutex<Option<Held>>,
    clock: Mutex<Option<Arc<dyn worker_ports::Clock>>>,
    /// Where the text of the turn that runs is kept for the daemon.
    tail: Mutex<Option<Arc<crate::Tail>>>,
}

impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Names")
    }
}

impl Names {
    pub fn add(&self, worker: WorkerName, run: RunId) {
        let root = ids::run_uuid(&run);
        self.named
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(root.value.to_vec(), (worker, run));
    }

    /// The moments this process reaches where it tells the worker what it recorded: a scenario holds or kills it there.
    pub fn with_moments(self, moments: Arc<dyn worker_ports::Moments>) -> Names {
        *self.moments.lock().unwrap_or_else(PoisonError::into_inner) = Some(Held(moments));
        self
    }

    /// The clock that stamps what this process tells the worker: ctxloom's, which a scenario moves, since the restarts that follow a
    /// run's end are planned on it. The machine's clock is not compared with it.
    pub fn with_clock(self, clock: Arc<dyn worker_ports::Clock>) -> Names {
        *self.clock.lock().unwrap_or_else(PoisonError::into_inner) = Some(clock);
        self
    }

    /// The moment to tell: the given clock's now, or `recorded` (the event's own) where none was given.
    fn stamp(&self, recorded: angzarr_embedded::Timestamp) -> angzarr_embedded::Timestamp {
        let clock = self
            .clock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        clock.map_or(recorded, |clock| {
            angzarr_embedded::Timestamp::UNIX_EPOCH
                .checked_add(clock.now().since_epoch())
                .unwrap_or(angzarr_embedded::Timestamp::UNIX_EPOCH)
        })
    }

    /// The tail that this process keeps of its run's text, which the policy fills as the run records pieces.
    pub fn with_tail(self, tail: Arc<crate::Tail>) -> Names {
        *self.tail.lock().unwrap_or_else(PoisonError::into_inner) = Some(tail);
        self
    }

    fn reached(&self, worker: &WorkerName, what: &str) {
        let held = self
            .moments
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(Held(moments)) = held {
            moments.reached(worker_ports::Moment::of_worker(worker.as_str(), what));
        }
    }

    fn of(&self, root: &Uuid) -> Option<(WorkerName, RunId)> {
        self.named
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(root.value.as_ref())
            .cloned()
    }
}

#[derive(Clone, Debug, Default)]
pub struct DefaultToWorker {
    pub names: Arc<Names>,
}

type Said = Result<Outputs<ToWorkerSends>, Bug>;

/// What the worker is told of the answer of a turn that was over when the run began: the conversation's words, and where it had none
/// a line that says so, so that the orchestrator is not told of an empty answer.
pub const NO_ANSWER: &str =
    "[the answer of this turn could not be read from the agent's conversation]";

fn taken_answer(answer: &str) -> String {
    if answer.is_empty() {
        NO_ANSWER.to_owned()
    } else {
        worker_copy(answer)
    }
}

/// `text` as the worker's copy holds it.
fn worker_copy(text: &str) -> String {
    runner_wire::limits::worker_copy(text)
}

fn turn_end(how: words::domain::TurnEnd) -> words::domain::TurnEnd {
    use words::domain::TurnEnd as Of;
    use words::domain::TurnEnd as To;
    match how {
        Of::Answered => To::Answered,
        Of::Failed => To::Failed,
        Of::Cut => To::Cut,
        Of::Limit => To::Limit,
    }
}

fn ending(ending: words::domain::Ending) -> words::domain::Ending {
    use words::domain::Ending as Of;
    use words::domain::Ending as To;
    match ending {
        Of::Exited => To::Exited,
        Of::Killed => To::Killed,
        Of::Stopped => To::Stopped,
        Of::CouldNotStart => To::CouldNotStart,
        Of::Limit => To::Limit,
        Of::Lost => To::Lost,
        Of::Cleared => To::Cleared,
        Of::RecordDamaged => To::RecordDamaged,
        Of::Upgrade => To::Upgrade,
        Of::OldAgentRuns => To::OldAgentRuns,
        Of::GuardLost => To::GuardLost,
        Of::StartRefused => To::StartRefused,
    }
}

/// What an ask would do, as the worker's copy holds it: whole up to the limit of one text, and above it cut at a character with a line
/// that says so, never refused (the run's own record is whole). The program sent it as it did; only its length is changed.
pub(crate) fn ask_copy(input: &[u8]) -> Vec<u8> {
    if input.len() <= WORKER_TEXT_LIMIT {
        return input.to_vec();
    }
    worker_copy(&String::from_utf8_lossy(input)).into_bytes()
}

/// The seconds in `limit-until:N ...` at the head of an end's detail.
fn limit_until(detail: &str) -> Option<angzarr_embedded::Timestamp> {
    let rest = detail.strip_prefix(LIMIT_UNTIL)?;
    let seconds: i64 = rest.split(' ').next()?.parse().ok()?;
    Some(angzarr_embedded::Timestamp::constant(seconds, 0))
}

impl ToWorker for DefaultToWorker {
    /// The agent has started in a conversation, which is the worker's to know even when this runner is killed in the first run.
    fn agent_started(&self, event: &AgentStarted, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordAgentStarted {
                run: run.to_string(),
                conversation: event.conversation.clone(),
            },
        ))
    }

    /// What the agent's conversation held at the start was given in the run before, and the worker knows it so: it is told that it
    /// is handed over in this run (so that nothing offers it again), and, when the turn that took it is over, answered.
    fn run_begun(&self, event: &RunBegun, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        let root = || WorkerRoot::of(ids::worker_root(&worker));
        let mut out = Outputs::new();
        let answered = event.answered.iter().flat_map(|a| &a.messages);
        for message in event.taken.iter().chain(answered) {
            out = out.send_to(
                root(),
                RecordHandedOver {
                    run: run.to_string(),
                    message: message.clone(),
                },
            );
        }
        for answered in &event.answered {
            out = out.send_to(
                root(),
                RecordTurnDone {
                    run: run.to_string(),
                    messages: answered.messages.clone(),
                    how: words::domain::TurnEnd::Answered,
                    text: taken_answer(&answered.text),
                    turn: 0,
                    pieces: 0,
                },
            );
        }
        Ok(out)
    }

    /// A piece of the turn's text is the run's record, and the worker is told nothing of it: it is kept in this process's tail, and
    /// the daemon is told it over the wire (`tail::tell`).
    fn text_written(&self, event: &TextWritten, ctx: &PolicyContext) -> Said {
        if let Some((_, run)) = self.names.of(ctx.source_root()) {
            let tail = self
                .names
                .tail
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(tail) = tail {
                tail.put(run.as_str(), event.turn, event.offset, &event.text);
            }
        }
        Ok(Outputs::new())
    }

    fn message_handed_over(&self, event: &MessageHandedOver, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordHandedOver {
                run: run.to_string(),
                message: event.message.clone(),
            },
        ))
    }

    /// An ask is the worker's to know: it makes the person's entry. The worker is told once for each call (a repeat records nothing there).
    fn permission_asked(&self, event: &PermissionAsked, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordAsked {
                run: run.to_string(),
                call: event.call.clone(),
                tool: event.tool.clone(),
                input: ask_copy(&event.input),
                options: event.options.clone(),
                at: event.at,
                until: event.until,
            },
        ))
    }

    /// How the run ended an ask. An ask that nobody answered is declined here, and a scenario may hold the runner before the worker is
    /// told: the agent has been told by then, the person has not.
    fn permission_ended(&self, event: &PermissionEnded, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        let how = match event.how {
            AskEnd::Answered => AskHow::Answered,
            AskEnd::Declined => AskHow::Declined,
            AskEnd::Closed => AskHow::Closed,
        };
        if how == AskHow::Declined {
            self.names.reached(&worker, "ask-declined");
        }
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordAskEnded {
                run: run.to_string(),
                call: event.call.clone(),
                how,
                option: event.option.clone(),
                at: ctx.recorded_at(),
            },
        ))
    }

    fn turn_ended(&self, event: &TurnEnded, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordTurnDone {
                run: run.to_string(),
                messages: event.messages.clone(),
                how: turn_end(event.how),
                text: worker_copy(&event.text),
                turn: event.turn,
                pieces: event.pieces,
            },
        ))
    }

    fn run_over(&self, event: &RunOver, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        // The run's end is recorded here and the worker is not told yet.
        self.names.reached(&worker, "end-recorded");
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordRunEnded {
                run: run.to_string(),
                ending: ending(event.ending),
                code: event.code,
                signal: event.signal,
                at: self.names.stamp(ctx.recorded_at()),
                limit_until: limit_until(&event.detail)
                    .unwrap_or(angzarr_embedded::Timestamp::UNIX_EPOCH),
                // Why a run could not start is what the host said; for no other end is the detail the worker's to keep.
                detail: match event.ending {
                    words::domain::Ending::CouldNotStart | words::domain::Ending::RecordDamaged => {
                        event.detail.clone()
                    }
                    _ => String::new(),
                },
            },
        ))
    }

    /// The run's program is at its usage limit and waits it out: the worker shows it, and ends nothing.
    fn limit_waiting(&self, event: &LimitWaiting, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordLimitWaiting {
                run: run.to_string(),
                until: event.until,
            },
        ))
    }

    /// The run recorded that a stop was asked of it: that is the stop taken, which the daemon waits for before it answers the stop.
    /// Told once for each run (the worker records the first); a daemon that is away holds it, and it is told when it is back.
    fn stop_asked(&self, _: &StopAsked, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordStopTaken {
                run: run.to_string(),
                at: self.names.stamp(ctx.recorded_at()),
            },
        ))
    }

    /// The run recorded that a clear was asked of it: that is the clear taken (the run's end is the clear itself, and follows).
    fn clear_asked(&self, _: &ClearAsked, ctx: &PolicyContext) -> Said {
        let Some((worker, run)) = self.names.of(ctx.source_root()) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ids::worker_root(&worker)),
            RecordClearTaken {
                run: run.to_string(),
                at: self.names.stamp(ctx.recorded_at()),
            },
        ))
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}

/// How long a report waits for the worker's answer before the call fails. The runner's own limit, not angzarr's.
pub const REPORT_WITHIN: Duration = Duration::from_secs(10);

#[cfg(test)]
#[path = "default_to_worker.test.rs"]
mod tests;
