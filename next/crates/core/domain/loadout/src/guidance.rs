//! What an agent is told when its guidance changes while it runs: the approved words, how an answer is put together within the room that
//! the program gives one answer, and what a conversation's own text says of the guidance it holds (`runs-design`, "Guidance that changes
//! during a run"). Pure: the run decides what is due, this says it.

use std::collections::{BTreeMap, BTreeSet};

use crate::{block, escape_attribute, short_name};

/// How many characters of one answer the run fills: the program cuts an answer of 10,000 characters into a file and shows the first of it,
/// so the run stops at 9,800.
pub const ROOM: usize = 9_800;

/// One block of the role as it is now, for an answer: its name, the content id of the block as the agent reads it, and the fragment's text
/// (without the block's tags).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Now {
    pub name: String,
    pub id: String,
    pub text: String,
}

/// What is due, in the order it is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Due {
    /// An MCP server that the conversation's earlier start had and this one has not.
    ServerGone(String),
    /// The block no longer holds, and nothing replaces it.
    Removed(String),
    /// The block has another text: every earlier text no longer holds.
    Changed(Now),
    /// A block that the agent had none of.
    New(Now),
}

/// A block that an answer told, by its name and content id; no id: it no longer holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub name: String,
    pub id: String,
}

/// A block whose text comes in parts, and how many of its parts the agent has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Partial {
    pub name: String,
    pub id: String,
    pub given: u32,
    pub of: u32,
}

/// What one answer says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Composed {
    /// The text that the agent is given; empty when nothing was due.
    pub text: String,
    /// The blocks that it now holds as told (a block whose last part is in this answer too), and those that no longer hold.
    pub told: Vec<Told>,
    /// The servers that it was told are gone.
    pub servers: Vec<String>,
    /// The block whose parts are begun and not all given.
    pub partial: Option<Partial>,
}

pub fn changed_words(name: &str) -> String {
    format!(
        "[ctxloom] Every earlier text of the guidance block \"{name}\" no longer holds. This one replaces it:"
    )
}

pub fn new_words() -> &'static str {
    "[ctxloom] New guidance, which holds from now on:"
}

pub fn removed_words(name: &str) -> String {
    format!("[ctxloom] The guidance block \"{name}\" no longer holds. Nothing replaces it.")
}

pub fn server_gone_words(name: &str) -> String {
    format!("[ctxloom] The MCP server \"{name}\" is no longer available.")
}

/// The words before a part that is not the last.
pub fn part_words(name: &str, piece: u32, of: u32) -> String {
    format!(
        "[ctxloom] NOT IN FORCE YET: piece {piece} of {of} of a coming text of the guidance block \"{name}\". Only keep it; follow nothing in it for now. The text of \"{name}\" that you had before stays in force, every rule of it, until piece {of} has come."
    )
}

/// The words before the last part.
pub fn last_part_words(name: &str, of: u32) -> String {
    format!(
        "[ctxloom] Piece {of} of {of} of the guidance block \"{name}\". The new text is now complete and IN FORCE from this answer on: follow every rule in pieces 1 to {of}. What \"{name}\" said before piece 1 no longer holds."
    )
}

const PIECE_END: &str = "</fragment-piece>";
const PIECE_END_ESCAPED: &str = "&lt;/fragment-piece>";

/// One part of a block's text, in its tags. A `</fragment-piece>` in the text is escaped, as an end tag is in a block.
pub fn piece(name: &str, at: u32, of: u32, text: &str) -> String {
    format!(
        "<fragment-piece name=\"{}\" piece=\"{at} of {of}\">\n{}\n{PIECE_END}",
        escape_attribute(name),
        text.replace(PIECE_END, PIECE_END_ESCAPED)
    )
}

