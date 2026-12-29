//! The one shape of an item of a library, wherever it stands: in a list, in `role show`, in `profile show`
//! (`docs/intent/interfaces/interfaces-design.md`, "Items of a library"). A value of it holds names, places and ids and no text of an item
//! and no value of a secret; everything an author wrote in it (a name, a tag, a command line) is made harmless for a terminal.

use serde_json::{json, Value};
use worker_cli::plain;

/// Where an item comes from.
#[cfg(test)]
pub const SOURCES: [&str; 4] = ["project", "pulled", "builtin", "companion"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// `fragment`, `command`, `skill`, `server` or `hook`.
    pub kind: &'static str,
    pub name: String,
    pub bundle: String,
    /// What a command takes to name the item.
    pub reference: String,
    /// One of [`SOURCES`].
    pub source: &'static str,
    pub file: Option<String>,
    /// The id of its content; empty for what is not there.
    pub id: String,
    pub tags: Vec<String>,
    /// For a server and a hook: what is run on the machine, without the value of any secret.
    pub runs: Option<String>,
    /// In a role, a profile or a run: `given`, `left_out`, `held_back`, `not_carried`, `missing`.
    pub state: Option<&'static str>,
    pub why: Option<String>,
}

fn harmless(text: &str) -> Value {
    json!(plain::line(text))
}

impl Shown {
    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind,
            "name": harmless(&self.name),
            "bundle": harmless(&self.bundle),
            "reference": harmless(&self.reference),
            "source": self.source,
            "file": self.file.as_deref().map(harmless),
            "id": (!self.id.is_empty()).then_some(&self.id),
            "tags": self.tags.iter().map(|t| harmless(t)).collect::<Vec<_>>(),
            "runs": self.runs.as_deref().map(harmless),
            "state": self.state,
            "why": self.why.as_deref().map(harmless),
        })
    }

    /// The cells of a list: the item, where it is from, what it carries.
    pub fn cells(&self) -> Vec<String> {
        vec![
            plain::line(&self.name),
            plain::line(&self.bundle),
            self.source.to_owned(),
            plain::line(&self.tags.join(",")),
            self.file
                .as_deref()
                .map_or_else(|| "-".to_owned(), plain::line),
        ]
    }
}

/// The header of [`Shown::cells`].
pub const HEADER: [&str; 5] = ["NAME", "BUNDLE", "SOURCE", "TAGS", "FILE"];

/// The word of a source that the record of a run holds (`Item::source`: `project`, a remote's address, `companion NAME`, `profile`).
pub fn source_of_record(recorded: &str) -> &'static str {
    match recorded {
        "project" | "profile" => "project",
        other if other.starts_with("companion") => "companion",
        _ => "pulled",
    }
}

/// What a server or hook runs: its program and arguments as the author wrote them, or the address it reaches without a login in it. Never
/// a value of its environment or headers: those are not here to be shown. [inferred] An argument is shown as written, a reference to a
/// secret (`${secret:env.KEY}`) as the reference it is, never what it stands for.
pub fn runs_of(command: &str, args: &[String], url: &str) -> Option<String> {
    match (command.is_empty(), url.is_empty()) {
        (false, _) => Some(
            std::iter::once(command)
                .chain(args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        (true, false) => Some(bare_address(url)),
        (true, true) => None,
    }
}

/// An address without the login that may stand in it (`user:pass@`) and without a query or a fragment, which may carry a key.
pub fn bare_address(url: &str) -> String {
    let cut = url.split(['?', '#']).next().unwrap_or(url);
    match cut.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest
                .split_once('/')
                .map_or((rest, None), |(h, p)| (h, Some(p)));
            let host = host.rsplit('@').next().unwrap_or(host);
            match path {
                Some(path) => format!("{scheme}://{host}/{path}"),
                None => format!("{scheme}://{host}"),
            }
        }
        None => cut.to_owned(),
    }
}

#[cfg(test)]
#[path = "shape.test.rs"]
mod tests;
