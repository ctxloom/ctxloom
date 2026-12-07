//! `remotes.yaml`, schema 1: the repositories a project may draw bundles from,
//! which of them is the default, and the forges they resolve through (Go's
//! `remote.Registry`).
//!
//! Registering a remote is the trust act: its content reaches the assistant
//! because the project added it, and publishing to it needs no second
//! blessing. The registry records an address; it installs nothing and holds
//! no credential.
//!
//! The file is a person's to edit and commit. A key ctxloom does not manage
//! (a `note:`, a field of a remote it does not know) is the author's, so every
//! rewrite keeps it.

use std::any::Any;
use std::sync::OnceLock;

use coded_diagnostic::Report;
use library::config::value_ops;
use ply::{path, Graph, Path};
use tidemark::{Obj, Registry as Versions, Version};
use tidemark_files::{DocPath, Edit as FileEdit, Loader, Source, Value, Writer};
use tidemark_yaml::Yaml;

use crate::address::{same_repository, stored_url};
use crate::{stamp, DepsError};

/// The forges that need no `forges:` entry.
pub const BUILT_IN_FORGES: [&str; 2] = ["github", "git"];

/// The generation this build writes.
pub const VERSION: u32 = 2;

/// The oldest generation it reads.
pub const OLDEST: u32 = 1;

/// One registered remote.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Remote {
    pub name: String,
    /// The address, as it is fetched from.
    pub url: String,
    /// The forge label it is bound to; empty resolves by the URL's host.
    pub forge: String,
}

/// The fields of a remote an edit may change; none is unchanged. A forge of
/// `Some("")` is a value (resolve by host), not an omission.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Edit {
    pub name: Option<String>,
    pub url: Option<String>,
    pub forge: Option<String>,
}

/// What an edit did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edited {
    pub before: Remote,
    pub after: Remote,
    /// The fields that really moved, of `name`, `url`, `forge`.
    pub changed: Vec<&'static str>,
    /// A rename that carried the default with it.
    pub default_followed: bool,
}

/// One forge: how a remote bound to it is reached (Go's `ForgeConfig`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ForgeEntry {
    pub label: String,
    /// `github` or `git`; a configured forge that names no type is `git`.
    pub kind: String,
    /// The server it serves, by which a remote with no forge is matched.
    pub base_url: String,
    /// An explicit GitHub REST API endpoint (Enterprise); empty is the public
    /// one.
    pub api_url: String,
    /// The environment variable its token is read from; never the token.
    pub token_env: String,
}

/// `text`, the document of the file `path` at any generation this build
/// reads, carried to the current one and returned as the tree every other
/// read goes through (a forge is `{ base_url, use: KIND, KIND: {..} }`:
/// generation 1's `type` is its `use`, and the `api_url` and `token_env`
/// only a github forge has move into its `github` block).
///
/// # Errors
/// [`DepsError`] as [`Registry::decode`] refuses.
pub fn upcast(text: &str, path: &str) -> Result<Value, DepsError> {
    let source = Yaml::default()
        .read(&mut text.as_bytes())
        .map_err(|e| DepsError::Unreadable {
            path: path.to_string(),
            cause: Report::of(&e),
        })?;
    // No stamp is version 0, which the registry's oldest (1) refuses.
    let Generation2(doc) = stamp::migrated(
        versions(),
        text,
        source.tree().clone(),
        loaded,
        (path, KIND),
    )?;
    Ok(doc)
}

/// The registry: the document as read, so what is not ctxloom's survives.
#[derive(Clone, PartialEq, Debug)]
pub struct Registry {
    doc: Value,
}

impl Registry {
    /// A registry with nothing in it.
    pub fn empty() -> Registry {
        Registry {
            doc: Value::Map(Vec::new()),
        }
    }

    /// Read the registry `text` of the file `path`, at any generation this
    /// build reads. A generation it does not read (unstamped is 0) is
    /// refused, as is a forge of an unknown type and a remote without a
    /// `url`.
    pub fn decode(text: &str, path: &str) -> Result<Registry, DepsError> {
        let doc = upcast(text, path)?;
        check(&doc, path)?;
        Ok(Registry { doc })
    }

