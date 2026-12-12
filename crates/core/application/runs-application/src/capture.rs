//! The engine's hooks as facts of the
//! session.
//!
//! - [`observe`]: a unified [`HookEvent`] to the typed observations it holds,
//!   engine-neutral (no native payload shape reaches here);
//! - [`Observation::external_id`]: the fact's idempotency key, derived from
//!   the event alone (never a counter, never a clock);
//! - [`Capture`]: the hook-side policy. It delivers each observation through
//!   a [`FactSink`] and never fails: a delivery that did not happen is a
//!   [`Report`] entry, and the hook's answer to its engine is not this
//!   module's to change.
//!
//! Every observation is a RUNNER-authored fact (the hook is launched by the
//! runner and holds its credential): what the engine did is on the RUN's
//! stream (ruling "Capture": the transcript stays on the run, bounded by its
//! snapshots); the bind and the outbox signals are on the SESSION's.

use std::collections::BTreeMap;
use std::time::Duration;

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{command_page, CommandPage, Cover, Fact, FactOrigin};
use sha2::{Digest, Sha256};

use angzarr_embedded::v1::{CommandBook, Uuid};
use run_ports::{Delivery, FactSink};
use surface_ports::{tool_view, HookEvent, ToolStatus};

/// One thing a hook observed, as the fact that records it.
#[derive(Clone, Debug, PartialEq)]
pub enum Observation {
    PromptSubmitted(runs::RecordPromptSubmitted),
    AssistantText(runs::RecordAssistantText),
    ToolCall(runs::RecordToolCall),
    /// A tool call began (the engine's pre-tool event); closed by the
    /// [`Observation::ToolCall`] of the same call id.
    ToolStarted(runs::RecordToolStarted),
    TaskCompleted(runs::RecordTaskCompleted),
    TaskCreated(runs::RecordTaskCreated),
    InstructionsLoaded(runs::RecordInstructionsLoaded),
    PromptExpanded(runs::RecordPromptExpanded),
    ElicitationAnswered(runs::RecordElicitationAnswered),
    ElicitationAsked(runs::RecordElicitationAsked),
    EngineSessionEnded(runs::RecordEngineSessionEnded),
    ToolDenied(runs::RecordToolDenied),
    Notified(runs::RecordNotified),
    TranscriptLocated(runs::RecordTranscriptLocated),
    SubagentStopped(runs::RecordSubagentStopped),
    SubagentStarted(runs::RecordSubagentStarted),
    TurnFailed(runs::RecordEngineTurnFailed),
    ToolFailed(runs::RecordToolFailed),
    TurnEnded(runs::RecordTurnEnded),
    Compaction(runs::RecordCompaction),
    /// The engine started a new conversation in the session (claude's
    /// `/clear`: SessionStart `source: clear`).
    Cleared(runs::RecordConversationCleared),
    /// The engine's own conversation, as SessionStart names it: what a
    /// resume resumes (owner 2026-11-15, H-Q9: delivered and held like every
    /// capture fact, never written in process).
    Bound(sessions::BindEngineSession),
    /// A fact a hook dropped (its hold could not keep it), recorded in its
    /// place (s4-Q14, H3). [`observe`] never makes one: a flush makes it
    /// from the hold's gap record ([`Observation::gap`]).
    CaptureGap(runs::RecordCaptureGap),
    /// A flush took a held batch and is about to deliver it: the outbox
    /// signal's "draining". Sent live by a flush, never held.
    OutboxDraining(sessions::RecordOutboxDraining),
    /// A flush settled: the outbox signal's "flushed". Sent live, last.
    OutboxFlushed(sessions::RecordOutboxFlushed),
}

impl Observation {
    /// The gap fact of a hold's gap record: which fact was dropped, why,
    /// when (the dropping hook's clock; none read as the epoch) and by
    /// which hook.
    pub fn gap(gap: &run_ports::HeldGap) -> Observation {
        let dropped_at = gap
            .held_at
            .as_ref()
            .map_or_else(angzarr_embedded::Timestamp::default, embedded_instant);
        Observation::CaptureGap(runs::RecordCaptureGap {
            dropped: gap.external_id.clone(),
            why: gap.why.clone(),
            dropped_at,
            stamp: gap.stamp.clone(),
        })
    }
}

/// A hold's instant as the wire's own.
pub(crate) fn embedded_instant(
    at: &daemon_proto::google::protobuf::Timestamp,
) -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp {
        seconds: at.seconds,
        nanos: at.nanos,
    }
}

