//! The log folded from the session stream: typed entries, engine-neutral,
//! naming no session, harp or engine; each arm's fields; `seq` counted
//! here; a stream's repeat adds nothing; an engine's data is the entry's
//! `extra` and nothing else.

use std::collections::BTreeMap;

use angzarr_embedded::Timestamp;
use daemon_proto::v1::{log_compaction, log_entry::Entry as Arm, log_tool};
use sessions::{CompactionPhase, SessionEvent};

use super::*;

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

fn prompt(text: &str) -> SessionEvent {
    SessionEvent::PromptSubmitted(sessions::PromptSubmitted {
        prompt_id: "p1".to_string(),
        prompt: text.to_string(),
        ..Default::default()
    })
}

fn delta(message: &str, index: u32, is_final: bool, text: &str) -> SessionEvent {
    SessionEvent::AssistantTextShown(sessions::AssistantTextShown {
        prompt_id: "p1".to_string(),
        turn_id: "t1".to_string(),
        message_id: message.to_string(),
        index,
        is_final,
        text: text.to_string(),
        ..Default::default()
    })
}

fn tool() -> sessions::ToolCalled {
    sessions::ToolCalled {
        prompt_id: "p1".to_string(),
        tool_use_id: "toolu_1".to_string(),
        tool: "Bash".to_string(),
        input: r#"{"command":"echo hi"}"#.to_string(),
        response_bytes: 3,
        response_sha256: "ab".repeat(32),
        status: None,
        ..Default::default()
    }
}

fn turn_ended() -> SessionEvent {
    SessionEvent::TurnEnded(sessions::TurnEnded {
        prompt_id: "p1".to_string(),
        ..Default::default()
    })
}

fn not_a_log_event() -> SessionEvent {
    SessionEvent::KeptChanged(sessions::KeptChanged { kept: true })
}

fn arm(entry: Option<v1::LogEntry>) -> Arm {
    entry.expect("an entry").entry.expect("an arm")
}

/// A submitted prompt folds into a prompt entry dated at its event's instant, with the first sequence number.
#[test]
fn a_prompt_is_a_prompt_entry_at_its_events_instant() {
    let mut p = Projection::new();
    let entry = p
        .fold(3, at(1_700_000_000), &prompt("echo hi\nplease"))
        .expect("an entry");
    assert_eq!(entry.time.as_ref().map(|t| t.seconds), Some(1_700_000_000));
    assert_eq!(entry.seq, 0);
    assert_eq!(
        entry.entry,
        Some(Arm::Prompt(v1::LogPrompt {
            prompt_id: "p1".to_string(),
            text: "echo hi\nplease".to_string(),
        }))
    );
}

/// Every assistant text delta is a words entry of its own, carrying its message id, index and final flag; a reader joins a message's pieces afterwards.
#[test]
fn every_delta_is_a_words_entry() {
    let mut p = Projection::new();
    let first = arm(p.fold(4, at(10), &delta("m1", 0, false, "The command ")));
    let last = arm(p.fold(5, at(11), &delta("m1", 2, true, "and printed hi.")));
    assert_eq!(
        first,
        Arm::Words(v1::LogWords {
            prompt_id: "p1".to_string(),
            turn_id: "t1".to_string(),
            message_id: "m1".to_string(),
            index: 0,
            is_final: false,
            text: "The command ".to_string(),
        })
    );
    let Arm::Words(last) = last else {
        panic!("words")
    };
    assert!(last.is_final);
    assert_eq!(last.index, 2);
}

