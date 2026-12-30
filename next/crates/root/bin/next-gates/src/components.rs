//! Check 3, the components: every policy, reactor and projector of the code stands on a page, and every one on a page is in the code;
//! every reactor row of a page has its defence (what a second asking, or a kill, does) filled in.
//!
//! A name of the code (`reactor-post-to-run`) and a name of a page (`PostToRun`, `worker-folders`) are the same when they are the same
//! letters and digits with the prefix `policy-`, `reactor-` or `projector-` taken off. No name of a page or of the code is known here.

use std::collections::BTreeMap;

use crate::markdown::{name_of, tables};
use crate::model::{ComponentKind, Model};

/// A component as a page names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: ComponentKind,
    pub name: String,
    /// The defence cell of a reactor row, when the table has one; `None` for a table that has no such column.
    pub defence: Option<String>,
    pub has_defence_column: bool,
}

/// The rows of the tables whose first header cell is `Policy`, `Reactor` or `Projection`, a row with an empty first cell belonging to
/// the one above (not a row of its own).
pub fn rows(page: &str) -> Vec<Row> {
    let mut found = Vec::new();
    for table in tables(page) {
        let kind = [
            ("policy", ComponentKind::Policy),
            ("reactor", ComponentKind::Reactor),
            ("projection", ComponentKind::Projector),
        ]
        .into_iter()
        .find(|(word, _)| table.starts_with(word))
        .map(|(_, kind)| kind);
        let Some(kind) = kind else { continue };
        let defence = table.column("twice").or_else(|| table.column("killed"));
        for row in table.rows.iter().filter(|row| !row[0].is_empty()) {
            found.push(Row {
                kind,
                name: name_of(&row[0]),
                defence: defence.map(|at| row[at].clone()),
                has_defence_column: defence.is_some(),
            });
        }
    }
    found
}

/// A name as it is compared: letters and digits, in lower case, without the prefix of a kind.
pub fn normal(name: &str) -> String {
    let name = ["policy-", "reactor-", "projector-"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name);
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn filled(defence: &str) -> bool {
    let bare = defence
        .trim()
        .trim_matches(|c: char| c == '-' || c == '.' || c.is_whitespace());
    !bare.is_empty() && !bare.eq_ignore_ascii_case("todo") && !bare.eq_ignore_ascii_case("tbd")
}

/// The findings, by key with what is wrong. `pages` holds the text of each part's page.
pub fn findings(pages: &BTreeMap<String, String>, model: &Model) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut on_pages: Vec<(String, Row)> = Vec::new();
    for (part, text) in pages {
        on_pages.extend(rows(text).into_iter().map(|row| (part.clone(), row)));
    }
    for (part, row) in &on_pages {
        let key = format!("{part}: {} {}", row.kind.word(), row.name);
        let there = model
            .components
            .iter()
            .find(|c| normal(&c.name) == normal(&row.name));
        match there {
            None => {
                found.insert(
                    format!("{key}: not in the code"),
                    "the page has it, the protos declare no such component".to_owned(),
                );
            }
            Some(component) if component.kind != row.kind => {
                found.insert(
                    format!("{key}: is a {} in the code", component.kind.word()),
                    "the kind differs".to_owned(),
                );
            }
            Some(_) => {}
        }
        if row.kind == ComponentKind::Reactor && !row.defence.as_deref().is_some_and(filled) {
            let why = if row.has_defence_column {
                "its defence cell is empty"
            } else {
                "its table has no defence column"
            };
            found.insert(format!("{key}: no defence"), why.to_owned());
        }
    }
    for component in &model.components {
        let stands = on_pages
            .iter()
            .any(|(_, row)| normal(&row.name) == normal(&component.name));
        if !stands {
            found.insert(
                format!(
                    "code: {} {}: on no page",
                    component.kind.word(),
                    component.name
                ),
                format!(
                    "declared in `{}`, and no table of any page names it",
                    component.krate
                ),
            );
        }
    }
    found
}