/// The observations `event` holds, in the order they happened. Pure.
///
/// Invariants: every MessageDisplay piece is one observation (none is
/// dropped or merged); a PostToolBatch is one observation per call, in call
/// order, carrying the call's input whole and its result as size and digest
/// only; a turn's end is one observation without text; only PostToolBatch
/// reports tool calls (a single PostToolUse reports none, so a call is never
/// recorded twice); a SessionStart is its conversation's bind, after the
/// clear when its source is `clear`; a session's end observes nothing (owner
/// 2026-11-15: its end is its run's); an event of no observable kind holds
/// none.
pub fn observe(event: &HookEvent) -> Vec<Observation> {
    match event.event.as_str() {
        "turn_start" => vec![Observation::PromptSubmitted(runs::RecordPromptSubmitted {
            prompt_id: event.prompt_id.clone(),
            prompt: event.prompt.clone(),
            extra: event.extra.clone(),
        })],
        "message_display" => event
            .message
            .iter()
            .map(|piece| {
                Observation::AssistantText(runs::RecordAssistantText {
                    prompt_id: event.prompt_id.clone(),
                    turn_id: piece.turn_id.clone(),
                    message_id: piece.message_id.clone(),
                    index: piece.index,
                    is_final: piece.is_final,
                    text: piece.delta.clone(),
                    extra: laid_over(&event.extra, &piece.extra),
                })
            })
            .collect(),
        "post_tool_batch" => event
            .tool_calls
            .iter()
            .map(|call| {
                Observation::ToolCall(runs::RecordToolCall {
                    prompt_id: event.prompt_id.clone(),
                    tool_use_id: call.tool_use_id.clone(),
                    tool: call.tool.clone(),
                    // The input's text is history worth keeping: recorded
                    // whole, with its size and digest beside it.
                    input: call.input.clone(),
                    input_bytes: Some(call.input.len() as u64),
                    input_sha256: Some(format!("{:x}", Sha256::digest(call.input.as_bytes()))),
                    response_bytes: call.response.len() as u64,
                    response_sha256: format!("{:x}", Sha256::digest(call.response.as_bytes())),
                    status: tool_status(call.status),
                    extra: laid_over(&event.extra, &call.extra),
                })
            })
            .collect(),
        // A sub-agent's inner calls are not the session's wait (the outer
        // Task call is); a start with no id could never be closed.
        "pre_tool" if event.agent_id.is_empty() && !event.tool_use_id.is_empty() => {
            vec![Observation::ToolStarted(runs::RecordToolStarted {
                prompt_id: event.prompt_id.clone(),
                tool_use_id: event.tool_use_id.clone(),
                tool: event.tool.clone(),
                extra: event.extra.clone(),
            })]
        }
        // A sub-agent's own stop is SubagentStop, never this: an inner one is not the turn's end.
        "turn_end" if event.agent_id.is_empty() => {
            vec![Observation::TurnEnded(runs::RecordTurnEnded {
                prompt_id: event.prompt_id.clone(),
                extra: event.extra.clone(),
            })]
        }
        "session_start" => session_start(event),
        "compaction_before" => vec![compaction(event, runs::CompactionPhase::Before)],
        "compaction_after" => vec![compaction(event, runs::CompactionPhase::After)],
        _ => observe_recorded(event),
    }
}

