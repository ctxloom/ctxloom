//! A scan of Rust source, with no parser: comments and the insides of strings are blanked, and what is wanted is found by its shape
//! (`impl Trait for Type { .. }`, `struct Type ..`, a name followed by `(`). It errs loud: what it cannot place is a finding.

/// The text with every comment and the inside of every string and character literal replaced by spaces (newlines kept), so that the
/// positions stay.
pub fn blank(text: &str) -> String {
    blanked(text, true)
}

/// The text with every comment replaced by spaces and the strings left as they are: what a check of the words of the code reads, where
/// a word in a string counts and a word in a comment does not.
pub fn blank_comments(text: &str) -> String {
    blanked(text, false)
}

fn blanked(text: &str, strings_too: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = chars.clone();
    // Where a string is walked over and not to be blanked, it is walked on a copy that is thrown away.
    let mut aside = chars.clone();
    let mut at = 0;
    while at < chars.len() {
        let literal: &mut [char] = if strings_too { &mut out } else { &mut aside };
        at = match (chars[at], chars.get(at + 1)) {
            ('/', Some('/')) => blank_to(&chars, &mut out, at, |c, _| c == '\n'),
            ('/', Some('*')) => block_comment(&chars, &mut out, at),
            ('r', Some('"' | '#')) if raw_start(&chars, at).is_some() => {
                raw_string(&chars, literal, at)
            }
            ('"', _) => string(&chars, literal, at),
            ('\'', _) => character(&chars, literal, at),
            _ => at + 1,
        };
    }
    out.into_iter().collect()
}

fn blank_to(
    chars: &[char],
    out: &mut [char],
    from: usize,
    stop: impl Fn(char, usize) -> bool,
) -> usize {
    let mut at = from;
    while at < chars.len() && !stop(chars[at], at) {
        if chars[at] != '\n' {
            out[at] = ' ';
        }
        at += 1;
    }
    at
}

fn block_comment(chars: &[char], out: &mut [char], from: usize) -> usize {
    let mut depth = 0;
    let mut at = from;
    while at < chars.len() {
        if chars[at] == '/' && chars.get(at + 1) == Some(&'*') {
            depth += 1;
            blank_pair(out, at);
            at += 2;
        } else if chars[at] == '*' && chars.get(at + 1) == Some(&'/') {
            depth -= 1;
            blank_pair(out, at);
            at += 2;
            if depth == 0 {
                return at;
            }
        } else {
            if chars[at] != '\n' {
                out[at] = ' ';
            }
            at += 1;
        }
    }
    at
}

fn blank_pair(out: &mut [char], at: usize) {
    out[at] = ' ';
    out[at + 1] = ' ';
}

/// The number of `#` of a raw string that starts at `at` (`r"`, `r#"`), if one does.
fn raw_start(chars: &[char], at: usize) -> Option<usize> {
    if at > 0 && (chars[at - 1].is_alphanumeric() || chars[at - 1] == '_') {
        return None;
    }
    let hashes = chars[at + 1..].iter().take_while(|c| **c == '#').count();
    (chars.get(at + 1 + hashes) == Some(&'"')).then_some(hashes)
}

fn raw_string(chars: &[char], out: &mut [char], from: usize) -> usize {
    let hashes = raw_start(chars, from).unwrap_or(0);
    let mut end = vec!['"'];
    end.extend(std::iter::repeat_n('#', hashes));
    let mut at = from + 2 + hashes;
    while at < chars.len() && chars[at..].iter().take(end.len()).ne(end.iter()) {
        if chars[at] != '\n' {
            out[at] = ' ';
        }
        at += 1;
    }
    (at + end.len()).min(chars.len())
}

fn string(chars: &[char], out: &mut [char], from: usize) -> usize {
    let mut at = from + 1;
    while at < chars.len() && chars[at] != '"' {
        if chars[at] == '\\' && at + 1 < chars.len() {
            if chars[at + 1] != '\n' {
                out[at + 1] = ' ';
            }
            out[at] = ' ';
            at += 2;
            continue;
        }
        if chars[at] != '\n' {
            out[at] = ' ';
        }
        at += 1;
    }
    at + 1
}

