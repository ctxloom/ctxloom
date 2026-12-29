//! What an agent wrote, made safe for a terminal. As today's ctxloom does for what it shows (`session-cli`'s `plain`): a
//! control character becomes a space, so no text of an agent can move the cursor, set a title or the clipboard, overwrite a line or
//! leave it. This is the one function for every text of another that is printed; a JSON output does not use it (JSON escapes the text).

/// Whether `c` is a sign that reorders what is shown or hides it, without being a control character: the bidirectional marks, embeddings,
/// overrides and isolates, the zero-width signs, the byte-order mark and the line and paragraph separators. It hides what the person reads.
fn turns_or_hides(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Whether `c` steers a terminal or what is read in it: a control character (the escape that begins a sequence, the one-character
/// introducers of the C1 set, a carriage return, a backspace, a bell) or a sign that turns or hides text. The one list for everything shown.
fn steers(c: char) -> bool {
    c.is_control() || turns_or_hides(c)
}

fn written_out(c: char) -> String {
    format!("\\u{{{:x}}}", u32::from(c))
}

/// `text` for one line of a terminal: every control character, a newline included, is a space, and a sign that turns or hides text is
/// written out where it stands, so that a person reads it and it does not act.
pub fn line(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            c if turns_or_hides(c) => written_out(c),
            c if c.is_control() => " ".to_owned(),
            c => c.to_string(),
        })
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

/// `text` for a block of lines (a message, a transcript): the same, except that a newline and a tab stay.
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
