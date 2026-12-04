//! Reading the engine's settings files (JSON): which hook entries are
//! ctxloom's, and which of them run a subcommand this ctxloom lacks.

use serde_json::Value;

/// What this ctxloom writes and takes: `hook <engine> execute <Event>` (the
/// owner's ruling, 2026-11-08), exactly. Any other `ctxloom hook ...` entry
/// (`stamp-plan`, `session-start`, `hud`, `inject-context`, ...) is one this
/// ctxloom lacks. The rule is the form, not a list of names.
const LIVE_VERB: &str = "execute";

/// A stale hook entry: one running `ctxloom hook` in any form but
/// `hook <engine> execute <Event>`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stale {
    /// The engine's event (`SessionStart`).
    pub event: String,
    /// The subcommand (`inject-context`).
    pub sub: String,
}

/// A command line's words: whitespace separates, quotes group and vanish.
fn words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let (mut word, mut quote, mut any) = (String::new(), None, false);
    for c in command.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            (None, c) => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

/// Whether `program` is ctxloom itself, by its file name: `ctxloom`, or
/// `name`, the running binary's own (owner ruling 163).
fn is_ctxloom(program: &str, name: &str) -> bool {
    let file = program.rsplit(['/', '\\']).next().unwrap_or_default();
    file == "ctxloom" || file == "ctxloom.exe" || (!name.is_empty() && file == name)
}

/// `ctxloom hook <sub> ...` (or `name hook <sub> ...`): the subcommand and
/// whether the words are exactly `hook <engine> execute <Event>`, when they
/// run one. The program alone never makes an entry current: `ctxloom hook
/// stamp-plan` stays stale whatever this binary is named.
fn hook_sub(words: &[String], name: &str) -> Option<(String, bool)> {
    match words {
        [program, hook, sub, rest @ ..]
            if is_ctxloom(program, name) && hook == "hook" && !sub.starts_with('-') =>
        {
            let live = matches!(rest, [verb, event]
                if verb == LIVE_VERB && !event.is_empty() && !event.starts_with('-'));
            Some((sub.clone(), live))
        }
        _ => None,
    }
}

/// A hook's words: its `command` line, then its `args` (claude runs
/// `command` with `args` when they are given, as ctxloom's surface writes it).
fn hook_words(hook: &Value) -> Vec<String> {
    let mut found = hook
        .get("command")
        .and_then(Value::as_str)
        .map(words)
        .unwrap_or_default();
    found.extend(
        hook.get("args")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string),
    );
    found
}

fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok()
}

/// The `(event, words)` of every hook entry in a settings document.
fn entries(doc: &Value) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    let Some(events) = doc.get("hooks").and_then(Value::as_object) else {
        return found;
    };
    for (event, groups) in events {
        for group in groups.as_array().into_iter().flatten() {
            for hook in group
                .get("hooks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if hook.get("command").and_then(Value::as_str).is_some() {
                    found.push((event.clone(), hook_words(hook)));
                }
            }
        }
    }
    found
}

/// Whether the settings register any hook of ctxloom's (by `ctxloom` or by
/// `name`, the running binary's file name).
pub fn registered(text: &str, name: &str) -> bool {
    parse(text).is_some_and(|doc| {
        entries(&doc)
            .iter()
            .any(|(_, w)| hook_sub(w, name).is_some())
    })
}

/// The stale entries of a settings file, ctxloom's by `ctxloom` or by
/// `name`.
pub fn stale(text: &str, name: &str) -> Vec<Stale> {
    parse(text)
        .map(|doc| {
            entries(&doc)
                .iter()
                .filter_map(|(event, words)| {
                    let (sub, live) = hook_sub(words, name)?;
                    (!live).then(|| Stale {
                        event: event.clone(),
                        sub,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}