    /// The registry as it is written: the keys sorted, the stamp among them,
    /// as tidemark's YAML form writes a new document.
    pub fn encode(&self) -> String {
        let mut root: Vec<(String, Value)> = Vec::new();
        for (key, value) in self.entries() {
            let keep = match key.as_str() {
                "schema_version" => false,
                "remotes" | "forges" => matches!(value, Value::Map(m) if !m.is_empty()),
                "default" => value.text().is_some_and(|d| !d.is_empty()),
                _ => true,
            };
            if keep {
                root.push((key.clone(), sorted(key, value)));
            }
        }
        root.push(("schema_version".to_string(), Value::Int(i64::from(VERSION))));
        root.sort_by(|a, b| a.0.cmp(&b.0));
        let edits: Vec<FileEdit> = root
            .into_iter()
            .map(|(key, value)| FileEdit::Insert {
                path: DocPath::root().child_key(&key),
                value,
            })
            .collect();
        let mut out = Vec::new();
        let blank = Source::new(String::new(), Value::Map(Vec::new()));
        match Yaml::default().apply(&blank, &edits, &mut out) {
            Ok(()) => String::from_utf8(out).unwrap_or_default(),
            Err(e) => unreachable!("a mapping of plain keys is writable: {e}"),
        }
    }

    fn entries(&self) -> &[(String, Value)] {
        match &self.doc {
            Value::Map(entries) => entries,
            _ => &[],
        }
    }

    /// The document as a graph of one layer, for the reads that go through
    /// a `use:` selection.
    fn graph(&self) -> Graph {
        Graph::builder()
            .layer(KIND, self.doc.clone())
            .build()
            .unwrap_or_else(|e| unreachable!("a graph of one layer builds: {e}"))
    }

    fn section(&self, key: &str) -> &[(String, Value)] {
        match self.doc.entry(key) {
            Some(Value::Map(entries)) => entries,
            _ => &[],
        }
    }

    /// Every remote, by name.
    pub fn remotes(&self) -> Vec<Remote> {
        let mut all: Vec<Remote> = self
            .section("remotes")
            .iter()
            .map(|(name, entry)| remote_of(name, entry))
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }

    /// The remote named `name`.
    pub fn get(&self, name: &str) -> Option<Remote> {
        self.doc
            .entry("remotes")
            .and_then(|remotes| remotes.entry(name))
            .map(|entry| remote_of(name, entry))
    }

    /// The default remote's name; empty for none.
    pub fn default_name(&self) -> String {
        self.doc
            .entry("default")
            .and_then(Value::text)
            .unwrap_or_default()
    }

    /// The remote registered for the repository `url` names, in any spelling.
    pub fn lookup_url(&self, url: &str) -> Option<Remote> {
        self.remotes()
            .into_iter()
            .find(|remote| same_repository(&remote.url, url))
    }

