//! A long-lived claude child's conversation (D15): what is written to
//! `claude -p --input-format stream-json` and what its
//! `--output-format stream-json --verbose --replay-user-messages` stream
//! means. Pure: the process is [`crate::child`]'s; this says, for each thing
//! asked and each line read, the lines to write and what was observed.
//!
//! One turn is in claude at a time. Each message is written as a user message
//! carrying its ctxloom id as `uuid`, so a turn's `result` (its
//! `user_message_uuids`) says which messages the turn answered. The delivery
//! says when and how it is written:
//!
//! - wake: written when idle, else held, in order, and written when the turn
//!   in flight ends (its `result`);
//! - steer: idle, a wake; to a turn in flight, written AT ONCE with
//!   `priority:"next"`, so claude reads it after the running tool calls
//!   finish, inside the same turn (the echo before the `result` is a join,
//!   not a new turn); a turn that ends first does not answer it, and claude
//!   starts the next turn on it by itself;
//! - urgent: idle, a wake; to a turn in flight, written at once with
//!   `priority:"now"`, so claude ends the turn at its next point (a running
//!   tool finishes) without an error and starts the next turn on it by
//!   itself;
//! - interrupt: idle, a wake; to a turn in flight, the interrupt control
//!   request is written and the message is held FIRST (after any earlier
//!   interrupt): claude kills the running tool and the message gets its own
//!   turn once the cut turn's `result` arrives;
//! - clear: `/clear` as a user message, when idle, else held in order; claude
//!   runs it locally (`conversation_reset`, a new `session_id`, a `result`
//!   with no model turn). A message sent while a clear is in flight is held.
//!
//! Read: the first `system`/`init` is [`ChildObservation::Started`]; the
//! echo of the message given (`isReplay`) starts its turn, and the echo of a
//! message written to a turn in flight starts nothing; `result` ends the
//! turn in flight once it was echoed (or the clear), a failure echoed or not:
//! a `result` of a prompt a hook blocked, which claude never submitted, ends
//! nothing; a turn ended by `aborted_*` is [`TurnOutcome::Cut`];
//! `control_response` answers an interrupt.
//! A `text_delta` of the turn's own is [`ChildObservation::Said`]: how fine the pieces are is the program's.
//! Everything else (other deltas, assistant and tool messages, hook and rate-limit
//! notices) is skipped: a child's words are its hooks' (owner ruling 51).

use agent_feed_port::FeedError;
use std::collections::{BTreeSet, VecDeque};

use agent_feed_port::{ChildMessage, MessageDelivery, Queued};
use engine_ports::{ChildObservation, Exit, FailureClass, TurnOutcome};
use surface_ports::Json;

/// The words that claude's `result` holds for a prompt that a hook blocked, measured on 2.1.358 (28 December, Haiku, a throwaway home):
/// a hook that exits 2 and one that answers `decision: block` say "UserPromptSubmit operation blocked by hook: ..."; one that answers
/// `continue: false` says "Operation stopped by hook: ...". No echo comes in any of the three `[inferred]`.
const BLOCKED_BY_HOOK: [&str; 2] = ["operation blocked by hook", "operation stopped by hook"];

/// What claude's `/clear` is, sent as a user message.
const CLEAR: &str = "/clear";

/// The prefix of the `terminal_reason` of a turn that was cut; the suffix
/// says what it was doing (`aborted_streaming` while the model wrote,
/// `aborted_tools` while a tool ran).
const ABORTED: &str = "aborted_";

/// claude's priority for a message read inside the turn in flight.
const PRIORITY_NEXT: &str = "next";

/// claude's priority for a message that ends the turn in flight at its next
/// point.
const PRIORITY_NOW: &str = "now";

/// What reading a line said, and what to write for it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Step {
    pub observations: Vec<ChildObservation>,
    pub writes: Vec<String>,
}

/// Something waiting to be written.
#[derive(Debug)]
enum Item {
    Turn {
        message: ChildMessage,
        /// A message that cut the turn before it: it goes before any wake
        /// that waited.
        interrupt: bool,
    },
    Clear,
}

