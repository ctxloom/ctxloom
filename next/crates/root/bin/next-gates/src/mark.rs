//! Check 1, the design mark: each page `docs/intent/<part>/<part>-design.md` has `approved: <date>` in its front matter, and a crate that
//! builds a part whose page has none is a finding, unless it is an exception. Only the owner writes a mark.

use std::collections::BTreeMap;

use crate::markdown::front_matter;
use crate::parts::Parts;

/// What a page says while its design is not written: it can never count as approved.
pub const UNWRITTEN: &str = "The design is still to be written";

/// Whether the page carries a mark that counts: `approved:` with a date (`YYYY-MM-DD`), and a text that is a design.
pub fn is_approved(page: &str) -> bool {
    let dated = front_matter(page, "approved").is_some_and(|value| is_date(&value));
    dated && !page.contains(UNWRITTEN)
}

fn is_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(at, byte)| match at {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// The findings, by key (`crate <name>`) with what is wrong. `pages` holds the text of each part's page; `crates` are the names of the
/// crates of the workspace.
pub fn findings(
    parts: &Parts,
    pages: &BTreeMap<String, String>,
    crates: &[String],
) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for name in crates {
        let Some(part) = parts.crates.get(name) else {
            found.insert(
                format!("crate {name}"),
                "is in no row of parts.txt: say which part it builds, or `-`".to_owned(),
            );
            continue;
        };
        if part == "-" {
            continue;
        }
        let why = match pages.get(part) {
            None => format!("builds the part `{part}`, which has no design page"),
            Some(page) if page.contains(UNWRITTEN) => {
                format!("builds the part `{part}`, whose design is still to be written")
            }
            Some(page) if !is_approved(page) => {
                format!("builds the part `{part}`, whose design has no `approved:` date")
            }
            Some(_) => continue,
        };
        found.insert(format!("crate {name}"), why);
    }
    for name in parts.crates.keys().filter(|name| !crates.contains(name)) {
        found.insert(
            format!("crate {name}"),
            "is in parts.txt and is no crate of the workspace".to_owned(),
        );
    }
    found
}
