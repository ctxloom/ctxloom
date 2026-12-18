//! A log entry in plain words, the way the screen's log pane and its text
//! seam say it: no JSON, no envelope, no colour.

use daemon_proto::v1::{self, log_entry::Entry as Arm};

use super::{text_of as words_of, Of};
use crate::screen::Tone;

fn text_of(entry: &v1::LogEntry) -> String {
    words_of(entry, &Of::default())
}

fn entry(arm: Arm) -> v1::LogEntry {
    v1::LogEntry {
        entry: Some(arm),
        ..v1::LogEntry::default()
    }
}

fn lifecycle(kind: v1::log_lifecycle::Kind, run: u32, cause: &str, engine: &str) -> v1::LogEntry {
    entry(Arm::Lifecycle(v1::LogLifecycle {
        kind: kind as i32,
        run,
        cause: cause.to_string(),
        engine: engine.to_string(),
        ..v1::LogLifecycle::default()
    }))
}

/// Transcript entries read as plain words saying who said what: user, assistant, tool with sizes, turn end, compaction, clear and gap.
#[test]
fn the_transcripts_entries_read_as_who_said_what() {
    let said = |arm| text_of(&entry(arm));
    assert_eq!(
        said(Arm::Prompt(v1::LogPrompt {
            prompt_id: "p".to_string(),
            text: "review the migration".to_string()
        })),
        "user: review the migration"
    );
    assert_eq!(
        said(Arm::Words(v1::LogWords {
            text: "it is reversible".to_string(),
            ..v1::LogWords::default()
        })),
        "assistant: it is reversible"
    );
    assert_eq!(
        said(Arm::Tool(v1::LogTool {
            name: "Bash".to_string(),
            input_bytes: 120,
            response_bytes: 2100,
            ..v1::LogTool::default()
        })),
        "tool Bash, input 120 B, result 2.1 KB"
    );
    assert_eq!(
        said(Arm::Tool(v1::LogTool {
            name: "bash".to_string(),
            input_bytes: 20,
            response_bytes: 3,
            status: Some(v1::log_tool::Status::Error as i32),
            ..v1::LogTool::default()
        })),
        "tool bash, input 20 B, result 3 B, error"
    );
    assert_eq!(said(Arm::TurnEnd(v1::LogTurnEnd::default())), "turn ended");
    assert_eq!(
        said(Arm::Compaction(v1::LogCompaction {
            phase: v1::log_compaction::Phase::After as i32,
            trigger: "auto".to_string(),
            ..v1::LogCompaction::default()
        })),
        "compacted (after, auto)"
    );
    assert_eq!(
        said(Arm::Clear(v1::LogClear::default())),
        "conversation cleared"
    );
    assert_eq!(
        said(Arm::Gap(v1::LogGap {
            dropped: "hook:turn-end:s:p1".to_string(),
            why: "bound".to_string(),
            dropped_at: None,
        })),
        "gap: hook:turn-end:s:p1 not recorded (bound)"
    );
}

/// Lifecycle entries read as what the daemon did: started, run ended, re-hosted, restarted, resumed, closed, reopened and launch failed.
#[test]
fn the_daemons_entries_read_as_what_it_did() {
    use v1::log_lifecycle::Kind;
    let said = |kind, run, cause, engine| text_of(&lifecycle(kind, run, cause, engine));
    assert_eq!(said(Kind::Started, 0, "", "claude-code"), "started");
    assert_eq!(
        said(Kind::Exited, 1, "runner-exit", ""),
        "run 1 ended: runner-exit"
    );
    assert_eq!(said(Kind::Rehosted, 2, "", ""), "re-hosted, run 2");
    assert_eq!(said(Kind::Restarted, 2, "", ""), "restarted, run 2");
    assert_eq!(said(Kind::Resumed, 2, "", ""), "resumed, run 2");
    assert_eq!(
        said(Kind::RestartOwed, 2, "", ""),
        "a restart is owed for run 2"
    );
    assert_eq!(said(Kind::Closed, 0, "user", ""), "closed: user");
    assert_eq!(said(Kind::Reopened, 0, "resume", ""), "reopened: resume");
    assert_eq!(
        said(Kind::LaunchFailed, 0, "no credential", ""),
        "launch failed: no credential"
    );
}

