//! How an agent is given a message: one tag before the text, with the message's id, who sent it and in which way. A message that is
//! given again is the same tag with the same id: the agent is told nothing more, and the id is how a repeat is known. The words are
//! what today's ctxloom uses where it has them (`commands.proposal.md`, "Messages, as the agent gets them").
//!
//! The sender is what the daemon says, never what the text says: text that looks like a tag is escaped, so that an agent cannot
//! make its message look like another's.

use words::domain::Text;
use worker_ports::Way;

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
    worker_ports::message_tag(
        &text.id,
        &text.from,
        Way::from_wire(i32::from(text.way)),
        &text.text,
    )
}

#[cfg(test)]
#[path = "tag.test.rs"]
mod tests;
