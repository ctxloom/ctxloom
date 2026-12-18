//! The session's log entries folded from the capture events of its runs'
//! streams: one engine-neutral [`LogEntry`] per transcript event, typed, with
//! nothing that names the session, its harp or its engine (the log is one
//! session's, already selected).
//!
//! Invariants: pure (the instant enters as an argument, from the event
//! page's `recorded_at`); `seq` is assigned HERE, from the order this model
//! is fed the stream, never by a hook process; one stream page makes its
//! entry once, however many times it is handed again; an engine's own data
//! the adapter attached to the observation is the entry's `extra`, never a
//! field of an arm.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use angzarr_embedded::Timestamp;
use daemon_proto::v1::{self, log_compaction, log_entry::Entry as Arm, log_tool};
use runs::{CompactionPhase, RunEvent, ToolCallStatus};

/// A session's log entries, folded page by page.
#[derive(Default)]
pub struct Projection {
    /// How many entries the log holds.
    entries: u64,
    /// The last page folded of each run's stream, by the run's root; a page
    /// at or before it is a repeat.
    high_water: BTreeMap<Vec<u8>, u64>,
}

impl Projection {
    /// A log that holds no entry yet.
    pub fn new() -> Projection {
        Projection::default()
    }

    /// The entry `event`, page `page_sequence` of the run stream rooted at
    /// `run` recorded at `recorded_at`, adds to the log; none for an event
    /// that is not a log's (or a page already folded).
    pub fn fold(
        &mut self,
        run: &[u8],
        page_sequence: u64,
        recorded_at: Timestamp,
        event: &RunEvent,
    ) -> Option<v1::LogEntry> {
        if self
            .high_water
            .get(run)
            .is_some_and(|folded| page_sequence <= *folded)
        {
            return None;
        }
        self.high_water.insert(run.to_vec(), page_sequence);
        let (arm, extra) = arm_of(event)?;
        let entry = v1::LogEntry {
            time: Some(recorded_at.into()),
            seq: self.entries,
            entry: Some(arm),
            extra,
        };
        self.entries += 1;
        Some(entry)
    }

    /// How many entries the log holds: the `seq` the next takes.
    pub fn entries(&self) -> u64 {
        self.entries
    }

    /// The last page folded of each run's stream, by the run's root: with
    /// [`Projection::entries`], all a fold remembers, for a model that keeps
    /// the fold in a database of its own.
    pub fn high_water(&self) -> impl Iterator<Item = (&[u8], u64)> {
        self.high_water
            .iter()
            .map(|(run, at)| (run.as_slice(), *at))
    }

    /// A log as it stood holding `entries`, each run's stream folded to its
    /// high water ([`Projection::high_water`]).
    pub fn restored(
        entries: u64,
        high_water: impl IntoIterator<Item = (Vec<u8>, u64)>,
    ) -> Projection {
        Projection {
            entries,
            high_water: high_water.into_iter().collect(),
        }
    }
}

/// The size of the tool call's input: as recorded, else (a call recorded
/// before the size was) the text's.
fn input_size(called: &runs::ToolCalled) -> u64 {
    called.input_bytes.unwrap_or(called.input.len() as u64)
}

/// The SHA-256 (lowercase hex) of the tool call's input, as recorded, else
/// of the text an older call kept.
fn input_digest(called: &runs::ToolCalled) -> String {
    called
        .input_sha256
        .clone()
        .unwrap_or_else(|| format!("{:x}", Sha256::digest(called.input.as_bytes())))
}

