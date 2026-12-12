//! What the engine's hooks observed, recorded on the run's stream (ruling
//! "Capture"): each fact is something that already happened, so never refused;
//! recorded as its event on a run that was enqueued (ended or not), nothing on
//! a stream with no run; a redelivery (the same external id) is a DUPLICATE.

use angzarr_embedded::markup::DomainMessage;

use crate::aggregate::tests::Run;
use crate::{
    CompactionPhase, RecordAssistantText, RecordCaptureGap, RecordCompaction,
    RecordConversationCleared, RecordElicitationAnswered, RecordElicitationAsked,
    RecordEngineSessionEnded, RecordEngineTurnFailed, RecordInstructionsLoaded, RecordNotified,
    RecordPromptExpanded, RecordPromptSubmitted, RecordSubagentStarted, RecordSubagentStopped,
    RecordTaskCompleted, RecordTaskCreated, RecordToolCall, RecordToolDenied, RecordToolFailed,
    RecordToolStarted, RecordTurnEnded, RunEvent, ToolCallStatus,
};

/// `fact` under `key` is recorded once as the event `is` reads, on an
/// enqueued run; its redelivery records nothing; a stream with no run takes
/// none of it.
fn is_recorded_once<F: DomainMessage + Clone>(fact: F, key: &str, is: fn(&RunEvent) -> bool) {
    let mut run = Run::enqueued();
    let events = run.fact(fact.clone(), key);
    assert!(
        matches!(events.as_slice(), [event] if is(event)),
        "{key}: {events:?}"
    );
    assert!(
        run.is_duplicate(fact.clone(), key),
        "{key}: a redelivery is a DUPLICATE"
    );
    assert!(
        Run::new().fact(fact, key).is_empty(),
        "{key}: a stream with no run records nothing"
    );
}

/// The first seven of the 21 capture facts are each recorded once as their own event on an enqueued run.
#[test]
fn test_the_prompt_and_tool_capture_facts_are_each_recorded_once_as_their_event_on_a_run() {
    is_recorded_once(
        RecordPromptSubmitted {
            prompt_id: "p1".to_string(),
            prompt: "echo hi".to_string(),
            ..Default::default()
        },
        "hook:prompt:s:p1",
        |e| matches!(e, RunEvent::PromptSubmitted(p) if p.prompt == "echo hi"),
    );
    is_recorded_once(
        RecordAssistantText {
            message_id: "m1".to_string(),
            text: "hi".to_string(),
            ..Default::default()
        },
        "hook:text:s:m1:0",
        |e| matches!(e, RunEvent::AssistantTextShown(t) if t.text == "hi"),
    );
    is_recorded_once(
        RecordToolCall {
            tool_use_id: "t1".to_string(),
            tool: "Bash".to_string(),
            status: Some(ToolCallStatus::Error),
            ..Default::default()
        },
        "hook:tool:s:t1",
        |e| matches!(e, RunEvent::ToolCalled(t) if t.status == Some(ToolCallStatus::Error)),
    );
    is_recorded_once(
        RecordToolStarted {
            tool_use_id: "t1".to_string(),
            ..Default::default()
        },
        "hook:tool-start:s:t1",
        |e| matches!(e, RunEvent::ToolStarted(_)),
    );
    is_recorded_once(
        RecordTurnEnded {
            prompt_id: "p1".to_string(),
            ..Default::default()
        },
        "hook:turn-end:s:p1",
        |e| matches!(e, RunEvent::TurnEnded(_)),
    );
    is_recorded_once(
        RecordCompaction {
            prompt_id: "p1".to_string(),
            phase: CompactionPhase::After,
            trigger: "auto".to_string(),
            summary_bytes: 0,
            summary_sha256: String::new(),
            extra: Default::default(),
        },
        "hook:compact:s:p1:auto:after",
        |e| matches!(e, RunEvent::Compacted(c) if c.phase == CompactionPhase::After),
    );
    is_recorded_once(
        RecordCaptureGap {
            dropped: "hook:turn-end:s:p1".to_string(),
            why: "bound".to_string(),
            ..Default::default()
        },
        "hook:gap:hook:turn-end:s:p1",
        |e| matches!(e, RunEvent::CaptureGapped(g) if g.why == "bound"),
    );
}

/// The middle seven of the 21 capture facts are each recorded once as their own event on an enqueued run.
#[test]
fn test_the_turn_and_session_capture_facts_are_each_recorded_once_as_their_event_on_a_run() {
    is_recorded_once(
        RecordConversationCleared {
            native_session: "n2".to_string(),
            trigger: "clear".to_string(),
            ..Default::default()
        },
        "hook:clear:s:n2",
        |e| matches!(e, RunEvent::ConversationCleared(c) if c.native_session == "n2"),
    );
    is_recorded_once(
        RecordToolFailed {
            tool_use_id: "t1".to_string(),
            ..Default::default()
        },
        "hook:tool-failed:s:t1",
        |e| matches!(e, RunEvent::ToolFailed(_)),
    );
    is_recorded_once(
        RecordEngineTurnFailed {
            prompt_id: "p1".to_string(),
            ..Default::default()
        },
        "hook:turn-failed:s:p1",
        |e| matches!(e, RunEvent::TurnFailed(_)),
    );
    is_recorded_once(
        RecordSubagentStarted {
            agent_id: "a1".to_string(),
            ..Default::default()
        },
        "hook:subagent-start:s:a1",
        |e| matches!(e, RunEvent::SubagentStarted(_)),
    );
    is_recorded_once(
        RecordSubagentStopped {
            agent_id: "a1".to_string(),
            ..Default::default()
        },
        "hook:subagent-stop:s:a1",
        |e| matches!(e, RunEvent::SubagentStopped(_)),
    );
    is_recorded_once(
        RecordNotified {
            prompt_id: "p1".to_string(),
            ..Default::default()
        },
        "hook:notify:s:p1:0",
        |e| matches!(e, RunEvent::Notified(_)),
    );
    is_recorded_once(
        RecordToolDenied {
            tool_use_id: "t1".to_string(),
            ..Default::default()
        },
        "hook:tool-denied:s:t1",
        |e| matches!(e, RunEvent::ToolDenied(_)),
    );
}

