//! The tables of a page of docs/intent, and its front matter: nothing else of the markdown is read, and no name of a section or of a
//! page is known here.

/// One table: its header cells and its rows, each row as long as the header (a short row is filled with empty cells).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// The column whose header contains `word`, ignoring case.
    pub fn column(&self, word: &str) -> Option<usize> {
        let word = word.to_lowercase();
        self.header
            .iter()
            .position(|cell| cell.to_lowercase().contains(&word))
    }

    /// Whether the first header cell is `word`, ignoring case and any marks.
    pub fn starts_with(&self, word: &str) -> bool {
        self.header
            .first()
            .is_some_and(|cell| cell.trim().eq_ignore_ascii_case(word))
    }
}

fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|');
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn is_separator(line: &str) -> bool {
    let line = line.trim();
    line.starts_with('|')
        && line.contains('-')
        && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// Every table of the text, in order: a line that starts with `|`, followed by a separator line, then the rows that start with `|`.
pub fn tables(text: &str) -> Vec<Table> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let starts = lines[at].trim_start().starts_with('|');
        if !(starts && lines.get(at + 1).is_some_and(|next| is_separator(next))) {
            at += 1;
            continue;
        }
        let header = cells(lines[at]);
        let mut rows = Vec::new();
        at += 2;
        while at < lines.len() && lines[at].trim_start().starts_with('|') {
            let mut row = cells(lines[at]);
            row.resize(header.len().max(row.len()), String::new());
            rows.push(row);
            at += 1;
        }
        found.push(Table { header, rows });
    }
    found
}

/// The value of `key:` in the front matter (the lines between the first two `---` lines at the head of the text), if it is there.
pub fn front_matter(text: &str, key: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    for line in lines {
        if line.trim() == "---" {
            return None;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim() == key {
                return Some(value.trim().to_owned());
            }
        }
    }
    None
}

/// What is between the first pair of backticks of a cell, or the cell with its marks taken off when it has none.
pub fn name_of(cell: &str) -> String {
    match cell.split('`').nth(1) {
        Some(inside) if !inside.is_empty() => inside.to_owned(),
        _ => cell.replace(['*', '`'], "").trim().to_owned(),
    }
}

/// The names set in bold in a cell, in order (`**A**, **B**` is `A` and `B`).
pub fn bold_names(cell: &str) -> Vec<String> {
    cell.split("**")
        .skip(1)
        .step_by(2)
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The words of a cell that are written in camel case with a capital first (`WorkerOpened`, `TreeWanted?` gives `TreeWanted`): at
/// least two capitals and one small letter, which no plain word of the pages has.
pub fn camel_words(cell: &str) -> Vec<String> {
    cell.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| is_camel(word))
        .map(str::to_owned)
        .collect()
}

fn is_camel(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && word.chars().filter(char::is_ascii_uppercase).count() >= 2
        && word.chars().any(|c| c.is_ascii_lowercase())
}