/// The observations of the capture kinds beyond the transcript's own (a
/// failure, a sub-agent, a notification...): each a plain record.
fn observe_recorded(event: &HookEvent) -> Vec<Observation> {
    match event.event.as_str() {
        "post_tool_failure" if !event.tool_use_id.is_empty() => {
            let error = detail(event, "error");
            vec![Observation::ToolFailed(runs::RecordToolFailed {
                prompt_id: event.prompt_id.clone(),
                tool_use_id: event.tool_use_id.clone(),
                tool: event.tool.clone(),
                error_bytes: error.len() as u64,
                error_sha256: digest(error),
                is_interrupt: detail(event, "is_interrupt") == "true",
                duration_ms: detail(event, "duration_ms").parse().ok(),
                extra: event.extra.clone(),
            })]
        }
        "turn_failure" => {
            let details = detail(event, "error_details");
            vec![Observation::TurnFailed(runs::RecordEngineTurnFailed {
                prompt_id: event.prompt_id.clone(),
                error: detail(event, "error").to_string(),
                details_bytes: details.len() as u64,
                details_sha256: digest(details),
                extra: event.extra.clone(),
            })]
        }
        "subagent_start" if !event.agent_id.is_empty() => {
            vec![Observation::SubagentStarted(runs::RecordSubagentStarted {
                prompt_id: event.prompt_id.clone(),
                agent_id: event.agent_id.clone(),
                agent_type: detail(event, "agent_type").to_string(),
                extra: event.extra.clone(),
            })]
        }
        "subagent_stop" if !event.agent_id.is_empty() => {
            let said = &event.last_assistant_message;
            vec![Observation::SubagentStopped(runs::RecordSubagentStopped {
                prompt_id: event.prompt_id.clone(),
                agent_id: event.agent_id.clone(),
                agent_type: detail(event, "agent_type").to_string(),
                message_bytes: said.len() as u64,
                message_sha256: digest(said),
                extra: event.extra.clone(),
            })]
        }
        "notification" => {
            let message = detail(event, "message");
            vec![Observation::Notified(runs::RecordNotified {
                prompt_id: event.prompt_id.clone(),
                notification_type: detail(event, "notification_type").to_string(),
                title: tool_view::masked_summary_line(detail(event, "title")),
                message_bytes: message.len() as u64,
                message_sha256: digest(message),
                extra: event.extra.clone(),
            })]
        }
        "permission_denied" if !event.tool_use_id.is_empty() => {
            vec![Observation::ToolDenied(runs::RecordToolDenied {
                prompt_id: event.prompt_id.clone(),
                tool_use_id: event.tool_use_id.clone(),
                tool: event.tool.clone(),
                reason: tool_view::masked_summary_line(&event.reason),
                extra: event.extra.clone(),
            })]
        }
        "session_end" => vec![Observation::EngineSessionEnded(
            runs::RecordEngineSessionEnded {
                native_session: event.native_session.clone(),
                reason: event.reason.clone(),
                extra: event.extra.clone(),
            },
        )],
        _ => observe_more(event),
    }
}

/// The observations of the interaction kinds (an elicitation, an expansion, the
/// instructions loaded, a task): each a plain record.
fn observe_more(event: &HookEvent) -> Vec<Observation> {
    match event.event.as_str() {
        "elicitation" => {
            let message = detail(event, "message");
            vec![Observation::ElicitationAsked(
                runs::RecordElicitationAsked {
                    prompt_id: event.prompt_id.clone(),
                    mcp_server: detail(event, "mcp_server_name").to_string(),
                    mode: detail(event, "mode").to_string(),
                    elicitation_id: detail(event, "elicitation_id").to_string(),
                    message_bytes: message.len() as u64,
                    message_sha256: digest(message),
                    extra: event.extra.clone(),
                },
            )]
        }
        "elicitation_result" => {
            let content = detail(event, "content");
            vec![Observation::ElicitationAnswered(
                runs::RecordElicitationAnswered {
                    prompt_id: event.prompt_id.clone(),
                    mcp_server: detail(event, "mcp_server_name").to_string(),
                    mode: detail(event, "mode").to_string(),
                    elicitation_id: detail(event, "elicitation_id").to_string(),
                    action: detail(event, "action").to_string(),
                    content_bytes: content.len() as u64,
                    content_sha256: digest(content),
                    extra: event.extra.clone(),
                },
            )]
        }
        "prompt_expansion" => {
            let args = detail(event, "command_args");
            vec![Observation::PromptExpanded(runs::RecordPromptExpanded {
                prompt_id: event.prompt_id.clone(),
                expansion_type: detail(event, "expansion_type").to_string(),
                command_name: detail(event, "command_name").to_string(),
                command_source: detail(event, "command_source").to_string(),
                args_bytes: args.len() as u64,
                args_sha256: digest(args),
                expansion_bytes: event.prompt.len() as u64,
                expansion_sha256: digest(&event.prompt),
                extra: event.extra.clone(),
            })]
        }
        "instructions_loaded" => vec![Observation::InstructionsLoaded(
            runs::RecordInstructionsLoaded {
                prompt_id: event.prompt_id.clone(),
                file_path: detail(event, "file_path").to_string(),
                memory_type: detail(event, "memory_type").to_string(),
                load_reason: detail(event, "load_reason").to_string(),
                globs: detail(event, "globs").lines().map(str::to_string).collect(),
                trigger_file_path: detail(event, "trigger_file_path").to_string(),
                parent_file_path: detail(event, "parent_file_path").to_string(),
                extra: event.extra.clone(),
            },
        )],
        "task_created" if !detail(event, "task_id").is_empty() => {
            vec![Observation::TaskCreated(runs::RecordTaskCreated {
                prompt_id: event.prompt_id.clone(),
                task_id: detail(event, "task_id").to_string(),
                subject: tool_view::masked_summary_line(detail(event, "task_subject")),
                teammate_name: detail(event, "teammate_name").to_string(),
                extra: event.extra.clone(),
            })]
        }
        "task_completed" if !detail(event, "task_id").is_empty() => {
            vec![Observation::TaskCompleted(runs::RecordTaskCompleted {
                prompt_id: event.prompt_id.clone(),
                task_id: detail(event, "task_id").to_string(),
                subject: tool_view::masked_summary_line(detail(event, "task_subject")),
                teammate_name: detail(event, "teammate_name").to_string(),
                extra: event.extra.clone(),
            })]
        }
        _ => Vec::new(),
    }
}

