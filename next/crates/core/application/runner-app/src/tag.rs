//! How an agent is given a message: one tag before the text, with the message's id, who sent it and in which way, and, when it is
//! given again after a crash, that too and a sentence of its own. The words are what today's ctxloom uses where it has them
//! (`commands.proposal.md`, "Messages, as the agent gets them").
//!
//! The sender is what the daemon says, never what the text says: text that looks like a tag is escaped, so that an agent cannot
//! make its message look like another's.

use words::domain::Text;
use worker_ports::Way;

/// The sentence at the head of a message that is given again.
pub const AGAIN: &str =
    "These were given to you before a crash. Check what is already done before you do it again.";

fn way_name(way: Way) -> &'static str {
    match way {
        Way::Wake => "wake",
        Way::Steer => "steer",
        Way::Urgent => "urgent",
        Way::Interrupt => "interrupt",
    }
}

/// An attribute's value: no quote, no bracket, nothing that ends the tag.
fn attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The words of a message: `<` before `message` or `/message` is escaped, whatever its case or the spaces after it.
fn escaped(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = rest[at + 1..].trim_start_matches(['/', ' ', '\t', '\n', '\r']);
        // A cut that can fail: the seventh byte of a text that holds wide characters is not always a boundary.
        if after
            .get(.."message".len())
            .is_some_and(|word| word.eq_ignore_ascii_case("message"))
        {
            out.push_str("&lt;");
        } else {
            out.push('<');
        }
        rest = &rest[at + 1..];
    }
    out.push_str(rest);
    out
}

fn unescaped(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// The ids of the tags that stand in a prompt that the agent took, in their order: this is where the id is written, so this is where
/// it is read. A prompt that the person typed has none. What the text of a message holds of tags is escaped, so no id here is
/// the text's own.
pub fn ids_in(prompt: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = prompt;
    while let Some(at) = rest.find("<message id=\"") {
        rest = &rest[at + "<message id=\"".len()..];
        let Some(end) = rest.find('"') else { break };
        ids.push(unescaped(&rest[..end]));
        rest = &rest[end..];
    }
    ids
}

/// The message as its agent is given it.
pub fn as_given(text: &Text) -> String {
    let again = if text.retry { " again=\"true\"" } else { "" };
    let head = if text.retry {
        format!("{AGAIN}\n")
    } else {
        String::new()
    };
    format!(
        "{head}<message id=\"{}\" from=\"{}\" way=\"{}\"{again}>{}</message>",
        attribute(&text.id),
        attribute(&text.from),
        way_name(Way::from_wire(i32::from(text.way))),
        escaped(&text.text)
    )
}

#[cfg(test)]
#[path = "tag.test.rs"]
mod tests;