/// The arm an event is, with the engine data its observation carried; none
/// for an event that is not the log's.
fn arm_of(event: &RunEvent) -> Option<(Arm, BTreeMap<String, String>)> {
    Some(match event {
        RunEvent::PromptSubmitted(prompt) => (
            Arm::Prompt(v1::LogPrompt {
                prompt_id: prompt.prompt_id.clone(),
                text: prompt.prompt.clone(),
            }),
            prompt.extra.clone().into_iter().collect(),
        ),
        RunEvent::AssistantTextShown(shown) => (
            Arm::Words(v1::LogWords {
                prompt_id: shown.prompt_id.clone(),
                turn_id: shown.turn_id.clone(),
                message_id: shown.message_id.clone(),
                index: shown.index,
                is_final: shown.is_final,
                text: shown.text.clone(),
            }),
            shown.extra.clone().into_iter().collect(),
        ),
        RunEvent::ToolCalled(called) => (
            Arm::Tool(v1::LogTool {
                prompt_id: called.prompt_id.clone(),
                tool_use_id: called.tool_use_id.clone(),
                name: called.tool.clone(),
                input: called.input.clone(),
                input_bytes: input_size(called),
                input_sha256: input_digest(called),
                response_bytes: called.response_bytes,
                response_sha256: called.response_sha256.clone(),
                // How the call ended, only where the engine said.
                status: called.status.map(|status| match status {
                    ToolCallStatus::Completed => log_tool::Status::Completed as i32,
                    ToolCallStatus::Error => log_tool::Status::Error as i32,
                }),
            }),
            called.extra.clone().into_iter().collect(),
        ),
        RunEvent::TurnEnded(ended) => (
            Arm::TurnEnd(v1::LogTurnEnd {
                prompt_id: ended.prompt_id.clone(),
            }),
            ended.extra.clone().into_iter().collect(),
        ),
        RunEvent::ConversationCleared(cleared) => (
            Arm::Clear(v1::LogClear {
                native_session: cleared.native_session.clone(),
                trigger: cleared.trigger.clone(),
            }),
            cleared.extra.clone().into_iter().collect(),
        ),
        RunEvent::Compacted(compacted) => (
            Arm::Compaction(v1::LogCompaction {
                prompt_id: compacted.prompt_id.clone(),
                phase: match compacted.phase {
                    CompactionPhase::After => log_compaction::Phase::After,
                    _ => log_compaction::Phase::Before,
                } as i32,
                trigger: compacted.trigger.clone(),
                summary_bytes: compacted.summary_bytes,
                summary_sha256: compacted.summary_sha256.clone(),
            }),
            compacted.extra.clone().into_iter().collect(),
        ),
        // A fact a hook dropped: one gap is one fact missing here, dropped at
        // the hook's clock, not this entry's `time`.
        RunEvent::CaptureGapped(gap) => (
            Arm::Gap(v1::LogGap {
                dropped: gap.dropped.clone(),
                why: gap.why.clone(),
                dropped_at: Some(gap.dropped_at.into()),
            }),
            BTreeMap::new(),
        ),
        _ => return recorded_arm_of(event),
    })
}

