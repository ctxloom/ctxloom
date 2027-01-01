//! What a conversation file says of the messages given to claude: the lines are those of a real file (2.1.358, measured with
//! Haiku in a throwaway home), the content of every message left out.

use std::path::Path;

use engine_ports::{Holding, Looked};
use file_system::{Fs, Perms, Rooted};
use os::Mode;

use crate::held::{
    conversation_holds, go_on_variables, guidance_held, last_turn_open, system_prompt_of,
    transcript_file, MAX_LINE, RESUME_CUT_TURN, RETRY_WATCHDOG,
};

const HOME: &str = "/worker/home";
const FOLDER: &str = "/work/a.b";
const SESSION: &str = "5f2c4a3e-7d0b-4e0f-9f64-1c1d3e0a9b11";
const A: &str = "11111111-1111-4111-8111-111111111111";
const B: &str = "22222222-2222-4222-8222-222222222222";
const C: &str = "33333333-3333-4333-8333-333333333333";

fn user(id: &str) -> String {
    format!(
        r#"{{"parentUuid":null,"type":"user","uuid":"{id}","turnAttributionKey":"{id}","message":{{"role":"user","content":"x"}}}}"#
    )
}
fn merged(last: &str, others: &[&str]) -> String {
    let list: Vec<String> = others.iter().map(|o| format!("\"{o}\"")).collect();
    format!(
        r#"{{"type":"user","uuid":"{last}","mergedSendUuids":[{}],"message":{{"role":"user","content":"x"}}}}"#,
        list.join(",")
    )
}
fn queued(id: &str) -> String {
    format!(
        r#"{{"type":"attachment","uuid":"aaaaaaaa-0000-4000-8000-000000000001","attachment":{{"type":"queued_command","prompt":"x","source_uuid":"{id}","commandMode":"prompt"}}}}"#
    )
}
fn enqueue(text: &str) -> String {
    format!(r#"{{"type":"queue-operation","operation":"enqueue","content":"{text}"}}"#)
}
fn removed(id: &str) -> String {
    format!(
        r#"{{"type":"queue-operation","operation":"remove","content":"x","commandUuid":"{id}"}}"#
    )
}
fn said(stop: &str, content: &str) -> String {
    format!(
        r#"{{"type":"assistant","message":{{"role":"assistant","stop_reason":{stop},"content":{content}}}}}"#
    )
}
fn assistant(stop: &str) -> String {
    format!(
        r#"{{"type":"assistant","uuid":"bbbbbbbb-0000-4000-8000-000000000002","message":{{"role":"assistant","stop_reason":{stop}}}}}"#
    )
}
const END: &str = r#""end_turn""#;
const TOOL: &str = r#""tool_use""#;
fn noise() -> String {
    r#"{"type":"attachment","attachment":{"type":"total_tokens_reminder","text":"t"}}"#.to_owned()
}

fn rig(lines: &[String], torn: Option<&str>) -> (Rooted, Vec<String>) {
    let fs = Rooted::temp().unwrap();
    let path = transcript_file(Path::new(HOME), FOLDER, SESSION).unwrap();
    fs.create_dir_all(path.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    let mut text = lines.join("\n");
    text.push('\n');
    if let Some(torn) = torn {
        text.push_str(torn);
    }
    fs.write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o600)))
        .unwrap();
    (fs, vec![A.into(), B.into(), C.into()])
}

fn look(lines: &[String], torn: Option<&str>) -> Looked {
    let (fs, ids) = rig(lines, torn);
    conversation_holds(&fs, Path::new(HOME), FOLDER, SESSION, &ids, &[], &tags_in)
}

