//! What an agent wrote, made safe for a terminal. As today's ctxloom does for what it shows (`session-cli`'s `plain`): a
//! control character becomes a space, so no text of an agent can move the cursor, set a title or leave its line.

/// A sign that turns the direction of text, hides it, or ends a line without being a control character: it is written out where it
/// stands (`\u{202e}`), so that a person reads it and it does not act. The one list for everything that is shown.
fn turns_or_hides(c: char) -> bool {
    matches!(c,
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{2028}' | '\u{2029}')
}

fn written_out(c: char) -> String {
    format!("\\u{{{:x}}}", c as u32)
}

/// `text` for one line of a terminal: every control character, a newline included, is a space, and a sign that turns or hides text is
/// written out.
pub fn line(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            c if turns_or_hides(c) => written_out(c),
            c if c.is_control() => " ".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

/// `text` for a block of lines (a message, a transcript): the same, except that a newline and a tab stay. `[inferred]` Today's
/// ctxloom shows nothing of this length; the one change from `line` is that a transcript keeps its lines.
pub fn block(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            c if turns_or_hides(c) => written_out(c),
            c if c.is_control() && c != '\n' && c != '\t' => " ".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

/// `text` cut to `limit` characters, and when something was cut, saying so at the end, so that nobody reads a part as the whole.
pub fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit).collect();
    format!(
        "{kept} [cut: {} more characters, `inbox show` has the whole]",
        text.chars().count() - limit
    )
}

#[cfg(test)]
#[path = "plain.test.rs"]
mod tests;