/// A tool entry reports how the call ended when the engine said, and carries no status when it did not.
#[test]
fn a_tool_entry_carries_the_calls_status_when_it_is_known() {
    for (status, said) in [
        (
            sessions::ToolCallStatus::Completed,
            log_tool::Status::Completed,
        ),
        (sessions::ToolCallStatus::Error, log_tool::Status::Error),
    ] {
        let mut called = tool();
        called.status = Some(status);
        let Arm::Tool(entry) =
            arm(Projection::new().fold(7, at(0), &SessionEvent::ToolCalled(called)))
        else {
            panic!("tool")
        };
        assert_eq!(entry.status, Some(said as i32));
    }
    let Arm::Tool(unknown) =
        arm(Projection::new().fold(7, at(0), &SessionEvent::ToolCalled(tool())))
    else {
        panic!("tool")
    };
    assert_eq!(unknown.status, None, "no status where the engine said none");
}

/// Neither a tool's input (it can hold whole files) nor its result is stored in the entry: each is its size and SHA-256 beside the tool's name, and a call recorded without the input text has none.
#[test]
fn a_tool_recorded_without_its_input_text_reads_as_size_and_digest_only() {
    let mut called = tool();
    called.input = String::new();
    called.input_bytes = Some(20);
    called.input_sha256 = Some("1e".repeat(32));
    let Arm::Tool(entry) = arm(Projection::new().fold(7, at(0), &SessionEvent::ToolCalled(called)))
    else {
        panic!("tool")
    };
    assert_eq!(
        entry,
        v1::LogTool {
            prompt_id: "p1".to_string(),
            tool_use_id: "toolu_1".to_string(),
            name: "Bash".to_string(),
            input: String::new(),
            input_bytes: 20,
            input_sha256: "1e".repeat(32),
            response_bytes: 3,
            response_sha256: "ab".repeat(32),
            status: None,
        }
    );
}

