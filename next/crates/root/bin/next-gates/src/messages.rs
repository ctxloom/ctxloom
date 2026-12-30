//! Check 2, the messages: the commands, facts and events in the tables of a page, compared with the protos' descriptors both ways (names,
//! kind, which events a command or fact may record), and the pages inside themselves (every event recorded by something, every row that
//! goes out arriving at a command or fact that exists).

use std::collections::{BTreeMap, BTreeSet};

use crate::markdown::{bold_names, camel_words, tables, Table};
use crate::model::{Aggregate, Model};
use crate::parts::{Domain, Parts};

/// The kind of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Command,
    Fact,
    Event,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Fact => "fact",
            Self::Event => "event",
        }
    }
}

/// A row of a table of messages: the names set in bold in its first cell (none for a row that names no message), and the events that
/// its `Records` cell names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub names: Vec<String>,
    pub records: BTreeSet<String>,
}

/// What a page tabulates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tabulated {
    pub commands: Vec<Row>,
    pub facts: Vec<Row>,
    pub events: Vec<Row>,
}

impl Tabulated {
    fn rows(&self, kind: Kind) -> &[Row] {
        match kind {
            Kind::Command => &self.commands,
            Kind::Fact => &self.facts,
            Kind::Event => &self.events,
        }
    }

    /// Every name of that kind.
    pub fn names(&self, kind: Kind) -> BTreeSet<String> {
        (self.rows(kind).iter())
            .flat_map(|row| row.names.iter().cloned())
            .collect()
    }

    /// Every event that a command or a fact of the page records.
    fn recorded(&self) -> BTreeSet<String> {
        (self.commands.iter().chain(&self.facts))
            .flat_map(|row| row.records.iter().cloned())
            .collect()
    }
}

/// The events that a cell records: the words that are camel case, and the words that are events of the page's own table (a plain word
/// such as `Knocked` cannot be told from the start of a sentence by its shape).
fn recorded_in(cell: &str, events: &BTreeSet<String>) -> BTreeSet<String> {
    let plain = cell
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| events.contains(*word))
        .map(str::to_owned);
    camel_words(cell).into_iter().chain(plain).collect()
}

fn rows_of(table: &Table, events: &BTreeSet<String>) -> Vec<Row> {
    let records = table.column("records");
    (table.rows.iter())
        .map(|row| Row {
            names: bold_names(&row[0]),
            records: records
                .map(|at| recorded_in(&row[at], events))
                .unwrap_or_default(),
        })
        .collect()
}

/// The tables of a page whose first header cell is `Command`, `Fact` or `Event`.
pub fn tabulated(page: &str) -> Tabulated {
    let all = tables(page);
    let mut found = Tabulated::default();
    for table in all.iter().filter(|table| table.starts_with("event")) {
        found.events.extend(rows_of(table, &BTreeSet::new()));
    }
    let events = found.names(Kind::Event);
    for table in &all {
        if table.starts_with("command") {
            found.commands.extend(rows_of(table, &events));
        } else if table.starts_with("fact") {
            found.facts.extend(rows_of(table, &events));
        }
    }
    found
}

/// A row that goes out: the policy it belongs to, and what it becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    pub policy: String,
    pub becomes: Vec<(Kind, String)>,
}

/// The rows of the tables whose first header cell is `Policy` and that have a `becomes` column, each with the commands and facts its
/// `becomes` cell names (the words after `command` or `fact`, in camel case).
pub fn outgoing(page: &str) -> Vec<Outgoing> {
    let mut found = Vec::new();
    for table in tables(page)
        .iter()
        .filter(|table| table.starts_with("policy"))
    {
        let Some(becomes) = table.column("becomes") else {
            continue;
        };
        let mut policy = String::new();
        for row in &table.rows {
            if !row[0].is_empty() {
                policy = crate::markdown::name_of(&row[0]);
            }
            found.push(Outgoing {
                policy: policy.clone(),
                becomes: targets(&row[becomes]),
            });
        }
    }
    found
}

fn targets(cell: &str) -> Vec<(Kind, String)> {
    let mut mode = None;
    let mut found = Vec::new();
    for word in cell.split(|c: char| !c.is_ascii_alphanumeric()) {
        match word {
            "command" => mode = Some(Kind::Command),
            "fact" => mode = Some(Kind::Fact),
            _ => {
                if let (Some(kind), true) = (mode, !camel_words(word).is_empty()) {
                    found.push((kind, word.to_owned()));
                }
            }
        }
    }
    found
}

type Found = BTreeMap<String, String>;

fn note(found: &mut Found, key: String, why: impl Into<String>) {
    found.insert(key, why.into());
}

/// Inside one page: every event of its table recorded by a command or a fact of it, and every event that a row records an event of the
/// table.
fn inside(part: &str, page: &Tabulated, found: &mut Found) {
    let recorded = page.recorded();
    let events = page.names(Kind::Event);
    for event in events.difference(&recorded) {
        note(
            found,
            format!("{part}: event {event}: recorded by nothing"),
            "no command and no fact of the page records it",
        );
    }
    for named in recorded.difference(&events) {
        note(
            found,
            format!("{part}: records {named}: no such event"),
            "a row records it, and the Events table of the page has no such event",
        );
    }
}