/// The engine data of one observation: the event's, an item's own over it.
fn laid_over(
    event: &BTreeMap<String, String>,
    own: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut merged = event.clone();
    merged.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
    merged
}

/// How a call ended, as its fact says it: nothing when the engine said nothing.
fn tool_status(status: ToolStatus) -> Option<runs::ToolCallStatus> {
    match status {
        ToolStatus::Unspecified => None,
        ToolStatus::Completed => Some(runs::ToolCallStatus::Completed),
        ToolStatus::Error => Some(runs::ToolCallStatus::Error),
    }
}

/// A SessionStart's observations: the clear, when it started a new
/// conversation by one, then the bind of the conversation it names (none
/// when it names neither an id nor a transcript).
fn session_start(event: &HookEvent) -> Vec<Observation> {
    let mut held = Vec::new();
    if event.source == CLEAR && !event.native_session.is_empty() {
        held.push(Observation::Cleared(runs::RecordConversationCleared {
            native_session: event.native_session.clone(),
            trigger: CLEAR.to_string(),
            extra: event.extra.clone(),
        }));
    }
    if !(event.native_session.is_empty() && event.transcript.is_empty()) {
        held.push(Observation::Bound(sessions::BindEngineSession {
            native_id: event.native_session.clone(),
            transcript_path: event.transcript.clone(),
            engine_version: None,
        }));
    }
    // Where the engine keeps the conversation's transcript is the run's, not
    // the session's (ruling D-locations, L2).
    if !event.transcript.is_empty() {
        held.push(Observation::TranscriptLocated(
            runs::RecordTranscriptLocated {
                native_id: event.native_session.clone(),
                path: event.transcript.clone(),
            },
        ));
    }
    held
}

/// The event's own text field `key` ([`HookEvent::details`]); empty when the
/// payload had none.
fn detail<'a>(event: &'a HookEvent, key: &str) -> &'a str {
    event.details.get(key).map_or("", String::as_str)
}

/// The key an elicitation's fact is deduplicated by: its id, else (the engine
/// gave none) the first 16 characters of its text's digest.
fn keyed<'a>(id: &'a str, sha256: &'a str) -> &'a str {
    if id.is_empty() {
        sha256.get(..16).unwrap_or(sha256)
    } else {
        id
    }
}

/// The SHA-256 (lowercase hex) of `text`: what free text is recorded as
/// beside its size.
fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// The SessionStart source of a clear (claude's `/clear`).
const CLEAR: &str = "clear";

fn compaction(event: &HookEvent, phase: runs::CompactionPhase) -> Observation {
    Observation::Compaction(runs::RecordCompaction {
        prompt_id: event.prompt_id.clone(),
        phase,
        trigger: event.trigger.clone(),
        // The summary is conversation content: its size and digest only.
        summary_bytes: event.compact_summary.len() as u64,
        summary_sha256: if event.compact_summary.is_empty() {
            String::new()
        } else {
            format!("{:x}", Sha256::digest(event.compact_summary.as_bytes()))
        },
        extra: event.extra.clone(),
    })
}