/// The owner's launch-failed entry names the child it is of, and says why by
/// the refusal's code.
#[test]
fn a_launch_failed_entry_names_the_child() {
    let entry = text_of(&entry(Arm::Lifecycle(v1::LogLifecycle {
        kind: v1::log_lifecycle::Kind::LaunchFailed as i32,
        cause: "runs-no-credential".to_string(),
        child: "brisk-copper-moth".to_string(),
        ..v1::LogLifecycle::default()
    })));
    assert_eq!(
        entry,
        "launch of brisk-copper-moth failed: runs-no-credential"
    );
}

/// An ask reads as asked, then how it ended: answered, expired or withdrawn.
#[test]
fn an_ask_reads_as_asked_then_how_it_ended() {
    use v1::log_ask::State;
    let said = |state, option: &str| {
        text_of(&entry(Arm::Ask(v1::LogAsk {
            state: state as i32,
            ask: "ask-a".to_string(),
            tool: "Bash".to_string(),
            input_excerpt: "make test".to_string(),
            option: option.to_string(),
        })))
    };
    assert_eq!(said(State::Asked, ""), "ask-a: asked Bash make test");
    assert_eq!(
        said(State::Answered, "allow-once"),
        "ask-a: answered allow-once"
    );
    assert_eq!(said(State::Expired, ""), "ask-a: expired");
    assert_eq!(said(State::Withdrawn, ""), "ask-a: withdrawn");
}

/// An entry of a kind this ctxloom does not know says so, never its JSON.
#[test]
fn an_entry_of_no_known_arm_says_so() {
    assert_eq!(
        text_of(&v1::LogEntry::default()),
        "(an entry this ctxloom cannot read)"
    );
}

/// The engine's own data is not in the plain words.
#[test]
fn an_engines_extra_is_not_in_the_words() {
    let mut with = entry(Arm::TurnEnd(v1::LogTurnEnd::default()));
    with.extra
        .insert("opencode.part_id".to_string(), "prt_1".to_string());
    assert_eq!(text_of(&with), "turn ended");
}

/// A tool entry of `tool` with the path its engine's adapter attached.
fn tool_with_path(tool: &str, key: &str, path: &str, input: u64, result: u64) -> v1::LogEntry {
    let mut with = entry(Arm::Tool(v1::LogTool {
        name: tool.to_string(),
        input_bytes: input,
        response_bytes: result,
        ..v1::LogTool::default()
    }));
    with.extra.insert(key.to_string(), path.to_string());
    with
}

/// A file tool's entry shows the path its adapter attached, relative to the project root when under it and as given otherwise; sizes are said as people read them.
#[test]
fn a_file_tools_path_is_shown_relative_to_the_project_root() {
    let of = Of {
        project_root: "/work/proj",
        engine: "claude-code",
    };
    let said = |path: &str| {
        words_of(
            &tool_with_path("Edit", "claude-code.path", path, 4200, 12),
            &of,
        )
    };
    assert_eq!(
        said("/work/proj/src/lib.rs"),
        "tool Edit, src/lib.rs, input 4.1 KB, result 12 B"
    );
    assert_eq!(
        said("/etc/hosts"),
        "tool Edit, /etc/hosts, input 4.1 KB, result 12 B",
        "outside the root, as given"
    );
    // A sibling that merely shares the root's prefix is not under it.
    assert_eq!(
        said("/work/proj-other/a.rs"),
        "tool Edit, /work/proj-other/a.rs, input 4.1 KB, result 12 B"
    );
    assert_eq!(
        said("src/a.rs"),
        "tool Edit, src/a.rs, input 4.1 KB, result 12 B",
        "a relative path is as given"
    );
}

