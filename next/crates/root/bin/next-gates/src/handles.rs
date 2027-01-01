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
//! **What it cannot see.** It reads fields and the impls of ports. Not seen: what a closure captures (a `move` closure that a reactor
//! hands to a thread or a task keeps what it captured for as long as that runs); what is behind a port that the workspace implements
//! outside the sources that are read (a type of another crate's that is listed by its word is taken as a handle, inside it nothing is
//! looked at); a value that is behind a function's own local `static`, or a `thread_local!`; a static of another crate than the
//! reactor's. Of the statics of the reactor's own crate only one that can change is refused (`static_findings`). The tree's proof is the
//! review of these cases by a person, and the test that the run has nothing in memory that a restart would lose.
//!
//! **Switched on for the tree** (unit 4 of the reactor without a ledger): the reactor that holds the agent, `DefaultAgentDriver`, is held to
//! `next/gates/handles.txt` and to the exceptions in `next/gates/handles.exceptions`, which only shrink.

use std::collections::{BTreeMap, BTreeSet};

use crate::handlers::Source;
use crate::scan::{balanced, blank, impls_of, struct_fields, word_positions, words};

/// One line of `next/gates/handles.txt`: the type, and what outside the program it holds. A line whose words begin with `fixed:` names a
/// type of values that are given when the reactor is made and never changed (its settings, the identity of a process): it is no handle, but
/// nothing in it can change either, which the check looks at: no lock, cell, atomic, channel or notifier inside it, through every type of our
/// own that it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handle {
    pub name: String,
    pub what: String,
}

impl Handle {
    /// A type of values that never change, and not a handle.
    pub fn is_fixed(&self) -> bool {
        self.what.starts_with(FIXED)
    }
}

/// How a line of the file says that a type is fixed.
pub const FIXED: &str = "fixed:";

/// The words of what can change behind a shared reference: a type that holds one is no fixed type.
const CHANGES: [&str; 13] = [
    "Mutex",
    "RwLock",
    "RefCell",
    "Cell",
    "OnceCell",
    "OnceLock",
    "Condvar",
    "Barrier",
    "Sender",
    "Receiver",
    "Notify",
    "Semaphore",
    "LazyLock",
];

fn changes(word: &str) -> bool {
    CHANGES.contains(&word) || word.starts_with("Atomic")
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
    /// The types that are fixed: values given once.
    fixed: &'a BTreeSet<String>,
    /// How many fixed types the walk is inside of: there, a number, a text or an id is a value, and only what can change is a finding.
    inside_fixed: usize,
    /// The types walked, by the place: inside a fixed type a number is a value, outside it is not, so the same type is looked at in both.
    seen: BTreeSet<(String, bool)>,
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
            if self.inside_fixed == 0 {
                self.finding(word, owner, path);
            }
            return;
        }
        if !word.chars().next().is_some_and(char::is_uppercase)
            || TRANSPARENT.contains(&word)
            || self.handles.contains(word)
        {
            return;
        }
        if self.inside_fixed > 0 && changes(word) {
            self.finding(word, owner, path);
            return;
        }
        if !self.seen.insert((word.to_owned(), self.inside_fixed > 0)) {
            return;
        }
        let fixed = self.fixed.contains(word);
        if fixed {
            self.inside_fixed += 1;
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
        } else if self.inside_fixed == 0 || fixed {
            // Not ours and not listed, and no value that is given once: a listed fixed type that is not ours (a number of the system's, an
            // id) is a value all the same.
            if !fixed {
                self.finding(word, owner, path);
            }
        }
        // A word that is not ours, inside a fixed type, is a value (a text, an id, a duration); what can change was looked for above.
        path.pop();
        if fixed {
            self.inside_fixed -= 1;
        }
    }
}

/// The findings for the reactor whose type is `reactor`: everything it can reach that is not a handle. `sources` are the non-test
/// sources of the whole workspace; `handles` are the names that `next/gates/handles.txt` lists as handles.
pub fn state_findings(
    reactor: &str,
    sources: &[Source],
    handles: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    state_findings_with(reactor, sources, handles, &BTreeSet::new())
}