/// What claude is working on.
#[derive(Debug)]
enum InFlight {
    /// A turn, with the ids of the messages it was given (the one that
    /// started it, then those written into it).
    Turn {
        ids: Vec<String>,
        echoed: bool,
    },
    Clear {
        reset: bool,
    },
}

#[derive(Debug, Default)]
pub(crate) struct Conversation {
    held: VecDeque<Item>,
    in_flight: Option<InFlight>,
    /// Ids written into a turn that did not answer them: claude starts the
    /// next turn on them by itself.
    carried: Vec<String>,
    interrupting: bool,
    interrupts: u64,
    native_id: Option<String>,
    started: bool,
    closed: bool,
    /// The ids of every message it took, so one sent again (a partial feed
    /// resent) is dropped, never fed to the LLM twice.
    taken: BTreeSet<String>,
    /// A `result` that is no failure, for a turn that was not echoed, is the refusal of a prompt that a hook blocked: it ends that
    /// turn, as failed. Off: it ends nothing.
    pub(crate) refuses_blocked: bool,
}

impl Conversation {
    /// A conversation that goes on with a turn that was cut: the engine takes it up by itself when it is resumed (no echo, so
    /// no turn start), and a `result` ends it, naming none of ours. What is sent meanwhile waits for it, as for any turn.
    pub(crate) fn continuing() -> Conversation {
        Conversation {
            in_flight: Some(InFlight::Turn {
                ids: Vec::new(),
                echoed: true,
            }),
            ..Conversation::default()
        }
    }

    /// Whether a prompt that a hook blocked ends its turn, as failed (see `refuses_blocked`).
    pub(crate) fn refusing_blocked(self, on: bool) -> Conversation {
        Conversation {
            refuses_blocked: on,
            ..self
        }
    }