/// A character literal (`'x'`, `'\n'`), or nothing of the kind: a lifetime, which stays.
fn character(chars: &[char], out: &mut [char], from: usize) -> usize {
    let close = match (chars.get(from + 1), chars.get(from + 2)) {
        (Some('\\'), _) => chars[from + 2..]
            .iter()
            .take(8)
            .position(|c| *c == '\'')
            .map(|p| from + 2 + p),
        (Some(_), Some('\'')) => Some(from + 2),
        _ => None,
    };
    match close {
        Some(close) => {
            for slot in &mut out[from + 1..close] {
                *slot = ' ';
            }
            close + 1
        }
        None => from + 1,
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where `word` stands as a word of its own in `text`.
pub fn word_positions(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .map(|(at, _)| at)
        .filter(|at| {
            let before = text[..*at].chars().next_back();
            let after = text[at + word.len()..].chars().next();
            !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
        .collect()
}

/// The text from `open` (the position of an opening bracket) to its closing one, brackets included.
pub fn balanced(text: &str, open: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    let (opening, closing) = match bytes.get(open)? {
        b'{' => (b'{', b'}'),
        b'(' => (b'(', b')'),
        b'<' => (b'<', b'>'),
        _ => return None,
    };
    let mut depth = 0;
    for (at, byte) in bytes.iter().enumerate().skip(open) {
        if *byte == opening {
            depth += 1;
        } else if *byte == closing && !(closing == b'>' && at > 0 && bytes[at - 1] == b'-') {
            depth -= 1;
            if depth == 0 {
                return Some(&text[open..=at]);
            }
        }
    }
    None
}

/// An `impl` of `trait_name` and what it is for: the type's name, and the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Impl {
    pub type_name: String,
    pub body: String,
}

fn last_segment(path: &str) -> &str {
    let path = path.split('<').next().unwrap_or(path).trim();
    path.rsplit("::").next().unwrap_or(path).trim()
}

/// Every `impl .. Trait for Type { .. }` in the (blanked) text.
pub fn impls_of(text: &str, trait_name: &str) -> Vec<Impl> {
    let mut found = Vec::new();
    for at in word_positions(text, "impl") {
        let Some(open) = text[at..].find(['{', ';']).map(|p| at + p) else {
            continue;
        };
        if text.as_bytes()[open] != b'{' {
            continue;
        }
        let header = &text[at + 4..open];
        let Some((head, for_type)) = header.rsplit_once(" for ") else {
            continue;
        };
        let head = head.trim();
        let head = if head.starts_with('<') {
            balanced(head, 0).map_or(head, |generics| head[generics.len()..].trim())
        } else {
            head
        };
        if last_segment(head) != trait_name {
            continue;
        }
        let type_name =
            last_segment(for_type.split(" where ").next().unwrap_or(for_type)).to_owned();
        let body = balanced(text, open).unwrap_or_default().to_owned();
        found.push(Impl { type_name, body });
    }
    found
}

/// The fields of `struct name` (the text between its brackets, empty for a unit struct or none), or `None` when it is not declared here.
pub fn struct_fields(text: &str, name: &str) -> Option<String> {
    for at in word_positions(text, name) {
        let before = text[..at].trim_end();
        if !before.ends_with("struct")
            || before[..before.len() - 6]
                .chars()
                .next_back()
                .is_some_and(is_word)
        {
            continue;
        }
        let mut rest = at + name.len();
        let tail = text[rest..].trim_start();
        rest = text.len() - tail.len();
        if tail.starts_with('<') {
            rest += balanced(text, rest)?.len();
        }
        let tail = text[rest..].trim_start();
        let from = text.len() - tail.len();
        let fields = match tail.chars().next() {
            Some('{' | '(') => {
                balanced(text, from).map(|inside| inside[1..inside.len() - 1].to_owned())
            }
            Some(';') => Some(String::new()),
            _ => text[from..]
                .find(['{', '(', ';'])
                .and_then(|p| match text.as_bytes()[from + p] {
                    b';' => Some(String::new()),
                    _ => balanced(text, from + p)
                        .map(|inside| inside[1..inside.len() - 1].to_owned()),
                }),
        };
        return fields;
    }
    None
}

/// The words of a text.
pub fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !is_word(c))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The names that are called in the text: a word followed by `(`, with the word before `::` kept (`WorkerFacts::of` is `WorkerFacts::of`).
pub fn calls(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    for (at, c) in chars.iter().enumerate() {
        if *c != '(' {
            continue;
        }
        let mut start = at;
        while start > 0 && (is_word(chars[start - 1]) || chars[start - 1] == ':') {
            start -= 1;
        }
        let call: String = chars[start..at].iter().collect();
        let declared = chars[..start]
            .iter()
            .rev()
            .skip_while(|c| c.is_whitespace())
            .take(2)
            .eq(['n', 'f'].iter());
        if !call.is_empty() && !declared {
            found.push(call);
        }
    }
    found
}