/// [`state_findings`], with the names that the file lists as fixed: values that are given once.
pub fn state_findings_with(
    reactor: &str,
    sources: &[Source],
    handles: &BTreeSet<String>,
    fixed: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let ws = Workspace::of(sources);
    let mut walk = Walk {
        start: reactor,
        ws: &ws,
        handles,
        fixed,
        inside_fixed: 0,
        seen: BTreeSet::from([(reactor.to_owned(), false)]),
        found: BTreeMap::new(),
    };
    match ws.struct_fields(reactor) {
        Some(fields) => {
            walk.fields(&fields, reactor, &mut vec![reactor.to_owned()]);
            walk.found.extend(static_findings(reactor, sources));
        }
        None => {
            walk.found.insert(
                format!("{reactor}: type not found"),
                format!("no `struct {reactor}` in the workspace's sources"),
            );
        }
    }
    walk.found
}

/// A type of our own that the list names is a handle only if its own fields are handles too, and a fixed one only if nothing in it can
/// change: the findings for each such type.
pub fn listed_findings(sources: &[Source], handles: &BTreeSet<String>) -> BTreeMap<String, String> {
    listed_findings_with(sources, handles, &BTreeSet::new(), handles)
}

/// [`listed_findings`], with the names that the file lists as fixed, and `look_into`: the listed names of which a type of ours is looked
/// into (not a port, and not a type of the standard library, which the file names by its word).
pub fn listed_findings_with(
    sources: &[Source],
    handles: &BTreeSet<String>,
    fixed: &BTreeSet<String>,
    look_into: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let ws = Workspace::of(sources);
    let mut found = BTreeMap::new();
    for name in handles
        .iter()
        .chain(fixed)
        .filter(|n| look_into.contains(*n))
    {
        let Some(fields) = ws.struct_fields(name) else {
            continue;
        };
        let is_fixed = fixed.contains(name);
        // The type itself is not looked into as a handle: its fields are.
        let without: BTreeSet<String> = handles.iter().filter(|h| *h != name).cloned().collect();
        let others: BTreeSet<String> = fixed.iter().filter(|f| *f != name).cloned().collect();
        let mut walk = Walk {
            start: name,
            ws: &ws,
            handles: &without,
            fixed: &others,
            inside_fixed: usize::from(is_fixed),
            seen: BTreeSet::from([(name.clone(), is_fixed)]),
            found: BTreeMap::new(),
        };
        walk.fields(&fields, name, &mut vec![name.clone()]);
        found.extend(walk.found);
    }
    found
}

/// The directory of the crate that a source belongs to: its path up to `/src/`.
fn crate_of(path: &str) -> &str {
    path.split_once("/src/").map_or(path, |(dir, _)| dir)
}

/// The statics of the crate that defines `reactor` that are no constants: a `static mut`, and a static whose type is a lock, a cell, an
/// atomic, a channel or a notifier. Such a static is a memory that no field shows, and it lives as long as the process. A crate is the
/// reach of this look: a static elsewhere is the business of whoever holds it.
fn static_findings(reactor: &str, sources: &[Source]) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let Some(home) = sources
        .iter()
        .find(|s| struct_fields(&blank(&s.text), reactor).is_some())
        .map(|s| crate_of(&s.path))
    else {
        return found;
    };
    for source in sources.iter().filter(|s| crate_of(&s.path) == home) {
        let text = blank(&source.text);
        for at in word_positions(&text, "static") {
            // `&'static str` is a lifetime, not an item.
            if text[..at].ends_with('\'') {
                continue;
            }
            let rest = text[at + "static".len()..].trim_start();
            let (mutable, rest) = match rest.strip_prefix("mut ") {
                Some(after) => (true, after.trim_start()),
                None => (false, rest),
            };
            let Some((name, after)) = rest.split_once(':') else {
                continue;
            };
            let name = name.trim();
            if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let ty = after.split_once('=').map_or(after, |(ty, _)| ty);
            if mutable || words(ty).into_iter().any(changes) {
                found.insert(
                    format!("{reactor}: holds static {name} in {home}"),
                    format!(
                        "a reactor keeps nothing but handles; the static `{name}` of its crate can change, and no field of the reactor shows it"
                    ),
                );
            }
        }
    }
    found
}