/// A tool call that carries its input text says it, each line indented under the call; a call recorded without the text reads as sizes only.
#[test]
fn a_tool_calls_input_text_is_shown_under_the_call_when_recorded() {
    let tool = |input: &str| {
        entry(Arm::Tool(v1::LogTool {
            name: "Write".to_string(),
            input: input.to_string(),
            input_bytes: 20,
            response_bytes: 2,
            ..v1::LogTool::default()
        }))
    };
    assert_eq!(
        text_of(&tool("{\"a\":1}\nsecond")),
        "tool Write, input 20 B, result 2 B\n  input:\n    {\"a\":1}\n    second"
    );
    assert_eq!(
        text_of(&tool("")),
        "tool Write, input 20 B, result 2 B",
        "a call recorded without its text reads as size only"
    );
}

/// Only the session's own engine's key is read; another's, or none, shows no
/// path, and the tool is still named.
#[test]
fn only_the_sessions_engines_path_is_shown() {
    let of = Of {
        project_root: "/work/proj",
        engine: "opencode",
    };
    assert_eq!(
        words_of(
            &tool_with_path("read", "opencode.path", "/work/proj/a.rs", 20, 3),
            &of
        ),
        "tool read, a.rs, input 20 B, result 3 B"
    );
    assert_eq!(
        words_of(
            &tool_with_path("read", "claude-code.path", "/work/proj/a.rs", 20, 3),
            &of
        ),
        "tool read, input 20 B, result 3 B"
    );
}

/// Sizes are said in bytes below 1 KB, then in KB and MB with one decimal.
#[test]
fn sizes_are_said_in_bytes_kilobytes_and_megabytes() {
    let of = Of::default();
    let said = |bytes| {
        words_of(
            &entry(Arm::Tool(v1::LogTool {
                name: "Bash".to_string(),
                response_bytes: bytes,
                ..v1::LogTool::default()
            })),
            &of,
        )
    };
    assert_eq!(said(0), "tool Bash, input 0 B, result 0 B");
    assert_eq!(said(1023), "tool Bash, input 0 B, result 1023 B");
    assert_eq!(said(1024), "tool Bash, input 0 B, result 1.0 KB");
    assert_eq!(said(1_572_864), "tool Bash, input 0 B, result 1.5 MB");
}

/// Data yes, display no: the started entry carries its engine, and the words
/// do not say it.
#[test]
fn a_started_entry_keeps_its_engine_in_the_data_and_not_in_the_words() {
    let started = lifecycle(v1::log_lifecycle::Kind::Started, 0, "", "claude-code");
    assert_eq!(text_of(&started), "started");
    let Some(Arm::Lifecycle(data)) = &started.entry else {
        panic!("lifecycle")
    };
    assert_eq!(data.engine, "claude-code");
}

/// A tool entry of the engine `engine` with its engine data `extra`.
fn tool_with(tool: &str, engine_data: &[(&str, &str)]) -> v1::LogEntry {
    let mut with = entry(Arm::Tool(v1::LogTool {
        name: tool.to_string(),
        input_bytes: 120,
        response_bytes: 2150,
        ..v1::LogTool::default()
    }));
    for (key, value) in engine_data {
        with.extra.insert(key.to_string(), value.to_string());
    }
    with
}

/// A tool's summary is what the entry says of the call, its result's lines follow indented, and a command's exit code ends the first line.
#[test]
fn a_tools_summary_and_result_are_said_in_words() {
    let of = Of {
        project_root: "/work/proj",
        engine: "claude-code",
    };
    assert_eq!(
        words_of(
            &tool_with(
                "Bash",
                &[
                    ("claude-code.summary", "cargo build --release"),
                    ("claude-code.result", "Compiling x\nFinished"),
                ]
            ),
            &of
        ),
        "tool Bash: cargo build --release\n  Compiling x\n  Finished"
    );
    assert_eq!(
        words_of(
            &tool_with("Grep", &[("claude-code.summary", "\"TODO\" in src/")]),
            &of
        ),
        "tool Grep: \"TODO\" in src/"
    );
    assert_eq!(
        words_of(
            &tool_with(
                "Bash",
                &[
                    ("claude-code.summary", "make"),
                    ("claude-code.exit", "2"),
                    ("claude-code.result", "no rule"),
                ]
            ),
            &of
        ),
        "tool Bash: make (exit 2)\n  no rule"
    );
}

