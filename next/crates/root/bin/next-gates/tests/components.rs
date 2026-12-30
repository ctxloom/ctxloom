//! Check 3, the components: the code's policies, reactors and projectors against the pages' tables, and the defence of each reactor row.
//! The fixtures break it and are seen red; the real tree is held to its exceptions.

mod support;

use std::collections::BTreeMap;

use next_gates::components::{findings, normal, rows};
use next_gates::model::{linked, Component, ComponentKind, Model};

const PAGE: &str = "
### What goes out
| Policy | Event here | becomes | in |
|---|---|---|---|
| `ToHall` | Knocked | command OpenDoor | door |
| | Slammed | fact RecordKnock | door |

### Reactors
| Reactor | On | Does outside | Why not | Asked twice, or killed |
|---|---|---|---|---|
| `door-closer` | Slammed | shuts it | a door | shut twice is shut |
| `bell-ringer` | Knocked | rings | a bell | |

### Lists
| Projection | Folds | Shows |
|---|---|---|
| `visitor-list` | Knocked | who came |
";

fn component(name: &str, kind: ComponentKind) -> Component {
    Component {
        krate: "hall".into(),
        name: name.into(),
        kind,
    }
}

fn model(list: &[(&str, ComponentKind)]) -> Model {
    Model {
        aggregates: Vec::new(),
        components: list
            .iter()
            .map(|(name, kind)| component(name, *kind))
            .collect(),
    }
}

fn run(list: &[(&str, ComponentKind)]) -> BTreeMap<String, String> {
    findings(&support::pages(&[("hall", PAGE)]), &model(list))
}

const ALL: [(&str, ComponentKind); 4] = [
    ("policy-to-hall", ComponentKind::Policy),
    ("reactor-door-closer", ComponentKind::Reactor),
    ("reactor-bell-ringer", ComponentKind::Reactor),
    ("projector-visitor-list", ComponentKind::Projector),
];

#[test]
fn the_rows_are_read_by_their_headers_and_a_blank_row_is_the_one_above() {
    let found = rows(PAGE);
    let names: Vec<_> = found.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(
        names,
        ["ToHall", "door-closer", "bell-ringer", "visitor-list"]
    );
}

#[test]
fn names_are_the_same_without_their_prefix_and_marks() {
    assert_eq!(normal("reactor-post-to-run"), normal("PostToRun"));
    assert_eq!(normal("projector-worker-list"), normal("worker-list"));
    assert_ne!(normal("policy-to-run"), normal("policy-to-worker"));
}

#[test]
fn a_page_and_code_that_agree_have_only_the_defence_to_fill() {
    let found = run(&ALL);
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        ["hall: reactor bell-ringer: no defence"],
        "{found:#?}"
    );
}

#[test]
fn a_component_of_the_code_that_stands_on_no_page_is_a_finding() {
    let mut all = ALL.to_vec();
    all.push(("reactor-stray", ComponentKind::Reactor));
    assert!(run(&all).contains_key("code: reactor reactor-stray: on no page"));
}

#[test]
fn a_row_of_a_page_that_is_not_in_the_code_is_a_finding() {
    let found = run(&ALL[..3]);
    assert!(
        found.contains_key("hall: projector visitor-list: not in the code"),
        "{found:#?}"
    );
}

#[test]
fn a_kind_that_differs_is_a_finding() {
    let mut all = ALL.to_vec();
    all[3] = ("reactor-visitor-list", ComponentKind::Reactor);
    assert!(run(&all).contains_key("hall: projector visitor-list: is a reactor in the code"));
}

#[test]
fn a_reactor_table_without_a_defence_column_is_a_finding() {
    let page = PAGE
        .replace(" | Asked twice, or killed |", " |")
        .replace("|---|---|---|---|---|", "|---|---|---|---|")
        .replace(" | shut twice is shut |", " |")
        .replace(" | |\n", " |\n");
    let found = findings(&support::pages(&[("hall", &page)]), &model(&ALL));
    assert!(
        found
            .get("hall: reactor door-closer: no defence")
            .is_some_and(|why| why.contains("no defence column")),
        "{found:#?}"
    );
}

fn real() -> BTreeMap<String, String> {
    findings(&support::real_pages(), &linked().expect("descriptors"))
}

#[test]
fn the_real_pages_have_reactor_rows() {
    let pages = support::real_pages();
    let reactors = rows(&pages["workers"])
        .into_iter()
        .filter(|row| row.kind == ComponentKind::Reactor)
        .count();
    assert!(reactors > 0);
}

#[test]
fn the_tree_holds_to_its_exceptions() {
    support::hold("components", &real());
}

/// Writes next/gates/components.exceptions afresh for a person to read.
#[test]
#[ignore = "writes next/gates/components.exceptions"]
fn write_the_exceptions() {
    support::write("components", &real());
}
