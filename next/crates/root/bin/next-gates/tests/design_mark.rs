//! Check 1, the design mark. The fixtures break it and are seen red; the real tree is held to its exceptions.

use std::collections::BTreeMap;

use next_gates::exceptions;

use next_gates::mark::{findings, is_approved, UNWRITTEN};
use next_gates::model::LINKED;
use next_gates::parts;
use next_gates::tree;

fn pages(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(part, text)| ((*part).to_owned(), (*text).to_owned()))
        .collect()
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_page_without_a_date_is_not_approved() {
    assert!(!is_approved("---\nprefix: A\n---\n# A\n"));
    assert!(!is_approved("---\napproved:\nprefix: A\n---\n# A\n"));
    assert!(!is_approved("---\napproved: yesterday\n---\n# A\n"));
    assert!(is_approved("---\napproved: 2026-12-29\n---\n# A\n"));
}

#[test]
fn a_page_that_says_it_is_unwritten_is_never_approved() {
    let text = format!(
        "---\napproved: 2026-12-29\n---\n# A\n{UNWRITTEN}; this page holds what is decided.\n"
    );
    assert!(!is_approved(&text));
}

#[test]
fn a_crate_of_a_part_without_a_mark_is_a_finding() {
    let table = parts::parse("crate | engine | motors\ncrate | cli | -\ncrate | gauge | dials\n");
    let pages = pages(&[
        ("motors", "---\nprefix: M\n---\n# M\n"),
        ("dials", "---\napproved: 2026-12-01\n---\n# D\n"),
    ]);
    let found = findings(&table, &pages, &names(&["engine", "cli", "gauge"]));
    assert_eq!(found.keys().collect::<Vec<_>>(), ["crate engine"]);
}

#[test]
fn a_crate_that_is_in_no_row_is_a_finding_and_so_is_a_row_without_a_crate() {
    let table = parts::parse("crate | ghost | motors\n");
    let found = findings(&table, &pages(&[]), &names(&["stray"]));
    assert!(found.contains_key("crate stray"));
    assert!(found.contains_key("crate ghost"));
}

#[test]
fn every_crate_of_the_tree_is_in_a_row_and_every_part_has_a_page() {
    let fs = tree::fs().expect("fs");
    let table = parts::parse(
        &fs.read_to_string(&tree::gate_file("parts.txt"))
            .expect("parts.txt"),
    );
    assert!(
        table.malformed.is_empty(),
        "malformed lines of parts.txt: {:?}",
        table.malformed
    );
    let pages = tree::pages(fs.as_ref()).expect("pages");
    let crates: Vec<String> = tree::crates(fs.as_ref())
        .expect("crates")
        .into_keys()
        .collect();
    for (name, part) in &table.crates {
        assert!(
            crates.contains(name),
            "parts.txt names {name}, which is no crate"
        );
        assert!(
            part == "-" || pages.contains_key(part),
            "parts.txt gives {name} the part {part}, which has no page"
        );
    }
    for name in &crates {
        assert!(
            table.crates.contains_key(name),
            "{name} is in no row of parts.txt"
        );
    }
}

#[test]
fn the_crates_that_the_checks_read_are_every_crate_that_declares_a_component() {
    let fs = tree::fs().expect("fs");
    let crates = tree::crates(fs.as_ref()).expect("crates");
    for (name, dir) in &crates {
        let declares = tree::declares_components(fs.as_ref(), dir).expect("protos");
        assert_eq!(
            declares,
            LINKED.contains(&name.as_str()),
            "{name}: model::LINKED and the protos disagree"
        );
    }
}

fn real_findings(fs: &dyn file_system::Fs) -> BTreeMap<String, String> {
    let table = parts::parse(
        &fs.read_to_string(&tree::gate_file("parts.txt"))
            .expect("parts.txt"),
    );
    let pages = tree::pages(fs).expect("pages");
    let crates: Vec<String> = tree::crates(fs).expect("crates").into_keys().collect();
    findings(&table, &pages, &crates)
}

#[test]
fn the_tree_holds_to_its_exceptions() {
    let fs = tree::fs().expect("fs");
    let found = real_findings(fs.as_ref());
    let text = fs
        .read_to_string(&tree::gate_file("design-mark.exceptions"))
        .unwrap_or_default();
    let wrong = exceptions::judge("design-mark", &found, &exceptions::parse(&text));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Writes next/gates/design-mark.exceptions afresh for a person to read: `just next-test -p next-gates --run-ignored only write_`.
#[test]
#[ignore = "writes next/gates/design-mark.exceptions"]
fn write_the_exceptions() {
    let fs = tree::fs().expect("fs");
    let found = real_findings(fs.as_ref());
    tree::write_gate_file(
        fs.as_ref(),
        "design-mark.exceptions",
        &exceptions::render("design-mark", &found),
    )
    .expect("write");
}
