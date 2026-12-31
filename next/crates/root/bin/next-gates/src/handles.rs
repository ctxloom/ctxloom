//! Check 4, second half: a reactor keeps nothing but handles (`reactor-without-ledger`, section 6; `runs-design`, "Its reactor"). A
//! handle is what ends with the process or lives outside it: a process, the two ends of a pipe, a socket, a call that waits, a port to
//! act through. A reactor that keeps a map, a list, a flag, a number, a text, an id or an event keeps a record of its own, and the
//! run (or another aggregate) is where that belongs.
//!
//! The check starts at the type of the reactor and looks at every field, and through every struct, enum, alias and port (trait) of the
//! workspace, down to the end: behind `Arc<dyn Port>` it goes into each type that implements the port. Whatever it ends at that is not
//! on the list of handles (`next/gates/handles.txt`, `type | what outside it holds`) is a finding. A type of our own is listed only if
//! its own fields are handles too (`listed_findings`). Like the rest of this crate it is a scan by shape, with no parser, and it errs
//! loud: what it cannot place is a finding.
//!
//! **Not switched on for the tree yet.** The check is built and proved with fixtures, and the reactor that runs today must be red by it
//! (the test over `DefaultAgentDriver`); the tree is held to it when the reactor and the body are made in one go (unit 4).

use std::collections::{BTreeMap, BTreeSet};

use crate::handlers::Source;
use crate::scan::{balanced, blank, impls_of, struct_fields, word_positions, words};

/// One line of `next/gates/handles.txt`: the type, and what outside the program it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handle {
    pub name: String,
    pub what: String,
}

/// The file's lines: `type | what outside it holds`. Blank lines and lines that begin with `#` say nothing.
pub fn parse(text: &str) -> Vec<Handle> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('|'))
        .map(|(name, what)| Handle {
            name: name.trim().to_owned(),
            what: what.trim().to_owned(),
        })
        .collect()
}

/// The types that only wrap what they hold: the check looks through them.
const TRANSPARENT: [&str; 8] = ["Arc", "Box", "Rc", "Option", "Pin", "Send", "Sync", "Self"];

/// The primitive types: a flag, a number, a text.
const PRIMITIVES: [&str; 17] = [
    "bool", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
    "f32", "f64", "char", "str",
];

struct Workspace {
    blanked: Vec<String>,
}

impl Workspace {
    fn of(sources: &[Source]) -> Self {
        Workspace {
            blanked: sources.iter().map(|s| blank(&s.text)).collect(),
        }
    }

    fn struct_fields(&self, name: &str) -> Option<String> {
        self.blanked.iter().find_map(|t| struct_fields(t, name))
    }

