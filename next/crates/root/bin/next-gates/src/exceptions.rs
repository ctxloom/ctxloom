//! The file of exceptions of one check, which a test only lets shrink.
//!
//! Its lines: `#` starts a comment; `count: N` is the number of entries and the most that there ever may be; every other line is
//! `<key> | <reason>`, one for each finding that is let through. The test fails when a finding has no entry, when an entry covers no
//! finding (the file shrinks as the code is mended), when `count` is not the number of entries (adding an entry means raising the number,
//! in the diff, where it is seen; mending one means lowering it), and when an entry has no reason.

use std::collections::BTreeMap;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Exceptions {
    pub count: Option<usize>,
    pub entries: BTreeMap<String, String>,
    /// Lines that are neither a comment, the count nor `<key> | <reason>`, or that repeat a key.
    pub malformed: Vec<String>,
}

pub fn parse(text: &str) -> Exceptions {
    let mut found = Exceptions::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(number) = line.strip_prefix("count:") {
            match number.trim().parse() {
                Ok(count) if found.count.is_none() => found.count = Some(count),
                _ => found.malformed.push(line.to_owned()),
            }
            continue;
        }
        match line.split_once(" | ") {
            Some((key, reason)) if !key.trim().is_empty() && !reason.trim().is_empty() => {
                if found
                    .entries
                    .insert(key.trim().to_owned(), reason.trim().to_owned())
                    .is_some()
                {
                    found.malformed.push(line.to_owned());
                }
            }
            _ => found.malformed.push(line.to_owned()),
        }
    }
    found
}

/// What is wrong, one sentence each: the findings that no entry lets through, the entries that cover nothing, and what is wrong with the
/// file. Empty when the check holds.
pub fn judge(
    check: &str,
    findings: &BTreeMap<String, String>,
    exceptions: &Exceptions,
) -> Vec<String> {
    let mut wrong = Vec::new();
    for line in &exceptions.malformed {
        wrong.push(format!(
            "{check}: a line of the exceptions that is not `key | reason` or is repeated: {line}"
        ));
    }
    for (key, why) in findings {
        if !exceptions.entries.contains_key(key) {
            wrong.push(format!("{check}: {key}: {why}"));
        }
    }
    for key in exceptions.entries.keys() {
        if !findings.contains_key(key) {
            wrong.push(format!(
                "{check}: an exception that covers nothing any more, remove it and lower `count`: {key}"
            ));
        }
    }
    match exceptions.count {
        None => wrong.push(format!("{check}: the exceptions file has no `count: N`")),
        Some(count) if count != exceptions.entries.len() => wrong.push(format!(
            "{check}: `count: {count}` but {} entries; the number may only fall, and it is the number of entries",
            exceptions.entries.len()
        )),
        Some(_) => {}
    }
    wrong
}

/// The text of a fresh exceptions file for `findings`, each with what is wrong as its reason (what a run with `NEXT_GATES_WRITE` set
/// writes, for a person to read and to give each entry its own reason where it has one).
pub fn render(check: &str, findings: &BTreeMap<String, String>) -> String {
    let mut out = format!(
        "# The exceptions of the check `{check}`: one line for each finding that is let through, `key | reason`. This list only shrinks\n# (`count` is the number of entries); a finding that is mended has its line removed.\ncount: {}\n",
        findings.len()
    );
    for (key, reason) in findings {
        out.push_str(&format!("{key} | {reason}\n"));
    }
    out
}
