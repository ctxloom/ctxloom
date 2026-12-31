//! How an agent is given a message: one tag before the text, with the message's id, who sent it and in which way. A message that is
//! given again is the same tag with the same id: the agent is told nothing more, and the id is how a repeat is known. The words are
//! what today's ctxloom uses where it has them (`commands.proposal.md`, "Messages, as the agent gets them").
//!
//! The sender is what the daemon says, never what the text says: text that looks like a tag is escaped, so that an agent cannot
//! make its message look like another's.

use words::domain::Text;
use worker_ports::Way;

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
