//! What a conversation file of claude says of the messages given to it, and what a launch says so that claude goes on with a
//! turn that was cut.
//!
//! Claude keeps each conversation in `<config dir>/projects/<working directory, every character that is not an ASCII letter,
//! digit or `-` made a `-`>/<session id>.jsonl`, a line of JSON for each thing it did. The place and the lines are claude's own
//! and not documented; they are measured (2.1.358, `-p` with stream-json both ways, killed at different moments, then resumed):
//! a message that was given with an id is **held** when a line of `"type":"user"` carries the id as `uuid`, or names it in
//! `mergedSendUuids` (sends that claude joined into one line), or when a `queued_command` attachment has it as `source_uuid`
//! (a message sent into a running turn and taken from claude's queue). The resumed claude knows exactly those. A message that
//! is only in claude's queue (a `queue-operation` line, which names no id) or only removed from it is not held.
//!
//! A message that a hook gave (a person's worker is fed so) is **held** when an `attachment` line has its tag, `<message id="...">`,
//! in any text of it: `hook_additional_context` for a `UserPromptSubmit` hook, `hook_success` (the hook's own output) for one in the
//! middle of a turn. Measured, 2.1.358, Haiku: the line is written before the model is asked (start of a turn) and right after the
//! tool's result (middle of one); a program killed before that has none, and its resumed agent does not know the text, and one
//! killed after has it, and the resumed agent knows it (`.plan/lid/evidence/once/`). A message that a person's terminal took on its
//! messaging socket has no id of its own: its tag is in the text of the user line (or of the queued prompt). `[inferred]` That shape is
//! not measured (a print-mode claude has no such socket); a tag that is not found is "not held", which is deliver.
//!
//! Reading is bounded: a line is never held whole when it is longer than [`MAX_LINE`] (then the file cannot be read, and the
//! answer is that nothing is held), and the last line of a file that a kill tore is passed over.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use engine_ports::{Holding, LaunchVariables, Looked};
use file_system::{Fs, Open};
use surface_ports::Json;

use crate::relocate::{transcripts_folder, TRANSCRIPTS_DIR};

/// With this set to 1 a resumed claude finishes the turn that was cut, without a prompt; without it, it waits for one.
pub const RESUME_CUT_TURN: &str = "CLAUDE_CODE_RESUME_INTERRUPTED_TURN";
/// With this set to 1 a claude that reaches a usage limit waits for it to lift and goes on by itself.
pub const RETRY_WATCHDOG: &str = "CLAUDE_CODE_RETRY_WATCHDOG";

/// The longest line that is read, in bytes. A line that holds a whole file is longer than most; one that is longer than this
/// makes the answer that nothing is held, which is what the caller is told when claude's file is not to be read.
pub const MAX_LINE: usize = 16 * 1024 * 1024;

/// The most of an answer that is kept, in bytes; what is longer is cut at a character.
pub const MAX_ANSWER: usize = 256 * 1024;

/// Where claude keeps the conversation `session` of the working directory `directory`, under its configuration folder `home`.
/// None for a session id that is not a plain name: it cannot lead out of the folder.
pub fn transcript_file(home: &Path, directory: &str, session: &str) -> Option<PathBuf> {
    let plain = !session.is_empty()
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| {
        home.join(TRANSCRIPTS_DIR)
            .join(transcripts_folder(directory))
            .join(format!("{session}.jsonl"))
    })
}

/// Which of the messages the conversation `session` holds, read through `fs`: `ids[i]` is the id that message i was given by as a
/// user's line, `tags[i]` (none, or as many as `ids`) the id of its tag when a hook gave it, and `tags_in` the reader of the tags in a
/// text.
pub fn conversation_holds(
    fs: &dyn Fs,
    home: &Path,
    directory: &str,
    session: &str,
    ids: &[String],
    tags: &[String],
    tags_in: &dyn Fn(&str) -> Vec<String>,
) -> Looked {
    let Some(path) = transcript_file(home, directory, session) else {
        return Looked::lacking(ids.len());
    };
    let Ok(file) = fs.open(&path, Open::Read) else {
        return Looked::lacking(ids.len());
    };
    read(BufReader::new(file), ids, tags, tags_in).unwrap_or_else(|| Looked::lacking(ids.len()))
}

