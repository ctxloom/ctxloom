//! What an agent wrote, made safe for a terminal. As today's ctxloom does for what it shows (`session-cli`'s `plain`): a
//! control character becomes a space, so no text of an agent can move the cursor, set a title or the clipboard, overwrite a line or
//! leave it. This is the one function for every text of another that is printed; a JSON output does not use it (JSON escapes the text).

/// Whether `c` steers a terminal or what is read in it: a control character (the escape that begins a sequence, the one-character
/// introducers of the C1 set that do the same, a carriage return, a backspace, a bell), and the characters that reorder what is shown
/// (the bidirectional marks, embeddings, overrides and isolates). `[inferred]` The second kind is not a terminal's but it hides what
/// the person reads, and is no part of an answer that a person needs.
fn steers(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}

/// `text` for one line of a terminal: every character that steers, a newline included, is a space.
pub fn line(text: &str) -> String {
    text.chars()
        .map(|c| if steers(c) { ' ' } else { c })
        .collect()
}

/// A JSON text, serialized, made safe to meet a terminal: the text keeps every character of what was written, the ones that steer
/// (which JSON itself leaves raw above U+001F: the C1 controls and the bidirectional marks) as the `\uXXXX` escape, which is the same
/// text to any reader. A newline that is there is the JSON's own layout.
pub fn json(serialized: &str) -> String {
    serialized
        .chars()
        .map(|c| match steers(c) && c != '\n' && c != '\t' {
            true => format!("\\u{:04x}", u32::from(c)),
            false => c.to_string(),
        })
        .collect()
}

/// `text` for a block of lines (a message, a transcript): the same, except that a newline and a tab stay. `[inferred]` Today's
/// ctxloom shows nothing of this length; the one change from `line` is that a transcript keeps its lines.
pub fn block(text: &str) -> String {
    text.chars()
        .map(|c| {
            if steers(c) && c != '\n' && c != '\t' {
                ' '
            } else {
                c
            }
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