    /// The forge labels there are: the built-in ones and the configured ones.
    pub fn forge_labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = BUILT_IN_FORGES.iter().map(|f| f.to_string()).collect();
        for (label, _) in self.section("forges") {
            if !labels.contains(label) {
                labels.push(label.clone());
            }
        }
        labels.sort();
        labels
    }

    /// Every forge there is, by label: the built-in ones, and the configured
    /// ones, which replace a built-in of the same label whole.
    pub fn forges(&self) -> Vec<ForgeEntry> {
        let configured = self.section("forges");
        let graph = self.graph();
        let text = |at: Path| {
            graph
                .get(&at)
                .and_then(|node| node.decode::<String>().ok())
                .unwrap_or_default()
        };
        let mut all: Vec<ForgeEntry> = BUILT_IN_FORGES
            .iter()
            .filter(|label| !configured.iter().any(|(key, _)| key == *label))
            .map(|label| ForgeEntry {
                label: label.to_string(),
                kind: label.to_string(),
                base_url: String::new(),
                api_url: String::new(),
                token_env: String::new(),
            })
            .collect();
        for (label, _) in configured {
            let kind = text(path!("forges.{label}.use"));
            all.push(ForgeEntry {
                label: label.clone(),
                kind: if kind.is_empty() {
                    "git".to_string()
                } else {
                    kind
                },
                base_url: text(path!("forges.{label}.base_url")),
                // what the selected variant's block says: only a github forge has these
                api_url: text(path!("forges.{label}.#used.api_url")),
                token_env: text(path!("forges.{label}.#used.token_env")),
            });
        }
        all.sort_by(|a, b| a.label.cmp(&b.label));
        all
    }

    /// Register `name` at `url` (as the caller resolved it), bound to
    /// `forge` (empty for none). A taken name, a repository another remote is
    /// registered for, an address naming no repository and an unknown forge
    /// are refused; nothing changes then.
    pub fn add(&mut self, name: &str, url: &str, forge: &str) -> Result<Remote, DepsError> {
        if self.get(name).is_some() {
            return Err(DepsError::RemoteExists {
                name: name.to_string(),
            });
        }
        let stored = stored_url(url)?;
        if let Some(existing) = self.lookup_url(&stored) {
            return Err(DepsError::SameRepository {
                existing: existing.name,
            });
        }
        self.check_forge(forge)?;
        let remote = Remote {
            name: name.to_string(),
            url: stored,
            forge: forge.to_string(),
        };
        self.remotes_mut()
            .push((name.to_string(), entry_of(&remote)));
        Ok(remote)
    }

    /// Change a remote in place. Everything is checked before anything
    /// changes; a rename carries the default.
    pub fn edit(&mut self, name: &str, edit: &Edit) -> Result<Edited, DepsError> {
        if edit.name.is_none() && edit.url.is_none() && edit.forge.is_none() {
            return Err(DepsError::NothingToEdit);
        }
        let before = self.get(name).ok_or_else(|| DepsError::RemoteNotFound {
            name: name.to_string(),
        })?;
        let mut after = before.clone();
        if let Some(new_name) = edit.name.as_deref().filter(|n| *n != name) {
            if new_name.is_empty() {
                return Err(DepsError::EmptyName);
            }
            if self.get(new_name).is_some() {
                return Err(DepsError::RemoteExists {
                    name: new_name.to_string(),
                });
            }
            after.name = new_name.to_string();
        }
        if let Some(url) = &edit.url {
            let stored = stored_url(url)?;
            if let Some(other) = self.lookup_url(&stored).filter(|r| r.name != name) {
                return Err(DepsError::SameRepository {
                    existing: other.name,
                });
            }
            after.url = stored;
        }
        if let Some(forge) = &edit.forge {
            self.check_forge(forge)?;
            after.forge.clone_from(forge);
        }
        let default_followed = after.name != before.name && self.default_name() == name;
        let remotes = self.remotes_mut();
        if let Some(slot) = remotes.iter_mut().find(|(key, _)| key == name) {
            *slot = (after.name.clone(), merged(&slot.1, &after));
        }
        if default_followed {
            value_ops::set(&mut self.doc, "default", Value::Str(after.name.clone()));
        }
        let changed = [
            ("name", before.name != after.name),
            ("url", before.url != after.url),
            ("forge", before.forge != after.forge),
        ]
        .into_iter()
        .filter_map(|(field, moved)| moved.then_some(field))
        .collect();
        Ok(Edited {
            before,
            after,
            changed,
            default_followed,
        })
    }

    /// Unregister `name`; the content already pulled from it is untouched.
    pub fn remove(&mut self, name: &str) -> Result<Remote, DepsError> {
        let removed = self.get(name).ok_or_else(|| DepsError::RemoteNotFound {
            name: name.to_string(),
        })?;
        self.remotes_mut().retain(|(key, _)| key != name);
        if self.default_name() == name {
            value_ops::remove(&mut self.doc, "default");
        }
        Ok(removed)
    }

    /// Make `name` the default; none clears it.
    pub fn set_default(&mut self, name: Option<&str>) -> Result<(), DepsError> {
        match name {
            None => {
                value_ops::remove(&mut self.doc, "default");
            }
            Some(name) => {
                if self.get(name).is_none() {
                    return Err(DepsError::RemoteNotFound {
                        name: name.to_string(),
                    });
                }
                value_ops::set(&mut self.doc, "default", Value::Str(name.to_string()));
            }
        }
        Ok(())
    }

    /// A forge label that is empty (resolve by host), built in or configured.
    fn check_forge(&self, label: &str) -> Result<(), DepsError> {
        if label.is_empty() || self.forge_labels().iter().any(|known| known == label) {
            return Ok(());
        }
        Err(DepsError::UnknownForge {
            label: label.to_string(),
        })
    }

    /// The `remotes` mapping's entries, made if need be.
    fn remotes_mut(&mut self) -> &mut Vec<(String, Value)> {
        if !matches!(self.doc.entry("remotes"), Some(Value::Map(_))) {
            value_ops::set(&mut self.doc, "remotes", Value::Map(Vec::new()));
        }
        match value_ops::entry_mut(&mut self.doc, "remotes") {
            Some(Value::Map(entries)) => entries,
            _ => unreachable!("made a mapping just above"),
        }
    }
}