/// Whether the last turn of the conversation `session` is open: the program was cut in it, and a resumed program that is told to go on
/// finishes it. The last thing that the conversation itself said (a user's line or the assistant's, the rest being the program's
/// bookkeeping) decides: an answer that ended the turn, or the person's own stop, make it over; a tool call, a tool's result or a
/// prompt left without an answer, open. A conversation that is not there, or empty, or whose line is too long, is not open: there is
/// nothing to go on with, and a program told to go on with nothing waits for a turn that never comes.
pub fn last_turn_open(fs: &dyn Fs, home: &Path, directory: &str, session: &str) -> bool {
    let Some(path) = transcript_file(home, directory, session) else {
        return false;
    };
    let Ok(file) = fs.open(&path, Open::Read) else {
        return false;
    };
    let mut open = false;
    let read = each_line(BufReader::new(file), |_, line| {
        let message = line.get("message");
        match line.get("type").and_then(Json::as_str) {
            Some("user") => open = !stopped_by_her(message),
            Some("assistant") => {
                // A tool call, or none said: the turn goes on. Any other reason (the answer, a stop sequence, a limit) ends it.
                open = matches!(
                    message.and_then(|m| m.get("stop_reason")),
                    None | Some(Json::Null)
                ) || message
                    .and_then(|m| m.get("stop_reason"))
                    .and_then(Json::as_str)
                    == Some("tool_use");
            }
            _ => {}
        }
    });
    read.is_some() && open
}

/// Whether a user's line is the program's note that the person stopped the turn (`[Request interrupted by user...`). `[inferred]`:
/// measured as the last line of a run that was stopped with Esc; whether claude goes on from it by itself was not.
fn stopped_by_her(message: Option<&Json>) -> bool {
    let mut texts = Vec::new();
    strings_of(message, &mut texts);
    texts
        .iter()
        .any(|text| text.starts_with("[Request interrupted by user"))
}