/// The last seven of the 21 capture facts are each recorded once as their own event on an enqueued run.
#[test]
fn test_the_remaining_capture_facts_are_each_recorded_once_as_their_event_on_a_run() {
    is_recorded_once(
        RecordEngineSessionEnded {
            native_session: "n1".to_string(),
            reason: "exit".to_string(),
            ..Default::default()
        },
        "hook:engine-end:s:n1:exit",
        |e| matches!(e, RunEvent::EngineSessionEnded(_)),
    );
    is_recorded_once(
        RecordElicitationAsked {
            elicitation_id: "e1".to_string(),
            ..Default::default()
        },
        "hook:elicit:s:e1",
        |e| matches!(e, RunEvent::ElicitationAsked(_)),
    );
    is_recorded_once(
        RecordElicitationAnswered {
            elicitation_id: "e1".to_string(),
            ..Default::default()
        },
        "hook:elicit-result:s:e1",
        |e| matches!(e, RunEvent::ElicitationAnswered(_)),
    );
    is_recorded_once(
        RecordPromptExpanded {
            prompt_id: "p1".to_string(),
            command_name: "review".to_string(),
            ..Default::default()
        },
        "hook:expand:s:p1:review",
        |e| matches!(e, RunEvent::PromptExpanded(_)),
    );
    is_recorded_once(
        RecordInstructionsLoaded {
            file_path: "CLAUDE.md".to_string(),
            ..Default::default()
        },
        "hook:instructions:s:p1:session_start:CLAUDE.md",
        |e| matches!(e, RunEvent::InstructionsLoaded(_)),
    );
    is_recorded_once(
        RecordTaskCreated {
            task_id: "k1".to_string(),
            ..Default::default()
        },
        "hook:task-created:s:k1",
        |e| matches!(e, RunEvent::TaskCreated(_)),
    );
    is_recorded_once(
        RecordTaskCompleted {
            task_id: "k1".to_string(),
            ..Default::default()
        },
        "hook:task-completed:s:k1",
        |e| matches!(e, RunEvent::TaskCompleted(_)),
    );
}

/// A run that has ended still takes the engine's observations: they are
/// recorded, not gated on liveness (a hook may report something new after
/// its run has ended).
#[test]
fn test_a_run_that_has_ended_still_takes_a_capture_fact() {
    let mut run = Run::enqueued();
    run.fact(
        crate::RecordRunExited {
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    assert!(run.state().ended.is_some());
    let events = run.fact(
        RecordTurnEnded {
            prompt_id: "late".to_string(),
            ..Default::default()
        },
        "hook:turn-end:s:late",
    );
    assert!(
        matches!(events.as_slice(), [RunEvent::TurnEnded(_)]),
        "{events:?}"
    );
}

/// The engine's transcript of a conversation is located once a run: a resend of the same
/// conversation is a DUPLICATE, a new conversation (a clear's rotation) records its own, and the
/// run's state is as it was.
#[test]
fn test_a_located_transcript_is_recorded_once_per_conversation_and_changes_no_state() {
    is_recorded_once(
        crate::RecordTranscriptLocated {
            native_id: "n1".to_string(),
            path: "/h/.claude/projects/p/n1.jsonl".to_string(),
        },
        "transcript:s:n1",
        |e| matches!(e, RunEvent::TranscriptLocated(t) if t.path.ends_with("n1.jsonl")),
    );
    let mut run = Run::enqueued();
    let before = run.state();
    for (id, key) in [("n1", "transcript:s:n1"), ("n2", "transcript:s:n2")] {
        let events = run.fact(
            crate::RecordTranscriptLocated {
                native_id: id.to_string(),
                path: format!("/t/{id}.jsonl"),
            },
            key,
        );
        assert_eq!(events.len(), 1, "{id}: a rotation records its own");
    }
    assert_eq!(run.state(), before);
}

/// What the hooks observed changes nothing of the run's own state, so its
/// snapshot (the state's anchor) is the same with or without the transcript:
/// a long transcript does not lengthen the replay.
#[test]
fn test_capture_events_leave_the_runs_state_as_it_was() {
    let mut run = Run::enqueued();
    let before = run.state();
    run.fact(
        RecordPromptSubmitted {
            prompt_id: "p1".to_string(),
            ..Default::default()
        },
        "hook:prompt:s:p1",
    );
    run.fact(
        RecordTurnEnded {
            prompt_id: "p1".to_string(),
            ..Default::default()
        },
        "hook:turn-end:s:p1",
    );
    assert_eq!(run.state(), before);
}
