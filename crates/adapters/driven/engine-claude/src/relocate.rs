//! What claude keeps by absolute path in its config dir (a session's home),
//! followed when directories move (owner ruling 2026-12-09: a project's id
//! moving to its harp moves its session homes and checkouts). claude does
//! not rewrite these itself: a launch seeds the entry of its new working
//! directory (`seeded_state`) and leaves the old one, so a moved session
//! would resume with its project entry, its transcripts and its plugins
//! stranded at the old paths. Pure: the caller reads and writes the files.

use surface_ports::Json;

/// The files of the config dir that name paths: claude's state file (its
/// per-project entries, keyed by working directory) and its plugin records
/// (each plugin's install path, under the config dir).
pub const RELOCATED_FILES: [&str; 3] = [
    crate::drive::STATE_FILE,
    "plugins/installed_plugins.json",
    "plugins/known_marketplaces.json",
];

/// The config dir's folder of transcripts, one folder per working directory
/// ([`transcripts_folder`]).
pub const TRANSCRIPTS_DIR: &str = "projects";

/// A directory that moved: everything at or under `from` is now at the same
/// place under `to`. Absolute paths, as claude writes them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Relocation {
    from: String,
    to: String,
}

impl Relocation {
    /// `from` moved to `to`.
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Relocation {
        Relocation {
            from: from.into(),
            to: to.into(),
        }
    }

    /// `path` at its new place, when it is `from` or under it.
    fn path(&self, path: &str) -> Option<String> {
        let rest = path.strip_prefix(&self.from)?;
        (rest.is_empty() || rest.starts_with(['/', '\\'])).then(|| format!("{}{rest}", self.to))
    }

    /// The transcripts folder `name` at its new place, when it is `from`'s
    /// folder or a folder of a directory under it: a separator is a `-` in
    /// a folder's name, so a folder of `from-x` matches too, which only a
    /// sibling of `from` whose name extends it with `-` could be.
    fn folder(&self, name: &str) -> Option<String> {
        let (from, to) = (transcripts_folder(&self.from), transcripts_folder(&self.to));
        let rest = name.strip_prefix(&from)?;
        (rest.is_empty() || rest.starts_with('-')).then(|| format!("{to}{rest}"))
    }
}

/// The transcripts folder claude names for the working directory `cwd`
/// (in [`TRANSCRIPTS_DIR`]): `cwd` with every character that is not an
/// ASCII letter, digit or `-` made a `-`.
pub fn transcripts_folder(cwd: &str) -> String {
    cwd.chars()
        .map(|c| match c.is_ascii_alphanumeric() || c == '-' {
            true => c,
            false => '-',
        })
        .collect()
}

/// The new name of the transcripts folder `name` under the first of `moves`
/// it is under; none when it is under none.
pub fn relocated_folder(name: &str, moves: &[Relocation]) -> Option<String> {
    moves.iter().find_map(|relocation| relocation.folder(name))
}

/// One of [`RELOCATED_FILES`], `bytes`, with every object key and string
/// value under one of `moves` at its new place, the rest as it was; none
/// when nothing is under a move or the file is not JSON (it is left alone).
pub fn relocated_state(bytes: &[u8], moves: &[Relocation]) -> Option<Vec<u8>> {
    let mut doc = Json::parse(std::str::from_utf8(bytes).ok()?).ok()?;
    relocate(&mut doc, moves).then(|| format!("{}\n", doc.pretty()).into_bytes())
}

/// Relocate `json`'s keys and strings in place; whether any moved.
fn relocate(json: &mut Json, moves: &[Relocation]) -> bool {
    let moved = |text: &str| moves.iter().find_map(|relocation| relocation.path(text));
    match json {
        Json::String(text) => match moved(text) {
            Some(new) => {
                *text = new;
                true
            }
            None => false,
        },
        Json::Array(items) => items
            .iter_mut()
            .fold(false, |any, item| relocate(item, moves) | any),
        Json::Object(members) => members.iter_mut().fold(false, |any, (key, value)| {
            let key_moved = match moved(key) {
                Some(new) => {
                    *key = new;
                    true
                }
                None => false,
            };
            relocate(value, moves) | key_moved | any
        }),
        Json::Null | Json::Bool(_) | Json::Number(_) => false,
    }
}

#[cfg(test)]
#[path = "relocate.test.rs"]
mod tests;