/// The system prompt that the conversation `session` carries, as the program wrote it into the conversation's own file: the last
/// `prompt_snapshot` of the file, its parts joined by a line. None when the file cannot be read or holds none.
///
/// Measured, Claude Code 2.1.358: a conversation that is resumed with a CHANGED `--append-system-prompt-file` has the text of the
/// file as it was when the conversation began, not the new one; the file's text stands in these snapshots (and a compaction writes
/// a new one after its boundary with the same text).
pub fn system_prompt_of(
    fs: &dyn Fs,
    home: &Path,
    directory: &str,
    session: &str,
) -> Option<String> {
    let path = transcript_file(home, directory, session)?;
    let text = fs.read_to_string(&path).ok()?;
    let line = text
        .lines()
        .rev()
        .find(|l| l.contains("\"prompt_snapshot\""))?;
    let doc = Json::parse(line).ok()?;
    let parts = doc.get("attachment")?.get("systemPrompt")?.as_array()?;
    Some(
        parts
            .iter()
            .filter_map(Json::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// What the conversation `session` holds of the guidance: the system prompt that its last `prompt_snapshot` says, and the texts that hooks
/// gave into it after its last compaction. None when the file cannot be read or has no snapshot.
pub fn guidance_held(
    fs: &dyn Fs,
    home: &Path,
    directory: &str,
    session: &str,
) -> Option<engine_ports::HeldGuidance> {
    let path = transcript_file(home, directory, session)?;
    let file = fs.open(&path, Open::Read).ok()?;
    let mut prompt: Option<String> = None;
    let mut hooks: Vec<String> = Vec::new();
    each_line(BufReader::new(file), |_, line| {
        match line.get("type").and_then(Json::as_str) {
            // A compaction takes what hooks gave; what stands before its boundary is no longer in the conversation.
            Some("system")
                if line.get("subtype").and_then(Json::as_str) == Some("compact_boundary") =>
            {
                hooks.clear();
            }
            Some("attachment") => {
                let Some(attachment) = line.get("attachment") else {
                    return;
                };
                match attachment.get("type").and_then(Json::as_str) {
                    Some("prompt_snapshot") => {
                        prompt =
                            attachment
                                .get("systemPrompt")
                                .and_then(Json::as_array)
                                .map(|parts| {
                                    parts
                                        .iter()
                                        .filter_map(Json::as_str)
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                });
                    }
                    Some("hook_additional_context") => {
                        hooks.extend(
                            attachment
                                .get("content")
                                .and_then(Json::as_array)
                                .into_iter()
                                .flatten()
                                .filter_map(Json::as_str)
                                .map(str::to_owned),
                        );
                    }
                    // A hook in the middle of a turn: the program writes the hook's own output, in which the text is the
                    // `additionalContext`. `[inferred]` Its shape is not measured; the stand-in writes the other line for both.
                    Some("hook_success") => {
                        let mut texts = Vec::new();
                        strings_of(Some(attachment), &mut texts);
                        hooks.extend(texts.into_iter().filter_map(added_context));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    })?;
    Some(engine_ports::HeldGuidance {
        prompt: prompt?,
        hooks,
        servers: Vec::new(),
    })
}

/// The servers that the last start of the program in `home` was given, by name: the entries of the MCP config that the start wrote, less
/// ctxloom's own. None where the file is not there or cannot be read.
pub fn servers_of_home(fs: &dyn Fs, home: &Path) -> Vec<String> {
    let Ok(text) = fs.read_to_string(&home.join(crate::MCP_CONFIG_FILE)) else {
        return Vec::new();
    };
    let Some(Json::Object(servers)) = Json::parse(&text)
        .ok()
        .and_then(|doc| doc.get("mcpServers").cloned())
    else {
        return Vec::new();
    };
    servers
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name != surface_ports::CTXLOOM_SERVER)
        .collect()
}

/// The text that a hook's own output (JSON) gives the conversation, if it is such an output.
fn added_context(output: &str) -> Option<String> {
    let doc = Json::parse(output).ok()?;
    let text = doc
        .get("hookSpecificOutput")?
        .get("additionalContext")?
        .as_str()?;
    Some(text.to_owned())
}

/// What the lines said so far.
struct Seen<'a> {
    ids: &'a [String],
    tags: &'a [String],
    tags_in: &'a dyn Fn(&str) -> Vec<String>,
    held: Vec<bool>,
    /// The number of the last line that held one of the ids.
    last_held: Option<u64>,
    /// The number and kind of the last line of the conversation itself (a user's or the assistant's), the rest being claude's
    /// bookkeeping.
    last_spoken: Option<(u64, bool)>,
    /// The words of the last assistant line, when it ended a turn.
    last_words: Option<String>,
}

impl Seen<'_> {
    fn line(&mut self, number: u64, line: &Json) {
        let named = |name: &str| line.get(name);
        let kind = named("type").and_then(Json::as_str);
        // The positions of the messages that this line holds.
        let mut hits: Vec<usize> = Vec::new();
        let (ids, tags) = (self.ids, self.tags);
        let mut take = |id: &str, tag: bool| {
            let names = if tag { tags } else { ids };
            hits.extend(names.iter().position(|n| n == id));
        };
        match kind {
            Some("user") => {
                if let Some(id) = named("uuid").and_then(Json::as_str) {
                    take(id, false);
                }
                for id in named("mergedSendUuids")
                    .and_then(Json::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Json::as_str)
                {
                    take(id, false);
                }
            }
            Some("attachment") => {
                let attachment = named("attachment");
                if attachment
                    .and_then(|a| a.get("type"))
                    .and_then(Json::as_str)
                    == Some("queued_command")
                {
                    if let Some(id) = attachment
                        .and_then(|a| a.get("source_uuid"))
                        .and_then(Json::as_str)
                    {
                        take(id, false);
                    }
                }
            }
            _ => {}
        }
        // The tag of a message that was given by text: in a hook's text, in the user line that a terminal's socket took, or in a queued prompt.
        let carrier = match kind {
            Some("user") => named("message"),
            Some("attachment") => named("attachment"),
            _ => None,
        };
        if !self.tags.is_empty() && carrier.is_some() {
            let mut texts = Vec::new();
            strings_of(carrier, &mut texts);
            for text in texts {
                // A hook's own output is text inside text: its quotes are escaped once more.
                for id in (self.tags_in)(text)
                    .into_iter()
                    .chain((self.tags_in)(&text.replace("\\\"", "\"")))
                {
                    take(&id, true);
                }
            }
        }
        let taken = !hits.is_empty();
        for at in hits {
            self.held[at] = true;
        }
        if taken {
            self.last_held = Some(number);
        }
        match kind {
            Some("user") => {
                self.last_spoken = Some((number, false));
                self.last_words = None;
            }
            Some("assistant") => {
                let ends = named("message")
                    .and_then(|m| m.get("stop_reason"))
                    .and_then(Json::as_str)
                    == Some("end_turn");
                self.last_spoken = Some((number, ends));
                self.last_words = ends.then(|| words_of(named("message"))).flatten();
            }
            _ => {}
        }
    }

    fn looked(self) -> Looked {
        let turn_over = match (self.last_spoken, self.last_held) {
            (Some((spoke, true)), Some(held)) => spoke > held,
            _ => false,
        };
        let answer = if turn_over { self.last_words } else { None };
        Looked {
            answer,
            holding: self
                .held
                .iter()
                .map(|held| {
                    if *held {
                        Holding::Holds
                    } else {
                        Holding::Lacks
                    }
                })
                .collect(),
            turn_over,
        }
    }
}

/// The lines of `source` one at a time, as JSON with their numbers, none held longer than [`MAX_LINE`]; a line that is not JSON (a kill
/// tore it, or claude wrote something else) is passed over. None: a line was longer, or the file could not be read.
fn each_line(mut source: impl BufRead, mut each: impl FnMut(u64, &Json)) -> Option<()> {
    let mut line = Vec::new();
    let mut number = 0u64;
    loop {
        line.clear();
        let bound = u64::try_from(MAX_LINE)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        let read = (&mut source)
            .take(bound)
            .read_until(b'\n', &mut line)
            .ok()?;
        if read == 0 {
            return Some(());
        }
        let ended = line.last() == Some(&b'\n');
        if !ended && line.len() > MAX_LINE {
            return None;
        }
        if ended {
            line.pop();
        }
        number += 1;
        if let Some(json) = std::str::from_utf8(&line)
            .ok()
            .and_then(|text| Json::parse(text).ok())
        {
            each(number, &json);
        }
        if !ended {
            return Some(());
        }
    }
}

fn read(
    source: impl BufRead,
    ids: &[String],
    tags: &[String],
    tags_in: &dyn Fn(&str) -> Vec<String>,
) -> Option<Looked> {
    let mut seen = Seen {
        ids,
        tags,
        tags_in,
        held: vec![false; ids.len()],
        last_held: None,
        last_spoken: None,
        last_words: None,
    };
    each_line(source, |number, json| seen.line(number, json))?;
    Some(seen.looked())
}

/// Every string in `json`, at any depth.
fn strings_of<'a>(json: Option<&'a Json>, into: &mut Vec<&'a str>) {
    match json {
        Some(Json::String(text)) => into.push(text),
        Some(Json::Array(items)) => items.iter().for_each(|i| strings_of(Some(i), into)),
        Some(Json::Object(members)) => members.iter().for_each(|(_, v)| strings_of(Some(v), into)),
        _ => {}
    }
}

/// The words of an assistant message: the text blocks of its content joined by lines, or the content when it is a string.
fn words_of(message: Option<&Json>) -> Option<String> {
    let content = message?.get("content")?;
    let text = match content.as_str() {
        Some(plain) => plain.to_owned(),
        None => content
            .as_array()?
            .iter()
            .filter(|block| block.get("type").and_then(Json::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Json::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
    };
    if text.is_empty() {
        return None;
    }
    let mut end = text.len().min(MAX_ANSWER);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(text[..end].to_owned())
}

/// The variables of the launch of a child. `go_on`: the turn that was cut is gone on with, by claude itself. Never after a cut
/// that was meant (a stop, a closed terminal): then the variable is taken out, and claude waits for a word.
pub fn go_on_variables(go_on: bool) -> LaunchVariables {
    let own = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    LaunchVariables {
        set: if go_on {
            vec![own(RESUME_CUT_TURN, "1")]
        } else {
            Vec::new()
        },
        unset: if go_on {
            Vec::new()
        } else {
            vec![RESUME_CUT_TURN.to_owned()]
        },
        defaults: vec![own(RETRY_WATCHDOG, "1")],
    }
}

#[cfg(test)]
#[path = "held.test.rs"]
mod tests;

#[cfg(test)]
#[path = "held.live.test.rs"]
mod live;
