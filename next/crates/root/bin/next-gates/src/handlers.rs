//! Check 4, a handler holds nothing and reads no stream: a policy's type has size 0 (no field at all); no policy, reactor or projector
//! handler holds a channel, a lock or a shared table; none folds a stream (`events(..)`, `facts(..)`, `WorkerFacts::of(..)` and the like)
//! in the file that holds it.
//!
//! A handler is the type of the `impl <Trait> for <Type>` of the interface that the protos' component generated: the trait is the
//! component's name in camel case without its prefix (`reactor-post-to-run` is `PostToRun`). The scan is by shape (see `scan`), and it
//! reads the fields as they are written: one level, not what a field's own type holds.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Component, ComponentKind, Model};
use crate::scan::{blank, calls, impls_of, struct_fields, words};

/// A source file of a crate: its path in the workspace, and its text.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: String,
    pub text: String,
}

/// The types that make a handler hold a channel, a lock or a shared table.
pub const HELD: [&str; 22] = [
    "Arc",
    "Rc",
    "Weak",
    "Mutex",
    "RwLock",
    "RefCell",
    "Cell",
    "OnceCell",
    "OnceLock",
    "Sender",
    "Receiver",
    "UnboundedSender",
    "UnboundedReceiver",
    "Notify",
    "mpsc",
    "broadcast",
    "watch",
    "oneshot",
    "Pool",
    "SqlitePool",
    "HashMap",
    "BTreeMap",
];

/// The calls that fold a stream, by name.
pub const STREAM_CALLS: [&str; 7] = [
    "events",
    "facts",
    "events_of",
    "recorded",
    "history",
    "read_stream",
    "read_events",
];

/// The trait of a component: its name without the prefix of its kind, in camel case.
pub fn trait_of(component: &str) -> String {
    let bare = ["policy-", "reactor-", "projector-"]
        .iter()
        .find_map(|prefix| component.strip_prefix(prefix))
        .unwrap_or(component);
    bare.split('-')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn reads_stream(call: &str) -> bool {
    let last = call.rsplit("::").next().unwrap_or(call);
    STREAM_CALLS.contains(&last)
        || (last == "of"
            && call
                .rsplit("::")
                .nth(1)
                .is_some_and(|ty| ty.ends_with("Facts")))
}

/// The text of what the crate's own type `name` holds: the fields of a struct, or what an alias stands for.
fn own_type(blanked: &[(&Source, String)], name: &str) -> Option<String> {
    if let Some(fields) = blanked
        .iter()
        .find_map(|(_, text)| struct_fields(text, name))
    {
        return Some(fields);
    }
    blanked.iter().find_map(|(_, text)| {
        let marker = format!("type {name}");
        let at = text.match_indices(&marker).find_map(|(at, _)| {
            let after = text[at + marker.len()..].chars().next();
            (after.is_none_or(|c| !(c.is_alphanumeric() || c == '_'))).then_some(at)
        })?;
        let rest = &text[at + marker.len()..];
        let equals = rest.find('=')?;
        let end = rest.find(';')?;
        (equals < end).then(|| rest[equals + 1..end].to_owned())
    })
}

/// The held types in the fields `text`, and through which wrapper of the crate's own they are held: the type of a field that the crate
/// defines is looked into, once. What stands inside a held type (`Arc<Driving>`) is not: the holder is found already, and what it
/// holds is its own affair.
fn held_in(
    text: &str,
    through: Option<&str>,
    blanked: &[(&Source, String)],
    seen: &mut BTreeSet<String>,
    held: &mut BTreeSet<(String, Option<String>)>,
) {
    for field in split_top(text) {
        let mut inside_held = false;
        for word in words(field) {
            if HELD.contains(&word) {
                held.insert((word.to_owned(), through.map(str::to_owned)));
                inside_held = true;
            } else if !inside_held
                && word.chars().next().is_some_and(char::is_uppercase)
                && seen.insert(word.to_owned())
            {
                if let Some(inside) = own_type(blanked, word) {
                    held_in(&inside, Some(through.unwrap_or(word)), blanked, seen, held);
                }
            }
        }
    }
}

/// The fields of a struct's text, split at the commas that are not inside brackets.
fn split_top(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut from) = (0_i32, 0);
    for (at, c) in text.char_indices() {
        match c {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' | ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts
}

fn handler_findings(
    component: &Component,
    sources: &[Source],
    found: &mut BTreeMap<String, String>,
) {
    let trait_name = trait_of(&component.name);
    let blanked: Vec<(&Source, String)> = sources.iter().map(|s| (s, blank(&s.text))).collect();
    let handler = blanked.iter().find_map(|(source, text)| {
        impls_of(text, &trait_name)
            .into_iter()
            .next()
            .map(|found| (*source, text, found))
    });
    let kind = component.kind.word();
    let Some((source, text, handler)) = handler else {
        found.insert(
            format!(
                "{}: {kind} {}: handler not found",
                component.krate, component.name
            ),
            format!("no `impl {trait_name} for ..` in the crate's sources"),
        );
        return;
    };
    let key = format!("{}: {kind} {}", component.krate, handler.type_name);
    let fields = blanked
        .iter()
        .find_map(|(_, text)| struct_fields(text, &handler.type_name));
    match fields {
        None => {
            found.insert(
                format!("{key}: type not found"),
                format!("no `struct {}` in the crate's sources", handler.type_name),
            );
        }
        Some(fields) => {
            if component.kind == ComponentKind::Policy && !fields.trim().is_empty() {
                found.insert(
                    format!("{key}: size is not 0"),
                    "a policy type has no field".to_owned(),
                );
            }
            let mut held: BTreeSet<(String, Option<String>)> = BTreeSet::new();
            let mut seen = BTreeSet::from([handler.type_name.clone()]);
            held_in(&fields, None, &blanked, &mut seen, &mut held);
            let mut wrapped: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (word, through) in held {
                match through {
                    None => {
                        found.insert(
                            format!("{key}: holds {word}"),
                            format!(
                                "a handler holds no channel, lock or shared table; its field has `{word}`"
                            ),
                        );
                    }
                    Some(wrapper) => wrapped.entry(wrapper).or_default().push(word),
                }
            }
            // One finding for each wrapper of the crate's own, with what it holds: a handler may not hide a lock in a type of its own.
            for (wrapper, words) in wrapped {
                found.insert(
                    format!("{key}: holds through {wrapper}"),
                    format!(
                        "a handler holds no channel, lock or shared table; its field `{wrapper}` holds {}",
                        words.join(", ")
                    ),
                );
            }
        }
    }
    let streams: BTreeSet<String> = calls(text)
        .into_iter()
        .filter(|call| reads_stream(call))
        .collect();
    for call in streams {
        found.insert(
            format!("{key}: reads a stream with {call}"),
            format!(
                "`{}` folds a stream in the file of the handler",
                source.path
            ),
        );
    }
}

/// The findings, by key with what is wrong. `sources` holds the non-test sources of each crate by its name.
pub fn findings(
    model: &Model,
    sources: &BTreeMap<String, Vec<Source>>,
) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for component in &model.components {
        let files = sources
            .get(&component.krate)
            .map(Vec::as_slice)
            .unwrap_or_default();
        handler_findings(component, files, &mut found);
    }
    found
}