/// The kind that the page's own domain has for `name` in the protos.
fn proto_kind(aggregate: &Aggregate, name: &str) -> Option<Kind> {
    if aggregate.commands.contains_key(name) {
        Some(Kind::Command)
    } else if aggregate.facts.contains_key(name) {
        Some(Kind::Fact)
    } else if aggregate.events.contains(name) {
        Some(Kind::Event)
    } else {
        None
    }
}

fn emits(aggregate: &Aggregate, kind: Kind, name: &str) -> BTreeSet<String> {
    match kind {
        Kind::Command => aggregate.commands.get(name),
        Kind::Fact => aggregate.facts.get(name),
        Kind::Event => None,
    }
    .cloned()
    .unwrap_or_default()
}

/// The page's names against the protos' of one domain, both ways.
fn against(part: &str, page: &Tabulated, aggregate: Option<&Aggregate>, found: &mut Found) {
    for kind in [Kind::Command, Kind::Fact, Kind::Event] {
        for name in page.names(kind) {
            let key = format!("{part}: {} {name}", kind.word());
            match aggregate.and_then(|aggregate| proto_kind(aggregate, &name)) {
                None => note(
                    found,
                    format!("{key}: not in the protos"),
                    "the page has it, the descriptors do not",
                ),
                Some(there) if there != kind => note(
                    found,
                    format!("{key}: is a {} in the protos", there.word()),
                    "the kind differs",
                ),
                Some(_) => {}
            }
        }
    }
    let Some(aggregate) = aggregate else { return };
    proto_only(part, page, aggregate, found);
    for kind in [Kind::Command, Kind::Fact] {
        for row in page.rows(kind) {
            records(part, kind, row, aggregate, found);
        }
    }
}

fn proto_only(part: &str, page: &Tabulated, aggregate: &Aggregate, found: &mut Found) {
    let all = [
        (
            Kind::Command,
            aggregate.commands.keys().cloned().collect::<BTreeSet<_>>(),
        ),
        (Kind::Fact, aggregate.facts.keys().cloned().collect()),
        (Kind::Event, aggregate.events.clone()),
    ];
    for (kind, names) in all {
        let on_page: BTreeSet<String> = [Kind::Command, Kind::Fact, Kind::Event]
            .iter()
            .flat_map(|kind| page.names(*kind))
            .collect();
        for name in names.difference(&on_page) {
            note(
                found,
                format!("{part}: {} {name}: not on the page", kind.word()),
                "the descriptors have it, the page does not",
            );
        }
    }
}

/// A row's events against what the descriptors say its names record (the union, for a row of several names).
fn records(part: &str, kind: Kind, row: &Row, aggregate: &Aggregate, found: &mut Found) {
    let known: Vec<&String> = (row.names.iter())
        .filter(|name| proto_kind(aggregate, name) == Some(kind))
        .collect();
    if known.is_empty() || known.len() != row.names.len() {
        return;
    }
    let there: BTreeSet<String> = known
        .iter()
        .flat_map(|name| emits(aggregate, kind, name))
        .collect();
    if there != row.records {
        let key = format!("{part}: {} {}: records", kind.word(), row.names.join(", "));
        let only = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
            a.difference(b).cloned().collect::<Vec<_>>().join(" ")
        };
        note(
            found,
            key,
            format!(
                "the page records [{}] more, the descriptors [{}] more",
                only(&row.records, &there),
                only(&there, &row.records)
            ),
        );
    }
}

/// Every row that goes out, against the commands and facts that any page tabulates.
fn arrivals(part: &str, page: &str, known: &Tabulated, found: &mut Found) {
    for out in outgoing(page) {
        for (kind, name) in out.becomes {
            if !known.names(kind).contains(&name) {
                note(
                    found,
                    format!(
                        "{part}: policy {} becomes {} {name}: no such {} on any page",
                        out.policy,
                        kind.word(),
                        kind.word()
                    ),
                    "the row arrives nowhere",
                );
            }
        }
    }
}

/// The findings of the check, by key with what is wrong. `pages` holds the text of each part's page.
pub fn findings(parts: &Parts, pages: &BTreeMap<String, String>, model: &Model) -> Found {
    let mut found = Found::new();
    let mut known = Tabulated::default();
    let mut tabulated_pages = Vec::new();
    for domain in &parts.domains {
        let Some(text) = pages.get(&domain.part) else {
            note(
                &mut found,
                format!("{}: page", domain.part),
                "the part has no design page",
            );
            continue;
        };
        let page = tabulated(text);
        known.commands.extend(page.commands.clone());
        known.facts.extend(page.facts.clone());
        tabulated_pages.push((domain, text, page));
    }
    for (domain, text, page) in &tabulated_pages {
        inside(&domain.part, page, &mut found);
        against(&domain.part, page, aggregate_of(domain, model), &mut found);
        arrivals(&domain.part, text, &known, &mut found);
    }
    found
}

fn aggregate_of<'a>(domain: &Domain, model: &'a Model) -> Option<&'a Aggregate> {
    let krate = domain.krate.as_deref()?;
    (model.aggregates.iter())
        .find(|aggregate| aggregate.krate == krate && aggregate.name == domain.aggregate)
}