/// The reader of tags that the runner hands in: the ids of `<message id="...">` in a text.
fn tags_in(text: &str) -> Vec<String> {
    text.split("<message id=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next().map(str::to_owned))
        .collect()
}

/// A hook's text in the record, as claude writes it (2.1.358, measured: the line appears before the model is asked, for a
/// `UserPromptSubmit` hook, and right after the tool's result for a `PostToolUse` one).
fn hook_text(tag: &str) -> String {
    format!(
        r#"{{"type":"attachment","uuid":"cccccccc-0000-4000-8000-000000000003","attachment":{{"type":"hook_additional_context","content":["<message id=\"{tag}\">x</message>"],"hookEvent":"UserPromptSubmit"}}}}"#
    )
}
/// The same for a hook in the middle of a turn: the hook's own output, as text, with the quotes escaped inside it.
fn hook_stdout(tag: &str) -> String {
    format!(
        r#"{{"type":"attachment","attachment":{{"type":"hook_success","hookEvent":"PostToolUse","stdout":"{{\"hookSpecificOutput\":{{\"additionalContext\":\"<message id=\\\"{tag}\\\">x</message>\"}}}}"}}}}"#
    )
}

/// The file of a session is in the folder that claude names for the working directory, and a session id cannot lead out of it.
#[test]
fn the_file_is_the_sessions_in_the_folder_claude_names_for_the_working_directory() {
    let path = transcript_file(Path::new(HOME), "/work/a.b", SESSION).unwrap();
    assert_eq!(
        path,
        Path::new(HOME)
            .join("projects/-work-a-b")
            .join(format!("{SESSION}.jsonl"))
    );
    // A session id that is not one name cannot lead out of the folder.
    for odd in ["../x", "a/b", "", "a b"] {
        assert!(
            transcript_file(Path::new(HOME), FOLDER, odd).is_none(),
            "{odd}"
        );
    }
}

/// A message is held when a user line carries its id, and not when it was never written.
#[test]
fn a_message_is_held_exactly_when_a_user_line_carries_its_id() {
    let looked = look(&[user(A), assistant(END), noise(), user(B)], None);
    assert_eq!(
        looked.holding,
        [Holding::Holds, Holding::Holds, Holding::Lacks],
        "A and B were taken, C was not written"
    );
}

/// A message that a hook gave is held when the record has its tag, at the start of a turn and in the middle of one; a tag that is
/// not the message's holds nothing.
#[test]
fn a_message_that_a_hook_gave_is_held_when_the_record_has_its_tag() {
    let (fs, _) = rig(
        &[hook_text("m1"), assistant(END), hook_stdout("m2"), user(A)],
        None,
    );
    let ids = vec!["u1".to_owned(), "u2".to_owned(), "u3".to_owned()];
    let tags = vec!["m1".to_owned(), "m2".to_owned(), "m3".to_owned()];
    let looked = conversation_holds(&fs, Path::new(HOME), FOLDER, SESSION, &ids, &tags, &tags_in);
    assert_eq!(
        looked.holding,
        [Holding::Holds, Holding::Holds, Holding::Lacks]
    );
}

/// A message that a terminal was posted on its messaging socket has no id of its own in the record: its tag is in the text of the
/// user line (or of the queued command, when it joined a turn). [inferred] The real shape of such a line is not measured.
#[test]
fn a_message_posted_to_a_terminal_is_held_when_the_tag_is_in_a_user_line_or_a_queued_prompt() {
    let said = |tag: &str| {
        format!(
            r#"{{"type":"user","message":{{"role":"user","content":"<message id=\"{tag}\" from=\"you\">x</message>"}}}}"#
        )
    };
    let queued_tag = |tag: &str| {
        format!(
            r#"{{"type":"attachment","attachment":{{"type":"queued_command","prompt":"<message id=\"{tag}\">x</message>","commandMode":"prompt"}}}}"#
        )
    };
    let (fs, _) = rig(&[said("m1"), assistant(END), queued_tag("m2")], None);
    let ids = vec!["u1".to_owned(), "u2".to_owned(), "u3".to_owned()];
    let tags = vec!["m1".to_owned(), "m2".to_owned(), "m3".to_owned()];
    let looked = conversation_holds(&fs, Path::new(HOME), FOLDER, SESSION, &ids, &tags, &tags_in);
    assert_eq!(
        looked.holding,
        [Holding::Holds, Holding::Holds, Holding::Lacks]
    );
}

/// A line that merges several sends holds every message it names.
#[test]
fn a_merged_line_holds_every_message_it_names() {
    let looked = look(&[merged(C, &[A, B]), assistant(END)], None);
    assert_eq!(looked.holding, [Holding::Holds; 3]);
}

/// A message sent into a running turn is held once claude took it, not while it waited or when only a removal names it.
#[test]
fn a_message_that_joined_a_turn_is_held_when_claude_took_it_and_not_when_it_only_waited() {
    // Sent into a running tool: claude lists it in its queue at once (no id on that line), and takes it a turn later.
    let waiting = look(&[user(A), assistant(TOOL), enqueue("later")], None);
    assert_eq!(
        waiting.holding,
        [Holding::Holds, Holding::Lacks, Holding::Lacks]
    );
    let taken = look(
        &[
            user(A),
            assistant(TOOL),
            enqueue("later"),
            queued(B),
            removed(B),
        ],
        None,
    );
    assert_eq!(
        taken.holding,
        [Holding::Holds, Holding::Holds, Holding::Lacks]
    );
    // A removal alone is no proof that the message was taken: it may have been dropped.
    let dropped = look(&[user(A), removed(B)], None);
    assert_eq!(
        dropped.holding,
        [Holding::Holds, Holding::Lacks, Holding::Lacks]
    );
}

/// A last line that a kill tore is passed over; a whole last line without its newline is a line.
#[test]
fn a_torn_last_line_is_passed_over() {
    let torn = &user(B)[..60];
    let looked = look(&[user(A)], Some(torn));
    assert_eq!(
        looked.holding,
        [Holding::Holds, Holding::Lacks, Holding::Lacks]
    );
    // A last line that is whole but has no newline is a line.
    let whole = user(B);
    let looked = look(&[user(A)], Some(&whole));
    assert_eq!(
        looked.holding,
        [Holding::Holds, Holding::Holds, Holding::Lacks]
    );
}

/// A line that is no JSON is passed over wherever it is.
#[test]
fn a_line_that_is_no_json_is_passed_over_wherever_it_is() {
    let looked = look(
        &[user(A), "{\"type\":\"user\",\"uu".to_owned(), user(B)],
        None,
    );
    assert_eq!(
        looked.holding,
        [Holding::Holds, Holding::Holds, Holding::Lacks]
    );
}

/// A missing file, one that is a folder, and a session id that is no name all hold nothing.
#[test]
fn no_file_and_an_unreadable_one_cannot_say() {
    let fs = Rooted::temp().unwrap();
    let ids = vec![A.to_owned()];
    let looked = conversation_holds(&fs, Path::new(HOME), FOLDER, SESSION, &ids, &[], &tags_in);
    assert_eq!(looked.holding, [Holding::Lacks]);
    // A folder where the file should be is not a file that can be read.
    let path = transcript_file(Path::new(HOME), FOLDER, SESSION).unwrap();
    fs.create_dir_all(&path, Mode::from_bits(0o755)).unwrap();
    let looked = conversation_holds(&fs, Path::new(HOME), FOLDER, SESSION, &ids, &[], &tags_in);
    assert_eq!(looked.holding, [Holding::Lacks]);
    let looked = conversation_holds(&fs, Path::new(HOME), FOLDER, "../x", &ids, &[], &tags_in);
    assert_eq!(looked.holding, [Holding::Lacks]);
}

/// A line longer than the bound cannot be read, and nothing is held.
#[test]
fn a_line_longer_than_the_bound_cannot_be_read_and_the_memory_stays_bounded() {
    let big = format!(
        r#"{{"type":"user","uuid":"{A}","message":{{"content":"{}"}}}}"#,
        "x".repeat(MAX_LINE + 10)
    );
    let looked = look(&[user(B), big], None);
    assert_eq!(looked.holding, [Holding::Lacks; 3]);
}

/// A turn is over when the last word is an end of turn that comes after the held messages.
#[test]
fn a_turn_is_over_when_the_last_word_is_an_end_of_turn_after_the_held_messages() {
    let over = look(
        &[user(A), assistant(TOOL), noise(), assistant(END), noise()],
        None,
    );
    assert!(over.turn_over);
    let cut = look(&[user(A), assistant(TOOL), noise()], None);
    assert!(!cut.turn_over, "a tool was called and nothing came back");
    let cut_in_text = look(&[user(A), assistant("null")], None);
    assert!(!cut_in_text.turn_over);
    // The end of an earlier turn is no end of the turn that took a later message.
    let taken_after = look(&[user(A), assistant(END), queued(B)], None);
    assert!(!taken_after.turn_over);
    let taken_before = look(&[user(A), queued(B), assistant(END)], None);
    assert!(taken_before.turn_over);
}

/// A launch to go on with a cut turn sets one variable; otherwise it takes that variable out.
#[test]
fn what_is_launched_to_go_on_with_a_cut_turn_is_one_variable_and_never_after_a_cut_on_purpose() {
    let on = go_on_variables(true);
    assert_eq!(on.set, [(RESUME_CUT_TURN.to_owned(), "1".to_owned())]);
    assert!(on.unset.is_empty());
    // Waiting out a usage limit is for an agent that nobody watches, and is not taken from one that sets it itself.
    assert_eq!(on.defaults, [(RETRY_WATCHDOG.to_owned(), "1".to_owned())]);
    let off = go_on_variables(false);
    assert!(off.set.is_empty());
    assert_eq!(
        off.unset,
        [RESUME_CUT_TURN.to_owned()],
        "taken away if the environment had it"
    );
    assert_eq!(off.defaults, on.defaults);
}

/// What the turn that is over answered is the text of the assistant line that ended it: the text blocks of its content, or the
/// content itself when it is a string; a turn that is not over has none, and nor has one that said nothing in text.
#[test]
fn the_answer_of_a_turn_that_is_over_is_the_text_of_the_line_that_ended_it() {
    let blocks = said(
        END,
        r#"[{"type":"text","text":"PELICAN"},{"type":"text","text":"and heron"}]"#,
    );
    assert_eq!(
        look(
            &[
                user(A),
                said(TOOL, r#"[{"type":"text","text":"working"}]"#),
                blocks
            ],
            None
        )
        .answer,
        Some("PELICAN\nand heron".to_owned())
    );
    assert_eq!(
        look(&[user(A), said(END, r#""plain""#)], None).answer,
        Some("plain".to_owned())
    );
    assert_eq!(
        look(&[user(A), said(TOOL, r#""x""#)], None).answer,
        None,
        "not over"
    );
    assert_eq!(
        look(&[user(A), assistant(END)], None).answer,
        None,
        "it said nothing"
    );
    // What it said before a message that was taken after it is not the answer to that one.
    assert_eq!(
        look(&[user(A), said(END, r#""old""#), queued(B)], None).answer,
        None
    );
}

/// An answer longer than the bound is cut at a character.
#[test]
fn an_answer_longer_than_the_bound_is_cut_at_a_character() {
    let long = "\u{e9}".repeat(crate::held::MAX_ANSWER);
    let looked = look(&[user(A), said(END, &format!("\"{long}\""))], None);
    let answer = looked.answer.expect("an answer");
    assert!(answer.len() <= crate::held::MAX_ANSWER);
    assert!(answer.starts_with('\u{e9}'));
}

/// Measured (2.1.358): the system prompt, with the text of `--append-system-prompt-file`, stands in the conversation's file as the
/// attachment `prompt_snapshot`; a compaction writes a new one after its boundary, and a resume with a changed file does not change it.
#[test]
fn the_system_prompt_of_a_conversation_is_the_last_snapshot_in_its_file() {
    let snapshot = |text: &str| {
        format!(
            r#"{{"type":"attachment","attachment":{{"type":"prompt_snapshot","systemPrompt":["You are an agent.","{text}"]}}}}"#
        )
    };
    let (fs, _) = rig(
        &[snapshot("rule one"), user(A), snapshot("rule one, again")],
        None,
    );
    assert_eq!(
        system_prompt_of(&fs, Path::new(HOME), FOLDER, SESSION).as_deref(),
        Some("You are an agent.\nrule one, again")
    );
    let (fs, _) = rig(&[user(A)], None);
    assert_eq!(
        system_prompt_of(&fs, Path::new(HOME), FOLDER, SESSION),
        None
    );
    assert_eq!(system_prompt_of(&fs, Path::new(HOME), FOLDER, "../x"), None);
}

fn tail_open(lines: &[String], torn: Option<&str>) -> bool {
    let (fs, _) = rig(lines, torn);
    last_turn_open(&fs, Path::new(HOME), FOLDER, SESSION)
}

fn bookkeeping() -> String {
    r#"{"type":"data-flow-records","records":[]}"#.to_owned()
}
fn stop_summary() -> String {
    r#"{"type":"system","subtype":"stop_hook_summary","hookCount":1}"#.to_owned()
}
fn tool_result() -> String {
    r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"LARCH","is_error":false}]}}"#.to_owned()
}
fn interrupted_by_her() -> String {
    r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#.to_owned()
}

/// A turn is open until the conversation's own last line ends it: the lines of the recorded runs (2.1.358) killed after the answer, in
/// a tool call, after a tool's result.
#[test]
fn the_last_turn_is_over_when_the_last_thing_said_ended_it_and_open_otherwise() {
    let over = [
        user(A),
        said(END, r#"[{"type":"text","text":"x"}]"#),
        bookkeeping(),
        stop_summary(),
    ];
    assert!(!tail_open(&over, None), "answered");
    let in_tool = [
        user(A),
        said(TOOL, r#"[{"type":"tool_use"}]"#),
        bookkeeping(),
    ];
    assert!(tail_open(&in_tool, None), "killed in a tool call");
    let after_result = [
        user(A),
        said(TOOL, r#"[{"type":"tool_use"}]"#),
        tool_result(),
    ];
    assert!(
        tail_open(&after_result, None),
        "killed after a tool's result"
    );
    assert!(
        tail_open(&[user(A)], None),
        "killed before the first answer"
    );
}

#[test]
fn a_turn_that_she_stopped_is_over_and_nothing_to_go_on_with_is_not_open() {
    let stopped = [
        user(A),
        said(TOOL, r#"[{"type":"tool_use"}]"#),
        interrupted_by_her(),
    ];
    assert!(!tail_open(&stopped, None));
    assert!(!tail_open(&[], None), "an empty conversation");
    assert!(!tail_open(&[bookkeeping()], None), "bookkeeping only");
}

#[test]
fn a_line_that_a_kill_tore_and_a_file_that_is_not_there_do_not_open_a_turn() {
    let over = [user(A), said(END, "[]")];
    assert!(!tail_open(&over, Some(r#"{"type":"user","mess"#)));
    let fs = Rooted::temp().unwrap();
    assert!(!last_turn_open(&fs, Path::new(HOME), FOLDER, SESSION));
}

fn snapshot(text: &str) -> String {
    format!(
        r#"{{"type":"attachment","attachment":{{"type":"prompt_snapshot","systemPrompt":["You are an agent.","{text}"]}}}}"#
    )
}
fn gave(text: &str) -> String {
    format!(
        r#"{{"type":"attachment","attachment":{{"type":"hook_additional_context","content":["{text}"],"hookEvent":"UserPromptSubmit"}}}}"#
    )
}
fn compacted() -> String {
    r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"manual"}}"#
        .to_owned()
}

/// Measured (2.1.358): what a hook gave stands as the attachment `hook_additional_context` before the model is asked; a compaction takes
/// it (it stands before the boundary, and nowhere after), and writes a new `prompt_snapshot` with the same text; a resume keeps what it
/// began with. So what the conversation holds of the guidance is the last snapshot and the hooks' texts after the last boundary.
#[test]
fn the_guidance_that_a_conversation_holds_is_its_last_snapshot_and_what_hooks_gave_after_its_last_compaction(
) {
    let (fs, _) = rig(
        &[
            snapshot("rule one"),
            gave("first"),
            user(A),
            compacted(),
            snapshot("rule one"),
            gave("second"),
            noise(),
            gave("third"),
        ],
        None,
    );
    let held = guidance_held(&fs, Path::new(HOME), FOLDER, SESSION).expect("it can be read");
    assert_eq!(held.prompt, "You are an agent.\nrule one");
    assert_eq!(held.hooks, ["second", "third"]);
}

#[test]
fn a_hooks_text_in_the_middle_of_a_turn_is_read_from_its_own_output() {
    let output = r#"{\"hookSpecificOutput\":{\"hookEventName\":\"PostToolUse\",\"additionalContext\":\"mid\"}}"#;
    let line = format!(
        r#"{{"type":"attachment","attachment":{{"type":"hook_success","hookName":"PostToolUse","stdout":"{output}"}}}}"#
    );
    let (fs, _) = rig(&[snapshot("rule"), line], None);
    let held = guidance_held(&fs, Path::new(HOME), FOLDER, SESSION).expect("it can be read");
    assert_eq!(held.hooks, ["mid"]);
}

#[test]
fn a_conversation_with_no_snapshot_or_that_cannot_be_read_holds_nothing_that_is_known() {
    let (fs, _) = rig(&[user(A), gave("x")], None);
    assert_eq!(guidance_held(&fs, Path::new(HOME), FOLDER, SESSION), None);
    assert_eq!(guidance_held(&fs, Path::new(HOME), FOLDER, "../x"), None);
}
