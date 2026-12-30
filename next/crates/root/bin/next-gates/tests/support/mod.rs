//! What the tests of the checks share: the pages and the model of the real tree, and judging or writing a check's exceptions.

#![allow(dead_code)]

use std::collections::BTreeMap;

use next_gates::exceptions;
use next_gates::tree;

/// Fails, with every wrong thing listed, unless `found` is let through by `next/gates/<check>.exceptions` and by nothing else.
pub fn hold(check: &str, found: &BTreeMap<String, String>) {
    let fs = tree::fs().expect("fs");
    let text = fs
        .read_to_string(&tree::gate_file(&format!("{check}.exceptions")))
        .unwrap_or_default();
    let wrong = exceptions::judge(check, found, &exceptions::parse(&text));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Writes `next/gates/<check>.exceptions` afresh from `found`.
pub fn write(check: &str, found: &BTreeMap<String, String>) {
    let fs = tree::fs().expect("fs");
    tree::write_gate_file(
        fs.as_ref(),
        &format!("{check}.exceptions"),
        &exceptions::render(check, found),
    )
    .expect("write");
}

pub fn pages(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(part, text)| ((*part).to_owned(), (*text).to_owned()))
        .collect()
}

pub fn real_pages() -> BTreeMap<String, String> {
    let fs = tree::fs().expect("fs");
    tree::pages(fs.as_ref()).expect("pages")
}

pub fn real_parts() -> next_gates::parts::Parts {
    let fs = tree::fs().expect("fs");
    next_gates::parts::parse(
        &fs.read_to_string(&tree::gate_file("parts.txt"))
            .expect("parts.txt"),
    )
}