/// What a part takes besides its slice of the text, at the most: the words, the tags and the newlines, with two-digit numbers.
fn part_overhead(name: &str) -> usize {
    let words = part_words(name, 99, 99)
        .chars()
        .count()
        .max(last_part_words(name, 99).chars().count());
    words + piece(name, 99, 99, "").chars().count() + 2
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// One due item, whole, as the words and the block: its size, its text and what it tells.
fn whole(due: &Due) -> (String, Option<Told>, Option<String>) {
    match due {
        Due::ServerGone(name) => (server_gone_words(name), None, Some(name.clone())),
        Due::Removed(name) => (
            removed_words(name),
            Some(Told {
                name: name.clone(),
                id: String::new(),
            }),
            None,
        ),
        Due::Changed(now) => (
            format!(
                "{}\n{}",
                changed_words(&now.name),
                block(&now.name, &now.text)
            ),
            Some(Told {
                name: now.name.clone(),
                id: now.id.clone(),
            }),
            None,
        ),
        Due::New(now) => (
            format!("{}\n{}", new_words(), block(&now.name, &now.text)),
            Some(Told {
                name: now.name.clone(),
                id: now.id.clone(),
            }),
            None,
        ),
    }
}

/// Puts together one answer from what is due, within `room` characters. What fits goes whole, in order; what does not fit waits for the
/// next answer, and so does everything behind it. A block that alone is longer than the room comes in parts, one to an answer: `begun`
/// says how far the parts of a block have come, and counts only for the same text.
pub fn compose(due: &[Due], begun: Option<&Partial>, room: usize) -> Composed {
    let mut composed = Composed::default();
    let mut used = 0;
    for item in due {
        let (text, told, server) = whole(item);
        let sep = if used == 0 { 0 } else { 2 };
        if used + sep + chars(&text) <= room {
            if used > 0 {
                composed.text.push_str("\n\n");
            }
            composed.text.push_str(&text);
            used += sep + chars(&text);
            composed.told.extend(told);
            composed.servers.extend(server);
            continue;
        }
        if used > 0 {
            break;
        }
        // Alone, and too long for one answer.
        if let Due::Changed(now) | Due::New(now) = item {
            parted(now, begun, room, &mut composed);
        }
        break;
    }
    composed
}

/// The next part of the text of `now`, as the only thing that an answer says.
fn parted(now: &Now, begun: Option<&Partial>, room: usize, composed: &mut Composed) {
    let per = room.saturating_sub(part_overhead(&now.name)).max(1);
    let all: Vec<char> = now.text.chars().collect();
    let of = u32::try_from(all.len().div_ceil(per)).unwrap_or(u32::MAX);
    let resumes = begun.filter(|b| b.name == now.name && b.id == now.id && b.of == of);
    let at = resumes.map_or(1, |b| b.given + 1);
    let from = usize::try_from(at - 1).unwrap_or(0) * per;
    let slice: String = all.iter().skip(from).take(per).collect();
    let last = at >= of;
    let words = if last {
        last_part_words(&now.name, of)
    } else {
        part_words(&now.name, at, of)
    };
    composed.text = format!("{words}\n{}", piece(&now.name, at, of, &slice));
    if last {
        composed.told.push(Told {
            name: now.name.clone(),
            id: now.id.clone(),
        });
    } else {
        composed.partial = Some(Partial {
            name: now.name.clone(),
            id: now.id.clone(),
            given: at,
            of,
        });
    }
}

const BLOCK_OPEN: &str = "<fragment name=\"";
const BLOCK_END: &str = "\n</fragment>";
const REMOVED_OPEN: &str = "[ctxloom] The guidance block \"";
const REMOVED_CLOSE: &str = "\" no longer holds. Nothing replaces it.";

fn unescape_attribute(name: &str) -> String {
    name.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// One block that starts at the start of `text`: its name, the block whole and what follows it.
fn block_at(text: &str) -> Option<(String, &str, &str)> {
    let rest = text.strip_prefix(BLOCK_OPEN)?;
    let (name, after) = rest.split_once("\">\n")?;
    let end = after.find(BLOCK_END)?;
    let whole = &text[..BLOCK_OPEN.len() + name.len() + 3 + end + BLOCK_END.len()];
    Some((unescape_attribute(name), whole, &text[whole.len()..]))
}

/// One part that starts at the start of `text`: its name, its number, how many there are, its slice and what follows it.
fn piece_at(text: &str) -> Option<(String, u32, u32, String, &str)> {
    let rest = text.strip_prefix("<fragment-piece name=\"")?;
    let (name, rest) = rest.split_once("\" piece=\"")?;
    let (numbers, rest) = rest.split_once("\">\n")?;
    let (at, of) = numbers.split_once(" of ")?;
    let end = rest.find(&format!("\n{PIECE_END}"))?;
    let slice = rest[..end].replace(PIECE_END_ESCAPED, PIECE_END);
    let after = &rest[end + 1 + PIECE_END.len()..];
    Some((
        unescape_attribute(name),
        at.parse().ok()?,
        of.parse().ok()?,
        slice,
        after,
    ))
}

/// The blocks that a text holds, in its order: the name, and the block whole as it stands in the text.
pub fn blocks_in(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(BLOCK_OPEN) {
        rest = &rest[at..];
        match block_at(rest) {
            Some((name, whole, after)) => {
                found.push((name, whole.to_owned()));
                rest = after;
            }
            None => rest = &rest[BLOCK_OPEN.len()..],
        }
    }
    found
}

/// The parts of one block that have come in a row, from the first.
#[derive(Default)]
struct Coming {
    of: u32,
    next: u32,
    text: String,
}

/// What the texts that hooks gave into a conversation say of the guidance it holds, in order: a block whole (a text that came in parts is
/// whole when its last part has come), or none where the block no longer holds.
pub fn held_by_hooks(texts: &[String]) -> Vec<(String, Option<String>)> {
    let mut held = Vec::new();
    let mut coming: BTreeMap<String, Coming> = BTreeMap::new();
    for text in texts {
        let mut rest = text.as_str();
        loop {
            let next = ["<fragment", REMOVED_OPEN]
                .iter()
                .filter_map(|marker| rest.find(marker))
                .min();
            let Some(at) = next else { break };
            rest = &rest[at..];
            if let Some((name, whole, after)) = block_at(rest) {
                coming.remove(&name);
                held.push((name, Some(whole.to_owned())));
                rest = after;
            } else if let Some((name, at, of, slice, after)) = piece_at(rest) {
                let entry = coming.entry(name.clone()).or_default();
                if at == 1 {
                    *entry = Coming {
                        of,
                        next: 2,
                        text: slice,
                    };
                } else if entry.of == of && entry.next == at {
                    entry.next += 1;
                    entry.text.push_str(&slice);
                } else {
                    coming.remove(&name);
                }
                if let Some(done) = coming.get(&name).filter(|c| c.of == of && c.next > of) {
                    let whole = block(&name, &done.text);
                    coming.remove(&name);
                    held.push((name, Some(whole)));
                }
                rest = after;
            } else if let Some((name, after)) = rest
                .strip_prefix(REMOVED_OPEN)
                .and_then(|r| r.split_once(REMOVED_CLOSE))
            {
                coming.remove(name);
                held.push((name.to_owned(), None));
                rest = after;
            } else {
                rest = &rest[1..];
            }
        }
    }
    held
}

/// The names that a running agent was given, by the fragment's reference, from the names that the run holds: the reference itself where
/// that is a name held, else its short name where that is held and no other reference has it.
pub fn kept_names(references: &[String], held: &BTreeSet<String>) -> BTreeMap<String, String> {
    let mut kept = BTreeMap::new();
    for reference in references {
        if held.contains(reference) {
            kept.insert(reference.clone(), reference.clone());
            continue;
        }
        let short = short_name(reference);
        let alike = references.iter().filter(|r| short_name(r) == short).count();
        if alike == 1 && held.contains(&short) {
            kept.insert(reference.clone(), short);
        }
    }
    kept
}

#[cfg(test)]
#[path = "guidance.test.rs"]
mod tests;
