//! How an agent that a person types into is given a message: one tag before the text, with the message's id, who sent it and in which way.
//! The id is how a conversation that holds the message is known to hold it. The text of a message that looks like a tag is escaped, so that
//! no message can pass for another.

use crate::Way;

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

/// The message as its agent is given it.
#[must_use]
pub fn message_tag(id: &str, from: &str, way: Way, text: &str) -> String {
    format!(
        "<message id=\"{}\" from=\"{}\" way=\"{}\">{}</message>",
        attribute(id),
        attribute(from),
        way_name(way),
        escaped(text)
    )
}

#[cfg(test)]
#[path = "tag.test.rs"]
mod tests;
