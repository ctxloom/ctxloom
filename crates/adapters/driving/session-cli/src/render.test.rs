//! The daemon's answers as the text renderers print them.

use daemon_proto::v1;

use super::{removal_text, worktrees_text};

/// A removal's file table names each file as machine-written or authored, so a person sees which of their own files go.
#[test]
fn a_removal_says_each_files_class() {
    let file = |rel: &str, class: v1::removal_file::Class| v1::RemovalFile {
        path: format!("/h/{rel}"),
        rel: rel.to_string(),
        class: class as i32,
        bytes: 1,
    };
    let mut out = Vec::new();
    removal_text(
        &v1::DeleteSessionResponse {
            harp: "amber-swift-owl".to_string(),
            files: vec![
                file("native/history.jsonl", v1::removal_file::Class::Machine),
                file("notes.md", v1::removal_file::Class::Authored),
            ],
            ..v1::DeleteSessionResponse::default()
        },
        &mut out,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    let classes: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .filter(|word| ["machine", "authored"].contains(word))
        .collect();
    assert_eq!(classes, ["machine", "authored"], "{text}");
}

/// A worktree listing removes nothing and counts the spared and skipped rows from their verdicts.
#[test]
fn a_worktree_listing_counts_what_a_reap_would_leave() {
    let row = |verdict: &str| v1::ScratchWorktree {
        harp: "amber-swift-owl".to_string(),
        worktree: "ctxloom-wt-x".to_string(),
        path: "/h/wt".to_string(),
        owner_state: "dead".to_string(),
        verdict: verdict.to_string(),
        reason: String::new(),
    };
    let mut out = Vec::new();
    worktrees_text(
        &[
            row("reapable"),
            row("spared"),
            row("spared"),
            row("skipped"),
        ],
        &mut out,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.ends_with(
            "4 worktree(s) reviewed; 2 spared, 1 skipped (read-only - nothing was removed)\n"
        ),
        "{text}"
    );
}

fn entry(arm: v1::log_entry::Entry) -> v1::LogEntry {
    v1::LogEntry {
        entry: Some(arm),
        ..v1::LogEntry::default()
    }
}

fn prompt(prompt_id: &str, text: &str) -> v1::LogEntry {
    entry(v1::log_entry::Entry::Prompt(v1::LogPrompt {
        prompt_id: prompt_id.to_string(),
        text: text.to_string(),
    }))
}

fn words(prompt_id: &str, message: &str, index: u32, text: &str) -> v1::LogEntry {
    entry(v1::log_entry::Entry::Words(v1::LogWords {
        prompt_id: prompt_id.to_string(),
        message_id: message.to_string(),
        index,
        text: text.to_string(),
        ..v1::LogWords::default()
    }))
}

fn gap(dropped: &str, why: &str, seconds: i64) -> v1::LogEntry {
    entry(v1::log_entry::Entry::Gap(v1::LogGap {
        dropped: dropped.to_string(),
        why: why.to_string(),
        dropped_at: Some(daemon_proto::google::protobuf::Timestamp { seconds, nanos: 0 }),
    }))
}

fn read(entries: &[v1::LogEntry]) -> String {
    let mut out = Vec::new();
    super::conversation_text(entries, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

/// A transcript reads as a conversation: each prompt, then its assistant message joined from its pieces even when they arrive late, with tool calls and turn ends left out.
#[test]
fn a_conversation_reads_prompts_and_joined_messages_under_their_prompts() {
    let turn_end = entry(v1::log_entry::Entry::TurnEnd(v1::LogTurnEnd {
        prompt_id: "p1".to_string(),
    }));
    assert_eq!(
        read(&[
            prompt("p1", "Hi"),
            turn_end,
            prompt("p2", "Again"),
            words("p1", "m1", 1, "there"),
            words("p1", "m1", 0, "Hello "),
        ]),
        "user: Hi\nassistant: Hello there\nuser: Again\n"
    );
}

/// A gap in a transcript reads as a line of its own, in its place, saying that a fact is missing, which, when it was dropped and why.
#[test]
fn a_gap_reads_as_a_line_of_its_own_in_its_place() {
    assert_eq!(
        read(&[
            prompt("p1", "Hi"),
            gap("hook:turn-end:s:p1", "bound", 1_700_000_050),
            gap("hook:text:s:m1:0", "disk", 1_700_000_051),
            prompt("p2", "Again"),
        ]),
        "user: Hi\n\
         gap: 1 fact not recorded (hook:turn-end:s:p1, dropped at 2023-11-14T22:14:10Z: the session's hold was at its bound)\n\
         gap: 1 fact not recorded (hook:text:s:m1:0, dropped at 2023-11-14T22:14:11Z: the disk refused it)\n\
         user: Again\n"
    );
}

/// A gap whose reason this ctxloom does not know says the reason as the daemon gave it.
#[test]
fn a_gap_of_an_unknown_why_says_the_word() {
    assert_eq!(
        read(&[gap("x", "quota", 1_700_000_050)]),
        "gap: 1 fact not recorded (x, dropped at 2023-11-14T22:14:10Z: quota)\n"
    );
}