/// A tool result with no summary follows the sizes on indented lines, and a file tool keeps its path.
#[test]
fn a_result_alone_follows_the_sizes_and_a_file_tool_keeps_its_path() {
    let of = Of {
        project_root: "/work/proj",
        engine: "claude-code",
    };
    assert_eq!(
        words_of(&tool_with("Foo", &[("claude-code.result", "done")]), &of),
        "tool Foo, input 120 B, result 2.1 KB\n  done"
    );
    assert_eq!(
        words_of(
            &tool_with(
                "Read",
                &[
                    ("claude-code.path", "/work/proj/a.rs"),
                    ("claude-code.result", "fn main() {}"),
                ]
            ),
            &of
        ),
        "tool Read, a.rs, input 120 B, result 2.1 KB\n  fn main() {}"
    );
}

/// Only the session's own engine's summary key is read; another engine's is ignored.
#[test]
fn another_engines_summary_is_not_read() {
    let of = Of {
        project_root: "",
        engine: "opencode",
    };
    assert_eq!(
        words_of(&tool_with("bash", &[("claude-code.summary", "ls")]), &of),
        "tool bash, input 120 B, result 2.1 KB"
    );
}

/// A tool's start is an entry of its own, naming the tool and, as its engine's summary, what it was asked to do, never its input.
#[test]
fn a_tools_start_says_the_tool_and_its_summary() {
    let mut started = entry(Arm::ToolStarted(v1::LogToolStarted {
        name: "Bash".to_string(),
        tool_use_id: "toolu_1".to_string(),
        ..v1::LogToolStarted::default()
    }));
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    assert_eq!(words_of(&started, &of), "tool Bash started");
    started
        .extra
        .insert("claude-code.summary".to_string(), "cargo build".to_string());
    assert_eq!(words_of(&started, &of), "tool Bash started: cargo build");
    // Another engine's summary is not this session's to say.
    let other = Of {
        project_root: "",
        engine: "opencode",
    };
    assert_eq!(words_of(&started, &other), "tool Bash started");
    assert_eq!(super::tone_of(&started, &of), Some(Tone::Tool));
}

/// A failed tool reads as what failed, with its summary and result lines, or as interrupted when it was, in the fault tone.
#[test]
fn tool_failed_reads_as_what_failed_and_why() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let mut failed = entry(Arm::ToolFailed(v1::LogToolFailed {
        name: "Bash".to_string(),
        ..v1::LogToolFailed::default()
    }));
    assert_eq!(words_of(&failed, &of), "tool Bash failed");
    failed
        .extra
        .insert("claude-code.summary".to_string(), "cargo build".to_string());
    failed
        .extra
        .insert("claude-code.result".to_string(), "exit 2\nboom".to_string());
    assert_eq!(
        words_of(&failed, &of),
        "tool Bash failed: cargo build\n  exit 2\n  boom"
    );
    assert_eq!(super::tone_of(&failed, &of), Some(Tone::Fault));
    let interrupted = entry(Arm::ToolFailed(v1::LogToolFailed {
        name: "Bash".to_string(),
        is_interrupt: true,
        ..v1::LogToolFailed::default()
    }));
    assert_eq!(words_of(&interrupted, &of), "tool Bash interrupted");
}

/// A failed turn reads as the error and any result lines, in the fault tone.
#[test]
fn turn_failed_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let mut failed = entry(Arm::TurnFailed(v1::LogTurnFailed {
        prompt_id: "p1".to_string(),
        error: "rate_limit".to_string(),
    }));
    assert_eq!(words_of(&failed, &of), "turn failed: rate_limit");
    failed
        .extra
        .insert("claude-code.result".to_string(), "429\nretry".to_string());
    assert_eq!(
        words_of(&failed, &of),
        "turn failed: rate_limit\n  429\n  retry"
    );
    assert_eq!(super::tone_of(&failed, &of), Some(Tone::Fault));
}