/// A call recorded with its input text reads with that text whole in its entry, with the size and digest worked out.
#[test]
fn a_tool_entry_carries_the_input_text_with_its_size_and_digest() {
    let Arm::Tool(entry) = arm(Projection::new().fold(7, at(0), &SessionEvent::ToolCalled(tool())))
    else {
        panic!("tool")
    };
    assert_eq!(entry.input, r#"{"command":"echo hi"}"#);
    assert_eq!(entry.input_bytes, 21);
    assert_eq!(
        entry.input_sha256,
        "1eab1ef18bb109ae99f48bfe7efaba9dde08e27bdb46438214bd6c65eb3ff2ff"
    );
}

/// A turn end, a compaction (before and after, keeping only the summary's size and digest) and a conversation clear each fold into their own entry arm.
#[test]
fn a_turn_end_a_compaction_and_a_clear_have_their_own_arms() {
    let mut p = Projection::new();
    assert_eq!(
        arm(p.fold(1, at(0), &turn_ended())),
        Arm::TurnEnd(v1::LogTurnEnd {
            prompt_id: "p1".to_string()
        })
    );
    let compaction = arm(p.fold(
        3,
        at(0),
        &SessionEvent::Compacted(sessions::Compacted {
            prompt_id: "p1".to_string(),
            phase: CompactionPhase::After,
            trigger: "auto".to_string(),
            summary_bytes: 12,
            summary_sha256: "ab".to_string(),
            extra: Default::default(),
        }),
    ));
    // Of the summary, its size and digest and nothing of its text.
    assert_eq!(
        compaction,
        Arm::Compaction(v1::LogCompaction {
            prompt_id: "p1".to_string(),
            phase: log_compaction::Phase::After as i32,
            trigger: "auto".to_string(),
            summary_bytes: 12,
            summary_sha256: "ab".to_string(),
        })
    );
    let before = arm(p.fold(
        4,
        at(0),
        &SessionEvent::Compacted(sessions::Compacted {
            prompt_id: "p1".to_string(),
            phase: CompactionPhase::Before,
            trigger: String::new(),
            summary_bytes: 0,
            summary_sha256: String::new(),
            extra: Default::default(),
        }),
    ));
    let Arm::Compaction(before) = before else {
        panic!("compaction")
    };
    assert_eq!(before.phase, log_compaction::Phase::Before as i32);
    assert_eq!(
        arm(p.fold(
            5,
            at(0),
            &SessionEvent::ConversationCleared(sessions::ConversationCleared {
                native_session: "n2".to_string(),
                trigger: "clear".to_string(),
                ..Default::default()
            }),
        )),
        Arm::Clear(v1::LogClear {
            native_session: "n2".to_string(),
            trigger: "clear".to_string(),
        })
    );
}

/// A fact a hook dropped appears as a gap entry in its place, naming what was dropped, why and when the hook dropped it, while the entry's own time is when the gap was recorded.
#[test]
fn a_capture_gap_is_a_gap_entry_in_its_place() {
    let mut p = Projection::new();
    p.fold(1, at(1_700_000_000), &prompt("hi"));
    let entry = p
        .fold(
            2,
            at(1_700_000_100),
            &SessionEvent::CaptureGapped(sessions::CaptureGapped {
                dropped: "hook:turn-end:s:p1".to_string(),
                why: "bound".to_string(),
                dropped_at: Timestamp {
                    seconds: 1_700_000_050,
                    nanos: 0,
                },
                stamp: "v0.2.0-aaaaaaa".to_string(),
            }),
        )
        .expect("an entry");
    assert_eq!(entry.time.as_ref().map(|t| t.seconds), Some(1_700_000_100));
    let Some(Arm::Gap(gap)) = entry.entry else {
        panic!("gap")
    };
    assert_eq!(gap.dropped, "hook:turn-end:s:p1");
    assert_eq!(gap.why, "bound");
    assert_eq!(gap.dropped_at.map(|t| t.seconds), Some(1_700_000_050));
}

/// The retired session-ended event makes no entry and takes no sequence number.
#[test]
fn a_retired_session_end_makes_no_entry_and_takes_no_seq() {
    let mut p = Projection::new();
    assert_eq!(p.fold(1, at(0), &turn_ended()).map(|e| e.seq), Some(0));
    let ended = p.fold(
        2,
        at(0),
        &SessionEvent::SessionEnded(sessions::SessionEnded {
            native_session: "n1".to_string(),
            reason: "prompt_input_exit".to_string(),
        }),
    );
    assert!(ended.is_none(), "{ended:?}");
    assert_eq!(p.fold(3, at(0), &prompt("again")).map(|e| e.seq), Some(1));
    assert_eq!(p.entries(), 2);
}

/// The sequence number counts entries in stream order, not stream pages, so events that make no entry leave no hole.
#[test]
fn seq_counts_entries_in_stream_order_not_pages() {
    let mut p = Projection::new();
    let mut seqs = Vec::new();
    for (page, event) in [
        (2, prompt("a")),
        (3, not_a_log_event()),
        (9, delta("m1", 0, true, "b")),
        (40, SessionEvent::ToolCalled(tool())),
    ] {
        seqs.extend(p.fold(page, at(0), &event).map(|e| e.seq));
    }
    assert_eq!(seqs, [0, 1, 2]);
    assert_eq!(p.entries(), 3);
}

/// An event that is not a log event adds no entry.
#[test]
fn an_event_that_is_not_the_logs_adds_no_entry() {
    let mut p = Projection::new();
    assert!(p.fold(0, at(0), &not_a_log_event()).is_none());
    assert_eq!(p.entries(), 0);
}

/// When the store delivers a page again, as a catch-up restart does, no entry is doubled and the repeat takes no sequence number.
#[test]
fn a_page_handed_again_adds_no_entry() {
    let mut p = Projection::new();
    assert!(p.fold(2, at(0), &prompt("a")).is_some());
    assert!(p.fold(2, at(0), &prompt("a")).is_none());
    assert_eq!(
        p.fold(3, at(0), &delta("m1", 0, true, "b")).map(|e| e.seq),
        Some(1),
        "the repeat took no seq"
    );
}

/// The log names no session, harp or engine, so an entry's proto3 JSON has no field for one.
#[test]
fn an_entrys_json_names_no_session_harp_or_engine() {
    let entry = Projection::new()
        .fold(1, at(0), &prompt("hi"))
        .expect("an entry");
    let json = serde_json::to_value(&entry).unwrap();
    for key in ["v", "harp", "session_id", "engine", "kind", "line"] {
        assert!(json.get(key).is_none(), "{key} in {json}");
    }
    assert!(json.get("prompt").is_some(), "{json}");
}

/// What an engine adapter attached to an observation reaches the entry's `extra` unchanged in every arm, without changing any common field, and nothing is carried when none was attached.
#[test]
fn an_observations_engine_data_is_the_entrys_extra_and_nothing_else() {
    let extra: BTreeMap<String, String> =
        BTreeMap::from([("opencode.part_id".to_string(), "prt_1".to_string())]);
    let with = |event: SessionEvent| Projection::new().fold(1, at(0), &event).unwrap();
    let mut called = tool();
    called.extra = extra.clone();
    let tool_entry = with(SessionEvent::ToolCalled(called));
    assert_eq!(tool_entry.extra, extra);
    let plain = with(SessionEvent::ToolCalled(tool()));
    assert!(plain.extra.is_empty(), "none attached, none carried");
    assert_eq!(plain.entry, tool_entry.entry, "the arm is the same");
    let SessionEvent::AssistantTextShown(mut shown) = delta("m1", 0, true, "x") else {
        unreachable!()
    };
    shown.extra = extra.clone();
    assert_eq!(with(SessionEvent::AssistantTextShown(shown)).extra, extra);
    let SessionEvent::PromptSubmitted(mut asked) = (match prompt("x") {
        e @ SessionEvent::PromptSubmitted(_) => e,
        _ => unreachable!(),
    }) else {
        unreachable!()
    };
    asked.extra = extra.clone();
    assert_eq!(with(SessionEvent::PromptSubmitted(asked)).extra, extra);
}

/// A tool's start is a log entry of its own naming the tool, with no input, not even its size, and the engine's data as `extra`.
#[test]
fn a_tool_start_is_an_entry_of_its_own_with_no_input() {
    let started = sessions::ToolStarted {
        prompt_id: "p1".to_string(),
        tool_use_id: "toolu_1".to_string(),
        tool: "Bash".to_string(),
        extra: [("claude-code.summary".to_string(), "cargo build".to_string())]
            .into_iter()
            .collect(),
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::ToolStarted(started))
        .expect("an entry");
    assert_eq!(
        entry.extra.get("claude-code.summary").map(String::as_str),
        Some("cargo build")
    );
    assert_eq!(
        entry.entry,
        Some(Arm::ToolStarted(v1::LogToolStarted {
            prompt_id: "p1".to_string(),
            tool_use_id: "toolu_1".to_string(),
            name: "Bash".to_string(),
        }))
    );
}

/// A failed tool becomes a log entry with the call's names and the error's size and digest, not its text.
#[test]
fn tool_failed_is_a_log_entry_with_the_calls_names_and_the_errors_size_and_digest() {
    let failed = sessions::ToolFailed {
        prompt_id: "p1".to_string(),
        tool_use_id: "t1".to_string(),
        tool: "Bash".to_string(),
        error_bytes: 6,
        error_sha256: "ab".to_string(),
        is_interrupt: true,
        duration_ms: Some(9),
        extra: [("claude-code.result".to_string(), "boom".to_string())]
            .into_iter()
            .collect(),
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::ToolFailed(failed))
        .expect("an entry");
    assert_eq!(
        entry.extra.get("claude-code.result").map(String::as_str),
        Some("boom")
    );
    assert_eq!(
        entry.entry,
        Some(Arm::ToolFailed(v1::LogToolFailed {
            prompt_id: "p1".to_string(),
            tool_use_id: "t1".to_string(),
            name: "Bash".to_string(),
            error_bytes: 6,
            error_sha256: "ab".to_string(),
            is_interrupt: true,
            duration_ms: Some(9),
        }))
    );
}

/// A failed turn becomes a log entry with its error class, carrying the engine's data as `extra`.
#[test]
fn turn_failed_is_a_log_entry() {
    let failed = sessions::TurnFailed {
        prompt_id: "p1".to_string(),
        error: "rate_limit".to_string(),
        details_bytes: 3,
        details_sha256: "ab".to_string(),
        extra: [("claude-code.result".to_string(), "429".to_string())]
            .into_iter()
            .collect(),
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::TurnFailed(failed))
        .expect("an entry");
    assert_eq!(
        entry.extra.get("claude-code.result").map(String::as_str),
        Some("429")
    );
    assert_eq!(
        entry.entry,
        Some(Arm::TurnFailed(v1::LogTurnFailed {
            prompt_id: "p1".to_string(),
            error: "rate_limit".to_string(),
        }))
    );
}

/// A subagent start becomes a subagent entry in the started state.
#[test]
fn subagent_started_is_a_log_entry() {
    let started = sessions::SubagentStarted {
        prompt_id: "p1".to_string(),
        agent_id: "a1".to_string(),
        agent_type: "Explore".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::SubagentStarted(started))
        .expect("an entry");
    assert_eq!(
        entry.entry,
        Some(Arm::Subagent(v1::LogSubagent {
            prompt_id: "p1".to_string(),
            agent_id: "a1".to_string(),
            agent_type: "Explore".to_string(),
            state: v1::log_subagent::State::Started as i32,
        }))
    );
}

/// A subagent stop becomes a subagent entry in the stopped state.
#[test]
fn subagent_stopped_is_a_log_entry() {
    let stopped = sessions::SubagentStopped {
        agent_id: "a1".to_string(),
        agent_type: "Explore".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::SubagentStopped(stopped))
        .expect("an entry");
    assert!(matches!(
        entry.entry,
        Some(Arm::Subagent(ref sub)) if sub.state == v1::log_subagent::State::Stopped as i32
    ));
}

/// A notification becomes a log entry with its type and title.
#[test]
fn notified_is_a_log_entry() {
    let note = sessions::Notified {
        prompt_id: "p1".to_string(),
        notification_type: "permission_prompt".to_string(),
        title: "Permission".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::Notified(note))
        .expect("an entry");
    assert_eq!(
        entry.entry,
        Some(Arm::Notified(v1::LogNotified {
            prompt_id: "p1".to_string(),
            notification_type: "permission_prompt".to_string(),
            title: "Permission".to_string(),
        }))
    );
}

/// A denied tool becomes a log entry naming the tool and the reason.
#[test]
fn tool_denied_is_a_log_entry() {
    let denied = sessions::ToolDenied {
        prompt_id: "p1".to_string(),
        tool_use_id: "t1".to_string(),
        tool: "Bash".to_string(),
        reason: "denied by rule".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::ToolDenied(denied))
        .expect("an entry");
    assert_eq!(
        entry.entry,
        Some(Arm::ToolDenied(v1::LogToolDenied {
            prompt_id: "p1".to_string(),
            tool_use_id: "t1".to_string(),
            name: "Bash".to_string(),
            reason: "denied by rule".to_string(),
        }))
    );
}

/// The end of an engine session becomes a log entry with its native session and reason.
#[test]
fn engine_session_ended_is_a_log_entry() {
    let ended = sessions::EngineSessionEnded {
        native_session: "n1".to_string(),
        reason: "clear".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::EngineSessionEnded(ended))
        .expect("an entry");
    assert_eq!(
        entry.entry,
        Some(Arm::EngineSessionEnd(v1::LogEngineSessionEnd {
            native_session: "n1".to_string(),
            reason: "clear".to_string(),
        }))
    );
}

/// An MCP elicitation being asked becomes an elicitation entry in the asked state.
#[test]
fn elicitation_asked_is_a_log_entry() {
    let asked = sessions::ElicitationAsked {
        mcp_server: "github".to_string(),
        mode: "form".to_string(),
        elicitation_id: "e1".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::ElicitationAsked(asked))
        .expect("an entry");
    assert_eq!(
        entry.entry,
        Some(Arm::Elicitation(v1::LogElicitation {
            mcp_server: "github".to_string(),
            mode: "form".to_string(),
            elicitation_id: "e1".to_string(),
            action: String::new(),
            state: v1::log_elicitation::State::Asked as i32,
        }))
    );
}

/// An answered elicitation becomes an elicitation entry in the answered state carrying the action.
#[test]
fn elicitation_answered_is_a_log_entry() {
    let answered = sessions::ElicitationAnswered {
        mcp_server: "github".to_string(),
        action: "decline".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::ElicitationAnswered(answered))
        .expect("an entry");
    assert!(matches!(
        entry.entry,
        Some(Arm::Elicitation(ref e)) if e.action == "decline"
            && e.state == v1::log_elicitation::State::Answered as i32
    ));
}

/// A prompt expansion becomes a log entry with its type, command and the sizes and digest of the expansion.
#[test]
fn prompt_expanded_is_a_log_entry() {
    let expanded = sessions::PromptExpanded {
        prompt_id: "p1".to_string(),
        expansion_type: "slash_command".to_string(),
        command_name: "review".to_string(),
        args_bytes: 10,
        expansion_bytes: 18,
        expansion_sha256: "ab".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::PromptExpanded(expanded))
        .expect("an entry");
    assert_eq!(
        entry.entry,
        Some(Arm::PromptExpanded(v1::LogPromptExpanded {
            prompt_id: "p1".to_string(),
            expansion_type: "slash_command".to_string(),
            command_name: "review".to_string(),
            args_bytes: 10,
            expansion_bytes: 18,
            expansion_sha256: "ab".to_string(),
        }))
    );
}

/// A loaded instructions file becomes a log entry with its path, memory type and load reason.
#[test]
fn instructions_loaded_is_a_log_entry() {
    let loaded = sessions::InstructionsLoaded {
        file_path: "/p/CLAUDE.md".to_string(),
        memory_type: "Project".to_string(),
        load_reason: "session_start".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::InstructionsLoaded(loaded))
        .expect("an entry");
    assert_eq!(
        entry.entry,
        Some(Arm::InstructionsLoaded(v1::LogInstructionsLoaded {
            file_path: "/p/CLAUDE.md".to_string(),
            memory_type: "Project".to_string(),
            load_reason: "session_start".to_string(),
            trigger_file_path: String::new(),
            parent_file_path: String::new(),
        }))
    );
}

/// A created task becomes a task entry in the created state.
#[test]
fn task_created_is_a_log_entry() {
    let task = sessions::TaskCreated {
        task_id: "t1".to_string(),
        subject: "Write the tests".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::TaskCreated(task))
        .expect("an entry");
    assert!(matches!(
        entry.entry,
        Some(Arm::Task(ref t)) if t.task_id == "t1" && t.state == v1::log_task::State::Created as i32
    ));
}

/// A completed task becomes a task entry in the completed state.
#[test]
fn task_completed_is_a_log_entry() {
    let task = sessions::TaskCompleted {
        task_id: "t1".to_string(),
        subject: "Write the tests".to_string(),
        ..Default::default()
    };
    let entry = Projection::new()
        .fold(5, at(10), &SessionEvent::TaskCompleted(task))
        .expect("an entry");
    assert!(matches!(
        entry.entry,
        Some(Arm::Task(ref t)) if t.task_id == "t1" && t.state == v1::log_task::State::Completed as i32
    ));
}
