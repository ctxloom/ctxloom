//! `version`: the program's version and the number of the form of its JSON, which a reader (the editor's extension, a script) checks before
//! it reads anything else.

use serde_json::json;

/// The number of the form of everything this program prints as JSON. [inferred] It is one number for the whole of it, and it goes up when a
/// name of a field goes, a field changes its meaning or its kind, or a form of a time changes; a field that is new does not move it.
/// 1: every time is a text in RFC 3339 in UTC (`2026-12-26T18:42:00Z`), and the items of a library have the one shape of
/// `docs/intent/interfaces/interfaces-design.md`.
pub const FORM: u32 = 1;

/// What `version` prints: JSON for a reader, one line for a person.
pub fn say(json: bool) -> String {
    let version = env!("CARGO_PKG_VERSION");
    match json {
        true => format!("{}\n", json!({ "version": version, "form": FORM })),
        false => format!("ctxloom-next {version} (form {FORM})\n"),
    }
}

#[cfg(test)]
#[path = "version.test.rs"]
mod tests;