/// A subagent entry reads as started or finished with its type, or just started when it has none.
#[test]
fn subagent_started_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let sub = |state, agent_type: &str| {
        entry(Arm::Subagent(v1::LogSubagent {
            agent_type: agent_type.to_string(),
            state: state as i32,
            ..v1::LogSubagent::default()
        }))
    };
    let started = sub(v1::log_subagent::State::Started, "Explore");
    assert_eq!(words_of(&started, &of), "subagent Explore started");
    assert_eq!(
        words_of(&sub(v1::log_subagent::State::Stopped, "Explore"), &of),
        "subagent Explore finished"
    );
    assert_eq!(
        words_of(&sub(v1::log_subagent::State::Started, ""), &of),
        "subagent started"
    );
    assert_eq!(super::tone_of(&started, &of), Some(Tone::Tool));
}

/// A notification reads with its type and its title or summary, in the strong tone.
#[test]
fn notified_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let mut note = entry(Arm::Notified(v1::LogNotified {
        notification_type: "idle_prompt".to_string(),
        title: "Idle".to_string(),
        ..v1::LogNotified::default()
    }));
    assert_eq!(words_of(&note, &of), "notification (idle_prompt): Idle");
    note.extra.insert(
        "claude-code.summary".to_string(),
        "waiting for you".to_string(),
    );
    assert_eq!(
        words_of(&note, &of),
        "notification (idle_prompt): waiting for you"
    );
    assert_eq!(super::tone_of(&note, &of), Some(Tone::Strong));
}

/// A denied tool reads with its reason and summary, in the fault tone.
#[test]
fn tool_denied_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let mut denied = entry(Arm::ToolDenied(v1::LogToolDenied {
        name: "Bash".to_string(),
        reason: "denied by rule".to_string(),
        ..v1::LogToolDenied::default()
    }));
    assert_eq!(words_of(&denied, &of), "tool Bash denied: denied by rule");
    denied.extra.insert(
        "claude-code.summary".to_string(),
        "rm -rf build".to_string(),
    );
    assert_eq!(
        words_of(&denied, &of),
        "tool Bash denied: denied by rule\n  rm -rf build"
    );
    assert_eq!(super::tone_of(&denied, &of), Some(Tone::Fault));
}

/// An engine session end reads with its reason when it has one.
#[test]
fn engine_session_ended_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let ended = |reason: &str| {
        entry(Arm::EngineSessionEnd(v1::LogEngineSessionEnd {
            native_session: "n1".to_string(),
            reason: reason.to_string(),
        }))
    };
    assert_eq!(
        words_of(&ended("clear"), &of),
        "engine session ended (clear)"
    );
    assert_eq!(words_of(&ended(""), &of), "engine session ended");
    assert_eq!(super::tone_of(&ended("clear"), &of), Some(Tone::Quiet));
}

/// An elicitation reads as asked, with its prompt summary, or as answered with the action taken.
#[test]
fn elicitation_asked_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let mut asked = entry(Arm::Elicitation(v1::LogElicitation {
        mcp_server: "github".to_string(),
        state: v1::log_elicitation::State::Asked as i32,
        ..v1::LogElicitation::default()
    }));
    assert_eq!(words_of(&asked, &of), "elicitation by github asked");
    asked.extra.insert(
        "claude-code.summary".to_string(),
        "Pick a repository".to_string(),
    );
    assert_eq!(
        words_of(&asked, &of),
        "elicitation by github asked: Pick a repository"
    );
    let answered = entry(Arm::Elicitation(v1::LogElicitation {
        mcp_server: "github".to_string(),
        action: "accept".to_string(),
        state: v1::log_elicitation::State::Answered as i32,
        ..v1::LogElicitation::default()
    }));
    assert_eq!(words_of(&answered, &of), "elicitation by github: accept");
    assert_eq!(super::tone_of(&answered, &of), Some(Tone::Tool));
}