impl Observation {
    /// The fact's `origin.external_id` for `session`: deterministic from the
    /// event's own identifiers, and distinct across kinds.
    pub fn external_id(&self, session: &Uuid) -> String {
        let session = uuid::Uuid::from_slice(&session.value)
            .map(|id| id.to_string())
            .unwrap_or_default();
        match self {
            Observation::PromptSubmitted(f) => format!("hook:prompt:{session}:{}", f.prompt_id),
            Observation::AssistantText(f) => {
                format!("hook:text:{session}:{}:{}", f.message_id, f.index)
            }
            Observation::ToolCall(f) => format!("hook:tool:{session}:{}", f.tool_use_id),
            Observation::ToolStarted(f) => format!("hook:tool-start:{session}:{}", f.tool_use_id),
            Observation::ToolFailed(f) => format!("hook:tool-failed:{session}:{}", f.tool_use_id),
            Observation::TurnFailed(f) => format!("hook:turn-failed:{session}:{}", f.prompt_id),
            Observation::SubagentStarted(f) => {
                format!("hook:subagent-start:{session}:{}", f.agent_id)
            }
            Observation::SubagentStopped(f) => {
                format!("hook:subagent-stop:{session}:{}", f.agent_id)
            }
            Observation::Notified(f) => format!(
                "hook:notify:{session}:{}:{}",
                f.prompt_id,
                f.message_sha256.get(..16).unwrap_or(&f.message_sha256)
            ),
            Observation::ToolDenied(f) => format!("hook:tool-denied:{session}:{}", f.tool_use_id),
            Observation::EngineSessionEnded(f) => format!(
                "hook:engine-end:{session}:{}:{}",
                f.native_session, f.reason
            ),
            Observation::ElicitationAsked(f) => format!(
                "hook:elicit:{session}:{}",
                keyed(&f.elicitation_id, &f.message_sha256)
            ),
            Observation::ElicitationAnswered(f) => format!(
                "hook:elicit-result:{session}:{}",
                keyed(&f.elicitation_id, &f.content_sha256)
            ),
            Observation::PromptExpanded(f) => {
                format!("hook:expand:{session}:{}:{}", f.prompt_id, f.command_name)
            }
            Observation::InstructionsLoaded(f) => format!(
                "hook:instructions:{session}:{}:{}:{}",
                f.prompt_id, f.load_reason, f.file_path
            ),
            Observation::TaskCreated(f) => format!("hook:task-created:{session}:{}", f.task_id),
            Observation::TaskCompleted(f) => format!("hook:task-completed:{session}:{}", f.task_id),
            Observation::TurnEnded(f) => format!("hook:turn-end:{session}:{}", f.prompt_id),
            Observation::Cleared(f) => format!("hook:clear:{session}:{}", f.native_session),
            // As `sessions::bind_book` keys it, so the hook's bind and any
            // other's of the same conversation are one fact.
            Observation::Bound(f) if f.native_id.is_empty() => {
                format!("bind:{session}:path:{}", f.transcript_path)
            }
            Observation::Bound(f) => format!("bind:{session}:{}", f.native_id),
            Observation::TranscriptLocated(f) if f.native_id.is_empty() => {
                format!("transcript:{session}:path:{}", f.path)
            }
            Observation::TranscriptLocated(f) => format!("transcript:{session}:{}", f.native_id),
            Observation::Compaction(f) => {
                let phase = match f.phase {
                    runs::CompactionPhase::After => "after",
                    _ => "before",
                };
                let trigger = if f.trigger.is_empty() {
                    "unknown"
                } else {
                    f.trigger.as_str()
                };
                format!("hook:compact:{session}:{}:{trigger}:{phase}", f.prompt_id)
            }
            Observation::CaptureGap(f) => format!("hook:gap:{}", f.dropped),
            Observation::OutboxDraining(f) => format!("outbox-draining:{session}:{}", f.first_key),
            Observation::OutboxFlushed(f) => format!("outbox-flushed:{session}:{}", f.last_key),
        }
    }

    /// The type URL of the fact's wire message.
    pub fn type_url(&self) -> String {
        self.payload().type_url
    }

