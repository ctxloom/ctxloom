//! What an agent wrote, made safe for a terminal. As today's ctxloom does for what it shows (`session-cli`'s `plain`): a
//! control character becomes a space, so no text of an agent can move the cursor, set a title or leave its line.

/// `text` for one line of a terminal: every control character, a newline included, is a space.
pub fn line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// `text` for a block of lines (a message, a transcript): the same, except that a newline and a tab stay. `[inferred]` Today's
/// ctxloom shows nothing of this length; the one change from `line` is that a transcript keeps its lines.
pub fn block(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                ' '
            } else {
                c
            }
        })
        .collect()
}