/// A prompt expansion reads with its command, kind and size.
#[test]
fn prompt_expanded_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let expanded = |kind: &str, name: &str| {
        entry(Arm::PromptExpanded(v1::LogPromptExpanded {
            expansion_type: kind.to_string(),
            command_name: name.to_string(),
            expansion_bytes: 2100,
            ..v1::LogPromptExpanded::default()
        }))
    };
    assert_eq!(
        words_of(&expanded("slash_command", "review"), &of),
        "expanded /review (slash_command), 2.1 KB"
    );
    assert_eq!(
        words_of(&expanded("mcp_prompt", "mcp__git__commit"), &of),
        "expanded mcp__git__commit (mcp_prompt), 2.1 KB"
    );
    assert_eq!(
        super::tone_of(&expanded("slash_command", "x"), &of),
        Some(Tone::Quiet)
    );
}

/// A loaded instructions file reads with its path relative to the project root, its type and why it loaded.
#[test]
fn instructions_loaded_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let loaded = entry(Arm::InstructionsLoaded(v1::LogInstructionsLoaded {
        file_path: "/p/docs/CLAUDE.md".to_string(),
        memory_type: "Project".to_string(),
        load_reason: "nested_traversal".to_string(),
        ..v1::LogInstructionsLoaded::default()
    }));
    let under = Of {
        project_root: "/p",
        engine: "claude-code",
    };
    assert_eq!(
        words_of(&loaded, &under),
        "instructions loaded: docs/CLAUDE.md (Project, nested_traversal)"
    );
    assert_eq!(super::tone_of(&loaded, &of), Some(Tone::Quiet));
}

/// A task entry reads as created or completed with its subject.
#[test]
fn task_created_reads_as_words() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let task = |state| {
        entry(Arm::Task(v1::LogTask {
            task_id: "t1".to_string(),
            subject: "Write the tests".to_string(),
            state: state as i32,
            ..v1::LogTask::default()
        }))
    };
    assert_eq!(
        words_of(&task(v1::log_task::State::Created), &of),
        "task created: Write the tests"
    );
    assert_eq!(
        words_of(&task(v1::log_task::State::Completed), &of),
        "task completed: Write the tests"
    );
    assert_eq!(
        super::tone_of(&task(v1::log_task::State::Created), &of),
        Some(Tone::Quiet)
    );
}

/// A slash command whose name already starts with a slash is not given a second one.
#[test]
fn a_slash_command_already_named_with_its_slash_gets_no_second_one() {
    let of = Of {
        project_root: "",
        engine: "claude-code",
    };
    let said = words_of(
        &entry(Arm::PromptExpanded(v1::LogPromptExpanded {
            expansion_type: "slash_command".to_string(),
            command_name: "/review".to_string(),
            expansion_bytes: 10,
            ..v1::LogPromptExpanded::default()
        })),
        &of,
    );
    assert_eq!(said, "expanded /review (slash_command), 10 B");
}

/// A path is shown whole when there is no project root or the path has nothing beneath it.
#[test]
fn a_path_is_shown_whole_when_there_is_no_root_or_nothing_under_it() {
    let loaded = |root: &'static str, path: &str| {
        words_of(
            &entry(Arm::InstructionsLoaded(v1::LogInstructionsLoaded {
                file_path: path.to_string(),
                memory_type: "Project".to_string(),
                load_reason: "session_start".to_string(),
                ..v1::LogInstructionsLoaded::default()
            })),
            &Of {
                project_root: root,
                engine: "claude-code",
            },
        )
    };
    assert_eq!(
        loaded("", "/p/docs/CLAUDE.md"),
        "instructions loaded: /p/docs/CLAUDE.md (Project, session_start)"
    );
    assert_eq!(
        loaded("/p", "/p/"),
        "instructions loaded: /p/ (Project, session_start)"
    );
}