    fn payload(&self) -> angzarr_embedded::Any {
        fn any<M: DomainMessage>(message: &M) -> angzarr_embedded::Any {
            angzarr_embedded::Any::from_msg(&message.to_wire()).expect("a wire message encodes")
        }
        match self {
            Observation::PromptSubmitted(f) => any(f),
            Observation::AssistantText(f) => any(f),
            Observation::ToolCall(f) => any(f),
            Observation::ToolStarted(f) => any(f),
            Observation::TaskCompleted(f) => any(f),
            Observation::TaskCreated(f) => any(f),
            Observation::InstructionsLoaded(f) => any(f),
            Observation::PromptExpanded(f) => any(f),
            Observation::ElicitationAnswered(f) => any(f),
            Observation::ElicitationAsked(f) => any(f),
            Observation::EngineSessionEnded(f) => any(f),
            Observation::ToolDenied(f) => any(f),
            Observation::Notified(f) => any(f),
            Observation::TranscriptLocated(f) => any(f),
            Observation::SubagentStopped(f) => any(f),
            Observation::SubagentStarted(f) => any(f),
            Observation::TurnFailed(f) => any(f),
            Observation::ToolFailed(f) => any(f),
            Observation::TurnEnded(f) => any(f),
            Observation::Compaction(f) => any(f),
            Observation::Cleared(f) => any(f),
            Observation::Bound(f) => any(f),
            Observation::CaptureGap(f) => any(f),
            Observation::OutboxDraining(f) => any(f),
            Observation::OutboxFlushed(f) => any(f),
        }
    }

    /// Whether the fact is the session's own (the bind, the outbox signals),
    /// not something the engine did in the run: those are the session's
    /// stream's, every other observation is the run's (ruling "Capture").
    pub(crate) fn is_the_sessions(&self) -> bool {
        matches!(
            self,
            Observation::Bound(_) | Observation::OutboxDraining(_) | Observation::OutboxFlushed(_)
        )
    }

    /// The session's own fact (the bind, an outbox signal) as the book on
    /// `session`'s stream.
    pub fn session_book(&self, session: &Uuid) -> CommandBook {
        self.book(session, session)
    }

    /// The fact as the `CommandBook` the edge (or a gRPC `Handle`) takes: a
    /// Fact body with its origin, on `session`'s stream for the session's own
    /// facts and on `run`'s for what the engine did. A `run` that is the
    /// session itself names no run: what the engine did is addressed to the
    /// session, for the daemon to place on the session's run.
    pub fn book(&self, session: &Uuid, run: &Uuid) -> CommandBook {
        let (domain, root) = match self.is_the_sessions() || run == session {
            true => (sessions::SESSION_DOMAIN, session),
            false => (runs::RUN_DOMAIN, run),
        };
        CommandBook {
            cover: Some(Cover {
                domain: domain.to_string(),
                root: Some(root.clone()),
                edition: None,
            }),
            page: Some(CommandPage {
                body: Some(command_page::Body::Fact(Fact {
                    payload: Some(self.payload()),
                    origin: Some(FactOrigin {
                        external_id: self.external_id(session),
                        description: String::new(),
                    }),
                })),
                ..CommandPage::default()
            }),
        }
    }
}

/// Whether `answered` to `book` says the daemon has no record of the run
/// it is addressed to (s4-Q14, H3 follow-up): `book` is a capture fact of
/// the run domain, and the kernel answered it applied with no event (a
/// capture fact records its event on any enqueued run, so none recorded
/// means the stream holds no run). Its distinct answer is
/// [`run_ports::NO_SUCH_SESSION`] ([`run_ports::Delivery::NoSuchSession`]).
///
/// INVARIANT (owner's condition on the answer): this is safe only because
/// the kernel decides every fact on its aggregate's stream folded FRESH
/// from the store (angzarr-embedded's step 3, `read_history`: the stream
/// read from the store for each input; the session aggregate keeps no
/// snapshot), so a session another process or daemon minted a moment
/// earlier is in the fold. A kernel that decided on a cached or older fold
/// would make "applied with no event" a lie; held by the wiring's
/// `a_session_another_process_minted_a_moment_ago_is_seen_by_the_listener`.
pub fn no_such_session(book: &CommandBook, answered: &angzarr_embedded::Answered) -> bool {
    let recorded = answered
        .events
        .as_ref()
        .is_some_and(|events| !events.pages.is_empty());
    answered.delivery == angzarr_embedded::v1::DeliveryOutcome::Applied
        && !recorded
        && is_capture_fact(book)
}

