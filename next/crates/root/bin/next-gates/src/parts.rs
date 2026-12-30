//! The table beside the checks: which part of docs/intent each crate of this workspace builds, which page holds each domain, and which
//! crate's generated descriptors say what the domain's protos hold. It is `next/gates/parts.txt`.
//!
//! Lines (`#` starts a comment):
//! - `crate | <name> | <part>`: the crate builds that part (`docs/intent/<part>/<part>-design.md`), or `-` when it belongs to none (a
//!   program that composes parts, test code).
//! - `domain | <part> | <aggregate> | <crate>`: the page of the part tabulates the domain `<aggregate>`, which `<crate>` generates
//!   (`-` when no crate builds it yet).

use std::collections::BTreeMap;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub crates: BTreeMap<String, String>,
    pub domains: Vec<Domain>,
    pub malformed: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Domain {
    pub part: String,
    pub aggregate: String,
    pub krate: Option<String>,
}

pub fn parse(text: &str) -> Parts {
    let mut parts = Parts::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        match fields.as_slice() {
            ["crate", name, part] if !name.is_empty() && !part.is_empty() => {
                if parts
                    .crates
                    .insert((*name).to_owned(), (*part).to_owned())
                    .is_some()
                {
                    parts.malformed.push(line.to_owned());
                }
            }
            ["domain", part, aggregate, krate] if !part.is_empty() && !aggregate.is_empty() => {
                parts.domains.push(Domain {
                    part: (*part).to_owned(),
                    aggregate: (*aggregate).to_owned(),
                    krate: Some((*krate).to_owned()).filter(|k| !k.is_empty() && *k != "-"),
                });
            }
            _ => parts.malformed.push(line.to_owned()),
        }
    }
    parts
}