    /// The types inside the payloads of the variants of `enum name`.
    fn enum_payloads(&self, name: &str) -> Option<String> {
        self.blanked.iter().find_map(|text| {
            word_positions(text, name).into_iter().find_map(|at| {
                let before = text[..at].trim_end();
                (before.ends_with("enum")
                    && !before[..before.len() - 4]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_'))
                .then_some(())?;
                let open = text[at..].find('{').map(|p| at + p)?;
                let body = balanced(text, open)?;
                Some(payloads(&body[1..body.len() - 1]))
            })
        })
    }

    fn alias(&self, name: &str) -> Option<String> {
        let marker = format!("type {name}");
        self.blanked.iter().find_map(|text| {
            let at = text.match_indices(&marker).find_map(|(at, _)| {
                let after = text[at + marker.len()..].chars().next();
                after
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
                    .then_some(at)
            })?;
            let rest = &text[at + marker.len()..];
            let (equals, end) = (rest.find('=')?, rest.find(';')?);
            (equals < end).then(|| rest[equals + 1..end].to_owned())
        })
    }

    fn is_trait(&self, name: &str) -> bool {
        self.blanked.iter().any(|text| {
            word_positions(text, name).into_iter().any(|at| {
                let before = text[..at].trim_end();
                before.ends_with("trait")
                    && !before[..before.len() - 5]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
        })
    }

    /// The types that implement the trait `name`, in any crate.
    fn implementors(&self, name: &str) -> BTreeSet<String> {
        self.blanked
            .iter()
            .flat_map(|text| impls_of(text, name))
            .map(|i| i.type_name)
            .collect()
    }
}

/// What stands inside the `(..)` and `{..}` of the variants of an enum's body: the types that a variant holds.
fn payloads(body: &str) -> String {
    let (mut depth, mut out) = (0_i32, String::new());
    for c in body.chars() {
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => {
                depth -= 1;
                out.push(',');
            }
            _ if depth > 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The type of a field: after its name if it has one.
fn type_of(field: &str) -> &str {
    let bytes = field.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        if *byte == b':' && bytes.get(at + 1) != Some(&b':') && (at == 0 || bytes[at - 1] != b':') {
            return &field[at + 1..];
        }
    }
    field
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

struct Walk<'a> {
    start: &'a str,
    ws: &'a Workspace,
    handles: &'a BTreeSet<String>,
    seen: BTreeSet<String>,
    found: BTreeMap<String, String>,
}

impl Walk<'_> {
    fn finding(&mut self, leaf: &str, owner: &str, path: &[String]) {
        self.found.insert(
            format!("{}: holds {leaf} in {owner}", self.start),
            format!(
                "a reactor keeps nothing but handles; `{leaf}` is none, and it is reached by {}",
                path.join(" -> ")
            ),
        );
    }

    /// The fields `text` of the type `owner`, reached by `path`.
    fn fields(&mut self, text: &str, owner: &str, path: &mut Vec<String>) {
        for field in split_top(text) {
            let ty = type_of(field).to_owned();
            for word in words(&ty) {
                self.word(word, owner, path);
            }
        }
    }

    fn word(&mut self, word: &str, owner: &str, path: &mut Vec<String>) {
        if PRIMITIVES.contains(&word) {
            self.finding(word, owner, path);
            return;
        }
        if !word.chars().next().is_some_and(char::is_uppercase)
            || TRANSPARENT.contains(&word)
            || self.handles.contains(word)
        {
            return;
        }
        if !self.seen.insert(word.to_owned()) {
            return;
        }
        path.push(word.to_owned());
        if let Some(inside) = self.ws.struct_fields(word) {
            self.fields(&inside, word, path);
        } else if let Some(inside) = self.ws.enum_payloads(word) {
            self.fields(&inside, word, path);
        } else if let Some(inside) = self.ws.alias(word) {
            let inside = inside.clone();
            self.fields(&format!("_: {inside}"), owner, path);
        } else if self.ws.is_trait(word) {
            // A port: whatever implements it is what the reactor can reach through it.
            for implementor in self.ws.implementors(word) {
                self.word(&implementor, word, path);
            }
        } else {
            self.finding(word, owner, path);
        }
        path.pop();
    }
}

/// The findings for the reactor whose type is `reactor`: everything it can reach that is not a handle. `sources` are the non-test
/// sources of the whole workspace; `handles` are the names that `next/gates/handles.txt` lists.
pub fn state_findings(
    reactor: &str,
    sources: &[Source],
    handles: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let ws = Workspace::of(sources);
    let mut walk = Walk {
        start: reactor,
        ws: &ws,
        handles,
        seen: BTreeSet::from([reactor.to_owned()]),
        found: BTreeMap::new(),
    };
    match ws.struct_fields(reactor) {
        Some(fields) => walk.fields(&fields, reactor, &mut vec![reactor.to_owned()]),
        None => {
            walk.found.insert(
                format!("{reactor}: type not found"),
                format!("no `struct {reactor}` in the workspace's sources"),
            );
        }
    }
    walk.found
}

/// A type of our own that the list names is a handle only if its own fields are handles too: the findings for each such type.
pub fn listed_findings(sources: &[Source], handles: &BTreeSet<String>) -> BTreeMap<String, String> {
    let ws = Workspace::of(sources);
    let mut found = BTreeMap::new();
    for name in handles {
        let Some(fields) = ws.struct_fields(name) else {
            continue;
        };
        // The type itself is not looked into as a handle: its fields are.
        let without: BTreeSet<String> = handles.iter().filter(|h| *h != name).cloned().collect();
        let mut walk = Walk {
            start: name,
            ws: &ws,
            handles: &without,
            seen: BTreeSet::from([name.clone()]),
            found: BTreeMap::new(),
        };
        walk.fields(&fields, name, &mut vec![name.clone()]);
        found.extend(walk.found);
    }
    found
}