/// Whether `book` is a capture fact of the run domain: one of the facts
/// an [`Observation`] is that records its event on every enqueued run. Not
/// the bind: it records nothing on a live session already bound to its
/// conversation (or one it may not displace), so its silence says nothing
/// of whether the session exists.
fn is_capture_fact(book: &CommandBook) -> bool {
    let on_runs = book
        .cover
        .as_ref()
        .is_some_and(|cover| cover.domain == runs::RUN_DOMAIN);
    let Some(command_page::Body::Fact(fact)) = book.page.as_ref().and_then(|p| p.body.as_ref())
    else {
        return false;
    };
    let Some(payload) = fact.payload.as_ref() else {
        return false;
    };
    on_runs && capture_fact_urls().contains(&payload.type_url)
}

/// The type URLs of the capture facts: what the engine's hooks observed of a
/// run, each a fact of the run domain.
pub fn capture_fact_urls() -> Vec<String> {
    fn url<M: DomainMessage>() -> String {
        <M::Wire as prost::Name>::type_url()
    }
    vec![
        url::<runs::RecordPromptSubmitted>(),
        url::<runs::RecordAssistantText>(),
        url::<runs::RecordToolCall>(),
        url::<runs::RecordToolStarted>(),
        url::<runs::RecordTaskCompleted>(),
        url::<runs::RecordTaskCreated>(),
        url::<runs::RecordInstructionsLoaded>(),
        url::<runs::RecordPromptExpanded>(),
        url::<runs::RecordElicitationAnswered>(),
        url::<runs::RecordElicitationAsked>(),
        url::<runs::RecordEngineSessionEnded>(),
        url::<runs::RecordToolDenied>(),
        url::<runs::RecordNotified>(),
        url::<runs::RecordTranscriptLocated>(),
        url::<runs::RecordSubagentStopped>(),
        url::<runs::RecordSubagentStarted>(),
        url::<runs::RecordEngineTurnFailed>(),
        url::<runs::RecordToolFailed>(),
        url::<runs::RecordTurnEnded>(),
        url::<runs::RecordCompaction>(),
        url::<runs::RecordConversationCleared>(),
        url::<runs::RecordCaptureGap>(),
    ]
}

/// How long a hook may spend delivering, by the engine's native hook name:
/// strictly under the engine's own timeout for it, so the engine never kills
/// the hook mid-answer (UserPromptSubmit 30s, MessageDisplay 10s).
pub fn delivery_budget(native: &str) -> Duration {
    match native {
        "UserPromptSubmit" => Duration::from_secs(20),
        "MessageDisplay" => Duration::from_secs(5),
        _ => Duration::from_secs(8),
    }
}

/// One delivery tried (or skipped). A delivery that did not happen is dropped,
/// never kept for later: the report is its only trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub external_id: String,
    /// `None`: not attempted, because an earlier one found the sink
    /// unavailable or out of time (the budget is shared, not multiplied).
    pub delivery: Option<Delivery>,
}

/// What a hook's capture did.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Report {
    pub attempts: Vec<Attempt>,
}

impl Report {
    /// The attempts that left a fact unrecorded and unsettled.
    pub fn unrecorded(&self) -> Vec<&Attempt> {
        self.attempts
            .iter()
            .filter(|attempt| attempt.delivery.as_ref().is_none_or(|d| !d.settled()))
            .collect()
    }
}

/// The hook-side policy over a sink.
pub struct Capture<S: FactSink> {
    sink: S,
}

impl<S: FactSink> Capture<S> {
    pub fn new(sink: S) -> Capture<S> {
        Capture { sink }
    }

    /// Deliver `event`'s observations to `run`'s stream (the bind and the
    /// outbox signals to `session`'s), within `budget` in all. Infallible by
    /// type: no panic, no error, no wait past the budget.
    pub fn record(
        &self,
        (session, run): (&Uuid, &Uuid),
        event: &HookEvent,
        budget: Duration,
    ) -> Report {
        let observed = observe(event);
        // The core reads no clock, so the budget is shared by division: each
        // delivery waits for its share, and the whole cannot pass the budget.
        let share = budget / u32::try_from(observed.len().max(1)).unwrap_or(u32::MAX);
        let mut report = Report::default();
        let mut reachable = true;
        for observation in &observed {
            let external_id = observation.external_id(session);
            let delivery = if reachable {
                let delivery = self
                    .sink
                    .deliver(observation.book(session, run), None, share);
                reachable = !matches!(delivery, Delivery::Unavailable { .. } | Delivery::TimedOut);
                Some(delivery)
            } else {
                None
            };
            report.attempts.push(Attempt {
                external_id,
                delivery,
            });
        }
        report
    }
}

#[cfg(test)]
#[path = "capture.test.rs"]
mod tests;