/// What the registry's kind is called in an error.
const KIND: &str = "remotes";

/// The generations this build reads, one type each: the document at
/// generation 1, where a forge is `{ type, base_url, api_url, token_env }`,
/// and at generation 2, where it is `{ use: KIND, base_url, KIND: {..} }`.
#[derive(Clone, PartialEq, Debug)]
struct Generation1(Value);

#[derive(Clone, PartialEq, Debug)]
struct Generation2(Value);

/// The keys only a github forge has, which generation 2 keeps in its `github`
/// block.
const GITHUB_KEYS: [&str; 2] = ["api_url", "token_env"];

/// 1 to 2: a forge's `type` is its `use` (a forge naming none is `git`, as it
/// was read), and its github-only keys move into the `github` block. Every
/// other key, a forge's and a remote's, stays where it was with its type; a
/// `type` of another shape is left as written for the strict check to refuse
/// in its own words.
impl From<Generation1> for Generation2 {
    fn from(Generation1(mut doc): Generation1) -> Generation2 {
        if let Some(Value::Map(forges)) = value_ops::entry_mut(&mut doc, "forges") {
            for (_, forge) in forges.iter_mut() {
                lift_forge(forge);
            }
        }
        value_ops::set(&mut doc, "schema_version", Value::Int(2));
        Generation2(doc)
    }
}

fn lift_forge(forge: &mut Value) {
    let Value::Map(entries) = forge else { return };
    let kind = match entries.iter().find(|(key, _)| key == "type") {
        None | Some((_, Value::Null)) => "git".to_string(),
        Some((_, Value::Str(kind))) if kind.is_empty() => "git".to_string(),
        Some((_, Value::Str(kind))) => kind.clone(),
        Some(_) => return,
    };
    let mut github: Vec<(String, Value)> = Vec::new();
    let mut rest: Vec<(String, Value)> = Vec::new();
    for (key, value) in entries.drain(..) {
        if key == "type" {
            continue;
        }
        if GITHUB_KEYS.contains(&key.as_str()) {
            github.push((key, value));
        } else {
            rest.push((key, value));
        }
    }
    entries.push(("use".to_string(), Value::Str(kind)));
    entries.extend(rest);
    if !github.is_empty() {
        entries.push(("github".to_string(), Value::Map(github)));
    }
}

/// The versions this build reads: [`OLDEST`] to [`VERSION`].
fn versions() -> &'static Versions<Generation2> {
    static VERSIONS: OnceLock<Versions<Generation2>> = OnceLock::new();
    VERSIONS.get_or_init(|| {
        Versions::<Generation2>::builder(OLDEST, VERSION)
            .forward::<Generation1, Generation2>(1)
            .build()
            .unwrap_or_else(|e| panic!("the remotes' generations do not chain: {e:?}"))
    })
}

/// `doc` as the generation `found`.
fn loaded(doc: Value, found: Version) -> Obj {
    match found {
        1 => Box::new(Generation1(doc)) as Box<dyn Any>,
        _ => Box::new(Generation2(doc)),
    }
}