/// The arm of an event of the capture kinds beyond the transcript's own
/// (a tool's start and failure, a failed turn, a sub-agent, a notification...):
/// each a plain entry.
fn recorded_arm_of(event: &RunEvent) -> Option<(Arm, BTreeMap<String, String>)> {
    Some(match event {
        RunEvent::ToolStarted(started) => (
            Arm::ToolStarted(v1::LogToolStarted {
                prompt_id: started.prompt_id.clone(),
                tool_use_id: started.tool_use_id.clone(),
                name: started.tool.clone(),
            }),
            started.extra.clone().into_iter().collect(),
        ),
        RunEvent::ToolFailed(e) => (
            Arm::ToolFailed(v1::LogToolFailed {
                prompt_id: e.prompt_id.clone(),
                tool_use_id: e.tool_use_id.clone(),
                name: e.tool.clone(),
                error_bytes: e.error_bytes,
                error_sha256: e.error_sha256.clone(),
                is_interrupt: e.is_interrupt,
                duration_ms: e.duration_ms,
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::TurnFailed(e) => (
            Arm::TurnFailed(v1::LogTurnFailed {
                prompt_id: e.prompt_id.clone(),
                error: e.error.clone(),
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::SubagentStarted(e) => (
            Arm::Subagent(v1::LogSubagent {
                prompt_id: e.prompt_id.clone(),
                agent_id: e.agent_id.clone(),
                agent_type: e.agent_type.clone(),
                state: v1::log_subagent::State::Started as i32,
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::SubagentStopped(e) => (
            Arm::Subagent(v1::LogSubagent {
                prompt_id: e.prompt_id.clone(),
                agent_id: e.agent_id.clone(),
                agent_type: e.agent_type.clone(),
                state: v1::log_subagent::State::Stopped as i32,
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::Notified(e) => (
            Arm::Notified(v1::LogNotified {
                prompt_id: e.prompt_id.clone(),
                notification_type: e.notification_type.clone(),
                title: e.title.clone(),
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::ToolDenied(e) => (
            Arm::ToolDenied(v1::LogToolDenied {
                prompt_id: e.prompt_id.clone(),
                tool_use_id: e.tool_use_id.clone(),
                name: e.tool.clone(),
                reason: e.reason.clone(),
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::EngineSessionEnded(e) => (
            Arm::EngineSessionEnd(v1::LogEngineSessionEnd {
                native_session: e.native_session.clone(),
                reason: e.reason.clone(),
            }),
            e.extra.clone().into_iter().collect(),
        ),
        _ => return interaction_arm_of(event),
    })
}

/// The arm of an event of the interaction kinds (an elicitation, an expansion,
/// the instructions loaded, a task): each a plain entry.
fn interaction_arm_of(event: &RunEvent) -> Option<(Arm, BTreeMap<String, String>)> {
    Some(match event {
        RunEvent::ElicitationAsked(e) => (
            Arm::Elicitation(v1::LogElicitation {
                mcp_server: e.mcp_server.clone(),
                mode: e.mode.clone(),
                elicitation_id: e.elicitation_id.clone(),
                action: String::new(),
                state: v1::log_elicitation::State::Asked as i32,
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::ElicitationAnswered(e) => (
            Arm::Elicitation(v1::LogElicitation {
                mcp_server: e.mcp_server.clone(),
                mode: e.mode.clone(),
                elicitation_id: e.elicitation_id.clone(),
                action: e.action.clone(),
                state: v1::log_elicitation::State::Answered as i32,
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::PromptExpanded(e) => (
            Arm::PromptExpanded(v1::LogPromptExpanded {
                prompt_id: e.prompt_id.clone(),
                expansion_type: e.expansion_type.clone(),
                command_name: e.command_name.clone(),
                args_bytes: e.args_bytes,
                expansion_bytes: e.expansion_bytes,
                expansion_sha256: e.expansion_sha256.clone(),
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::InstructionsLoaded(e) => (
            Arm::InstructionsLoaded(v1::LogInstructionsLoaded {
                file_path: e.file_path.clone(),
                memory_type: e.memory_type.clone(),
                load_reason: e.load_reason.clone(),
                trigger_file_path: e.trigger_file_path.clone(),
                parent_file_path: e.parent_file_path.clone(),
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::TaskCreated(e) => (
            Arm::Task(v1::LogTask {
                prompt_id: e.prompt_id.clone(),
                task_id: e.task_id.clone(),
                subject: e.subject.clone(),
                teammate_name: e.teammate_name.clone(),
                state: v1::log_task::State::Created as i32,
            }),
            e.extra.clone().into_iter().collect(),
        ),
        RunEvent::TaskCompleted(e) => (
            Arm::Task(v1::LogTask {
                prompt_id: e.prompt_id.clone(),
                task_id: e.task_id.clone(),
                subject: e.subject.clone(),
                teammate_name: e.teammate_name.clone(),
                state: v1::log_task::State::Completed as i32,
            }),
            e.extra.clone().into_iter().collect(),
        ),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "projection.test.rs"]
mod tests;