    /// Send `message` with `delivery`.
    pub(crate) fn send(
        &mut self,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<(Queued, Vec<String>), FeedError> {
        self.open()?;
        if self.taken.contains(&message.id) {
            return Ok((Queued::Already, Vec::new()));
        }
        let id = message.id.clone();
        let sent = self.deliver(message, delivery);
        if sent.is_ok() {
            self.taken.insert(id);
        }
        sent
    }

    /// Take `message`, new to this conversation, with `delivery`.
    fn deliver(
        &mut self,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<(Queued, Vec<String>), FeedError> {
        let item = |interrupt| Item::Turn {
            message: message.clone(),
            interrupt,
        };
        let busy_turn = matches!(self.in_flight, Some(InFlight::Turn { .. }));
        match delivery {
            MessageDelivery::Wake => Ok(self.queue(item(false))),
            MessageDelivery::Steer | MessageDelivery::Urgent if busy_turn => {
                let priority = match delivery {
                    MessageDelivery::Urgent => PRIORITY_NOW,
                    _ => PRIORITY_NEXT,
                };
                if let Some(InFlight::Turn { ids, .. }) = &mut self.in_flight {
                    ids.push(message.id.clone());
                }
                Ok((
                    Queued::Written,
                    vec![user_message(&message, Some(priority))],
                ))
            }
            // A clear is not interrupted: the message goes first once it is done.
            MessageDelivery::Steer | MessageDelivery::Urgent if self.in_flight.is_some() => {
                self.hold_interrupt(item(true));
                Ok((Queued::Held, Vec::new()))
            }
            MessageDelivery::Steer | MessageDelivery::Urgent => Ok(self.queue(item(false))),
            MessageDelivery::Interrupt if busy_turn => {
                self.hold_interrupt(item(true));
                Ok((Queued::Interrupting, self.ask_interrupt()))
            }
            MessageDelivery::Interrupt => Ok(self.queue(item(false))),
        }
    }

    /// Ask the turn in flight to stop: whether one was asked, and the line.
    pub(crate) fn interrupt(&mut self) -> Result<(bool, Vec<String>), FeedError> {
        self.open()?;
        let writes = self.ask_interrupt();
        Ok((!writes.is_empty(), writes))
    }

    /// Clear the conversation, now or after what is ahead of it.
    pub(crate) fn clear(&mut self) -> Result<(Queued, Vec<String>), FeedError> {
        self.open()?;
        Ok(self.queue(Item::Clear))
    }

    /// End: the ids never written, and the interrupt of a turn in flight.
    pub(crate) fn end(&mut self) -> Result<(Vec<String>, Vec<String>), FeedError> {
        self.open()?;
        let writes = self.ask_interrupt();
        self.closed = true;
        let mut undelivered = Vec::new();
        for item in self.held.drain(..) {
            if let Item::Turn { message, .. } = item {
                undelivered.push(message.id);
            }
        }
        Ok((undelivered, writes))
    }

    /// One line of claude's stdout.
    pub(crate) fn read(&mut self, line: &str) -> Step {
        let mut step = Step::default();
        let Ok(event) = Json::parse(line) else {
            return step;
        };
        if let Some(id) = event.get("session_id").and_then(Json::as_str) {
            self.native_id = Some(id.to_string());
        }
        match event.get("type").and_then(Json::as_str) {
            Some("system") => {
                if event.get("subtype").and_then(Json::as_str) == Some("init") && !self.started {
                    if let Some(native_id) = self.native_id.clone() {
                        self.started = true;
                        step.observations
                            .push(ChildObservation::Started { native_id });
                    }
                }
            }
            Some("user") => {
                if matches!(event.get("isReplay"), Some(Json::Bool(true))) {
                    self.echoed(&mut step);
                }
            }
            Some("stream_event") => {
                if let Some(text) = own_text_piece(&event) {
                    step.observations.push(ChildObservation::Said { text });
                }
            }
            Some("control_response") => {
                let accepted = event
                    .get("response")
                    .and_then(|r| r.get("subtype"))
                    .and_then(Json::as_str)
                    == Some("success");
                step.observations
                    .push(ChildObservation::InterruptAnswered { accepted });
            }
            Some("rate_limit_event") => {
                // Only a refusal is a limit: `allowed` (and a warning) is the program saying how much of a window is used. The
                // value `rejected` is read from claude's documentation, not seen in a stream; what is not it is nothing.
                let info = event.get("rate_limit_info");
                if info.and_then(|i| i.get("status")).and_then(Json::as_str) == Some("rejected") {
                    let resets_at = match info.and_then(|i| i.get("resetsAt")) {
                        Some(Json::Number(n)) => n.parse::<u64>().ok(),
                        _ => None,
                    };
                    step.observations
                        .push(ChildObservation::LimitReached { resets_at });
                }
            }
            Some("conversation_reset") => {
                if let Some(InFlight::Clear { reset }) = &mut self.in_flight {
                    *reset = true;
                }
            }
            Some("result") => {
                let Some(ended) = self.result(&event) else {
                    return step;
                };
                step.observations.push(ended);
                self.interrupting = false;
                if !self.carried.is_empty() {
                    // claude starts the next turn on what it carried by itself.
                    self.in_flight = Some(InFlight::Turn {
                        ids: std::mem::take(&mut self.carried),
                        echoed: false,
                    });
                } else if !self.closed {
                    if let Some(item) = self.held.pop_front() {
                        step.writes.push(self.write(item));
                    }
                }
            }
            _ => {}
        }
        step
    }

    /// The echo of a message claude submitted: the turn in flight starts at
    /// its first echo; an echo of a message written into a turn that began
    /// is a join and starts nothing.
    fn echoed(&mut self, step: &mut Step) {
        if let Some(InFlight::Turn { ids, echoed }) = &mut self.in_flight {
            if !*echoed {
                *echoed = true;
                step.observations.push(ChildObservation::TurnStarted {
                    message_ids: ids.clone(),
                });
            }
        }
    }

    /// The engine's process is over: a turn in flight ends failed, then the
    /// child. Nothing is taken after.
    pub(crate) fn exited(&mut self, exit: Exit, detail: String) -> Vec<ChildObservation> {
        self.closed = true;
        let mut observations = Vec::new();
        if let Some(InFlight::Turn { ids, .. }) = self.in_flight.take() {
            observations.push(ChildObservation::TurnEnded {
                message_ids: ids,
                outcome: TurnOutcome::Cut {
                    native_id: self.native_id.clone(),
                    output: format!("the engine exited mid-turn: {detail}"),
                    exited: true,
                },
            });
        }
        observations.push(ChildObservation::Exited { exit, detail });
        observations
    }

    fn open(&self) -> Result<(), FeedError> {
        if self.closed {
            return Err(FeedError::Closed);
        }
        Ok(())
    }

    /// Write `item` now when idle, else hold it last.
    fn queue(&mut self, item: Item) -> (Queued, Vec<String>) {
        if self.in_flight.is_none() {
            (Queued::Written, vec![self.write(item)])
        } else {
            self.held.push_back(item);
            (Queued::Held, Vec::new())
        }
    }

    /// Hold an interrupt's message before everything but the interrupts
    /// ahead of it.
    fn hold_interrupt(&mut self, item: Item) {
        let at = self
            .held
            .iter()
            .take_while(|held| {
                matches!(
                    held,
                    Item::Turn {
                        interrupt: true,
                        ..
                    }
                )
            })
            .count();
        self.held.insert(at, item);
    }

    /// The interrupt's line, once per turn in flight.
    fn ask_interrupt(&mut self) -> Vec<String> {
        if !matches!(self.in_flight, Some(InFlight::Turn { .. })) || self.interrupting {
            return Vec::new();
        }
        self.interrupting = true;
        self.interrupts += 1;
        vec![Json::object([
            ("type", Json::text("control_request")),
            (
                "request_id",
                Json::text(format!("ctxloom-interrupt-{}", self.interrupts)),
            ),
            (
                "request",
                Json::object([("subtype", Json::text("interrupt"))]),
            ),
        ])
        .compact()]
    }

    /// `item`'s line; it is in flight from now.
    fn write(&mut self, item: Item) -> String {
        match item {
            Item::Clear => {
                self.in_flight = Some(InFlight::Clear { reset: false });
                user_text(CLEAR)
            }
            Item::Turn { message, .. } => {
                self.in_flight = Some(InFlight::Turn {
                    ids: vec![message.id.clone()],
                    echoed: false,
                });
                user_message(&message, None)
            }
        }
    }

    /// What a `result` ends; none when it is no result of a turn of ours.
    ///
    /// A turn is claude's once its prompt was SUBMITTED (the echo): a prompt a
    /// hook blocked (the terminal wake's line, answered "nothing was sent to
    /// the model") still ends in a `result`, with no model turn, that is not
    /// the turn in flight's, whose own `result` comes later. A failure is
    /// still the turn's, echoed or not (the API refused it first). With no
    /// turn in flight there is none to end.
    fn result(&mut self, result: &Json) -> Option<ChildObservation> {
        let failed = matches!(result.get("is_error"), Some(Json::Bool(true)));
        // Only a `result` that says so is a blocked prompt's: the words are measured (claude's own, for every hook). Any other `result`
        // that comes before the echo is not ours (an agent's turn of its own, started by a notice that a background command ended): it
        // ends nothing, and what is written meanwhile waits.
        let blocked = !failed
            && self.refuses_blocked
            && result
                .get("result")
                .and_then(Json::as_str)
                .is_some_and(|said| {
                    let said = said.to_lowercase();
                    BLOCKED_BY_HOOK.iter().any(|words| said.contains(words))
                });
        if let Some(InFlight::Turn { echoed: false, .. }) = &self.in_flight {
            if !failed && !blocked {
                return None;
            }
        }
        // A prompt that a hook blocked: claude never submitted it, and says why in its `result`. Nothing else is in flight (one turn
        // is in claude at a time), so this is the turn's end, and the message was not taken.
        if let Some(InFlight::Turn { echoed: false, .. }) = &self.in_flight {
            if !failed {
                if let Some(InFlight::Turn { ids, .. }) = self.in_flight.take() {
                    let (answered, carried) = split_answered(ids, result);
                    self.carried = carried;
                    let said = result
                        .get("result")
                        .and_then(Json::as_str)
                        .unwrap_or_default();
                    return Some(ChildObservation::TurnEnded {
                        message_ids: answered,
                        outcome: TurnOutcome::Failed {
                            class: FailureClass::EngineError,
                            detail: format!("the message was refused, and not taken: {said}"),
                            native_id: self.native_id.clone(),
                        },
                    });
                }
            }
        }
        match self.in_flight.take()? {
            InFlight::Clear { reset } => Some(ChildObservation::Cleared {
                native_id: if reset { self.native_id.clone() } else { None },
            }),
            InFlight::Turn { ids, .. } => {
                let (answered, carried) = split_answered(ids, result);
                self.carried = carried;
                Some(ChildObservation::TurnEnded {
                    message_ids: answered,
                    outcome: self.outcome(result),
                })
            }
        }
    }

    /// A turn is cut when claude says it aborted it, or when it ended in an
    /// execution error with no API status after ctxloom asked it to stop:
    /// the reason's spelling follows what the turn was doing and is claude's
    /// to extend, the request is ours. An API failure keeps its class.
    fn outcome(&self, result: &Json) -> TurnOutcome {
        let native_id = self.native_id.clone();
        let reason = result.get("terminal_reason").and_then(Json::as_str);
        let aborted = reason.is_some_and(|r| r.starts_with(ABORTED));
        let failed_while_asked_to_stop = self.interrupting
            && matches!(result.get("is_error"), Some(Json::Bool(true)))
            && result.get("subtype").and_then(Json::as_str) == Some("error_during_execution")
            && crate::stream::class_of(result) == FailureClass::EngineError;
        let said = result
            .get("result")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string();
        if aborted || failed_while_asked_to_stop {
            return TurnOutcome::Cut {
                native_id,
                output: said,
                exited: false,
            };
        }
        if matches!(result.get("is_error"), Some(Json::Bool(true))) {
            return TurnOutcome::Failed {
                class: crate::stream::class_of(result),
                detail: said,
                native_id,
            };
        }
        TurnOutcome::Answered {
            answer: said,
            native_id,
        }
    }
}

/// The text of a `text_delta` that the turn itself wrote: a piece of a subagent's (it names the tool call it runs under) is not the
/// turn's, and a thought or a tool's input is no text.
fn own_text_piece(event: &Json) -> Option<String> {
    if !matches!(event.get("parent_tool_use_id"), None | Some(Json::Null)) {
        return None;
    }
    let delta = event.get("event")?;
    if delta.get("type").and_then(Json::as_str) != Some("content_block_delta") {
        return None;
    }
    let delta = delta.get("delta")?;
    if delta.get("type").and_then(Json::as_str) != Some("text_delta") {
        return None;
    }
    delta
        .get("text")
        .and_then(Json::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The ids a `result` answered, and those it left for claude's next turn:
/// its `user_message_uuids` name what the turn answered; a result that names
/// none says nothing, so the turn answered what it was given.
fn split_answered(ids: Vec<String>, result: &Json) -> (Vec<String>, Vec<String>) {
    let Some(named) = result.get("user_message_uuids").and_then(Json::as_array) else {
        return (ids, Vec::new());
    };
    let named: Vec<&str> = named.iter().filter_map(Json::as_str).collect();
    if ids.is_empty() {
        // A turn that claude took up by itself when it was resumed (measured on 2.1.358): its result names the messages that were
        // cut with it, which are its own and are not in flight here.
        return (named.into_iter().map(str::to_owned).collect(), Vec::new());
    }
    let (answered, left): (Vec<String>, Vec<String>) =
        ids.into_iter().partition(|id| named.contains(&id.as_str()));
    if answered.is_empty() {
        // None of ours named: the result is the turn's all the same.
        return (left, Vec::new());
    }
    (answered, left)
}

/// claude's stream-json user message for `message`: its id is the `uuid`
/// the turn's result names it by; a `priority` places it in a turn in flight.
fn user_message(message: &ChildMessage, priority: Option<&str>) -> String {
    let mut fields = vec![
        ("type", Json::text("user")),
        ("uuid", Json::text(message.id.as_str())),
    ];
    if let Some(priority) = priority {
        fields.push(("priority", Json::text(priority)));
    }
    fields.push(("message", content(&message.text)));
    Json::object(fields).compact()
}

/// A user message of plain text, with no id (the `/clear`).
fn user_text(text: &str) -> String {
    Json::object([("type", Json::text("user")), ("message", content(text))]).compact()
}

fn content(text: &str) -> Json {
    Json::object([("role", Json::text("user")), ("content", Json::text(text))])
}

#[cfg(test)]
#[path = "conversation.test.rs"]
mod tests;