fn remote_of(name: &str, entry: &Value) -> Remote {
    let text = |key: &str| entry.entry(key).and_then(Value::text).unwrap_or_default();
    Remote {
        name: name.to_string(),
        url: text("url"),
        forge: text("forge"),
    }
}

/// A new remote's entry: its address, and its forge when it has one.
fn entry_of(remote: &Remote) -> Value {
    merged(&Value::Map(Vec::new()), remote)
}

/// `entry` with the remote's address and forge set, and every other key it
/// had (the author's) kept where it was.
fn merged(entry: &Value, remote: &Remote) -> Value {
    let mut entry = entry.clone();
    if !matches!(entry, Value::Map(_)) {
        entry = Value::Map(Vec::new());
    }
    value_ops::set(&mut entry, "url", Value::Str(remote.url.clone()));
    if remote.forge.is_empty() {
        value_ops::remove(&mut entry, "forge");
    } else {
        value_ops::set(&mut entry, "forge", Value::Str(remote.forge.clone()));
    }
    entry
}

/// `value` with the entries of the maps that are ctxloom's sorted by key.
fn sorted(key: &str, value: &Value) -> Value {
    match (key, value) {
        ("remotes" | "forges", Value::Map(entries)) => {
            let mut entries = entries.clone();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Map(entries)
        }
        _ => value.clone(),
    }
}

/// The shape of a registry that was read: every part is what it should be.
fn check(doc: &Value, path: &str) -> Result<(), DepsError> {
    let bad = |key: &str, detail: &str| DepsError::BadShape {
        path: path.to_string(),
        key: key.to_string(),
        detail: detail.to_string(),
    };
    let scalar = |value: &Value| !matches!(value, Value::Null | Value::Seq(_) | Value::Map(_));
    match doc.entry("remotes") {
        None | Some(Value::Null) => {}
        Some(Value::Map(remotes)) => {
            for (name, entry) in remotes {
                let key = format!("remotes.{name}");
                if !matches!(entry, Value::Map(_)) {
                    return Err(bad(&key, "expected a mapping with a url"));
                }
                match entry.entry("url") {
                    Some(url) if scalar(url) && url.text().is_some_and(|t| !t.is_empty()) => {}
                    _ => {
                        return Err(bad(
                            &format!("{key}.url"),
                            "expected the repository's address",
                        ))
                    }
                }
                if !entry
                    .entry("forge")
                    .is_none_or(|forge| matches!(forge, Value::Null) || scalar(forge))
                {
                    return Err(bad(&format!("{key}.forge"), "expected a forge label"));
                }
            }
        }
        Some(_) => return Err(bad("remotes", "expected a mapping")),
    }
    match doc.entry("forges") {
        None | Some(Value::Null) => {}
        Some(Value::Map(forges)) => {
            for (label, forge) in forges {
                if !matches!(forge, Value::Map(_)) {
                    return Err(bad(&format!("forges.{label}"), "expected a mapping"));
                }
                // a generation 1 `type` of another shape than a name is left
                // where it was by the upcaster
                if forge
                    .entry("type")
                    .is_some_and(|kind| !matches!(kind, Value::Null) && !scalar(kind))
                {
                    return Err(bad(&format!("forges.{label}.type"), "expected a name"));
                }
                match forge.entry("use") {
                    None | Some(Value::Null) => {}
                    Some(kind) if scalar(kind) => {
                        let kind = kind.text().unwrap_or_default();
                        if !(kind.is_empty() || BUILT_IN_FORGES.contains(&kind.as_str())) {
                            return Err(DepsError::ForgeType {
                                forge: label.clone(),
                                found: kind,
                            });
                        }
                    }
                    Some(_) => return Err(bad(&format!("forges.{label}.use"), "expected a name")),
                }
            }
        }
        Some(_) => return Err(bad("forges", "expected a mapping")),
    }
    if !doc
        .entry("default")
        .is_none_or(|default| matches!(default, Value::Null) || scalar(default))
    {
        return Err(bad("default", "expected a remote's name"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "registry.test.rs"]
mod tests;

#[cfg(test)]
#[path = "registry.forges.test.rs"]
mod forges_tests;
