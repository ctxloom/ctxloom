//! The secrets that a project keeps for a bundle by its name: `secrets/<bundle>/<server>.yaml` of the library's folder, a file of the
//! person's own that is no part of the bundle. What a bundle of that name does with them is said before it is done: names only, never a
//! value. A link on the way to them is refused, as nothing under the library's folder is followed out of it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use library::mcp_secrets::parse_overlay;
use worker_cli::plain;

use super::super::error::ChangeError;
use super::super::work::Writing;
use super::more::refused;

/// The folder of a bundle's secrets.
pub(super) fn folder(app: &Path, bundle: &str) -> PathBuf {
    app.join("secrets").join(bundle)
}

/// Refuses a link at `secrets` or at the bundle's folder of it: what is read or taken away there would be somebody else's.
pub(super) fn clear(writing: &Writing<'_>, app: &Path, bundle: &str) -> Result<(), ChangeError> {
    for path in [app.join("secrets"), folder(app, bundle)] {
        if writing
            .fs
            .symlink_metadata(&path)
            .is_ok_and(|meta| meta.kind == file_system::Kind::Symlink)
        {
            return Err(refused(format!(
                "{}: a link, so the secrets of the bundle are neither read nor taken away through it; nothing was done",
                plain::line(&path.display().to_string())
            )));
        }
    }
    Ok(())
}

/// What the project holds as secrets for the bundle `bundle`: for each server, the names it has a value for.
pub(super) fn held(
    writing: &Writing<'_>,
    app: &Path,
    bundle: &str,
) -> Result<BTreeMap<String, Vec<String>>, ChangeError> {
    clear(writing, app, bundle)?;
    let mut found = BTreeMap::new();
    let Ok(entries) = writing.fs.read_dir(&folder(app, bundle)) else {
        return Ok(found);
    };
    for entry in entries {
        let name = entry.name.to_string_lossy().into_owned();
        let Some(server) = name.strip_suffix(".yaml") else {
            continue;
        };
        let Ok(bytes) = writing.fs.read(&folder(app, bundle).join(&name)) else {
            continue;
        };
        let keys: Vec<String> = parse_overlay(&String::from_utf8_lossy(&bytes))
            .into_keys()
            .collect();
        if !keys.is_empty() {
            found.insert(server.to_owned(), keys);
        }
    }
    Ok(found)
}

/// The lines that say what goes with a bundle that is taken away: the names, never a value.
pub(super) fn going(held: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    held.iter()
        .map(|(server, keys)| {
            format!(
                "its secrets go with it: server {} holds {}",
                plain::line(server),
                plain::line(&keys.join(", "))
            )
        })
        .collect()
}

/// The lines for a bundle that moves: its secrets stay with nobody, and the new place lacks them.
pub(super) fn missing_there(held: &BTreeMap<String, Vec<String>>, to: &str) -> Vec<String> {
    held.iter()
        .map(|(server, keys)| {
            format!(
                "its secrets do not move: server {} needs {} in {}, which has none; set them there with `server set`, and the old file goes with the bundle",
                plain::line(server),
                plain::line(&keys.join(", ")),
                plain::line(to)
            )
        })
        .collect()
}

/// The lines for a bundle that comes in where the project already holds secrets for its name: which server, at which address, would get
/// which of them. Only those that the new server asks for by name.
pub(super) fn inherited(
    held: &BTreeMap<String, Vec<String>>,
    bundle: &library::model::Bundle,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (server, wants) in super::travel::secrets_needed(bundle) {
        let Some(have) = held.get(&server) else {
            continue;
        };
        let given: Vec<&String> = wants.iter().filter(|w| have.contains(w)).collect();
        if given.is_empty() {
            continue;
        }
        let at = bundle
            .mcp
            .get(&server)
            .map_or(String::new(), |s| match s.url.is_empty() {
                true => s.command.clone(),
                false => s.url.clone(),
            });
        lines.push(format!(
            "server {} at {} would get {} that this project already holds for a bundle of that name",
            plain::line(&server),
            plain::line(&at),
            plain::line(&given.iter().map(|g| g.as_str()).collect::<Vec<_>>().join(", "))
        ));
    }
    lines
}

/// The secrets of the bundle taken away with it, once it is gone. Refused where a link is on the way.
pub(super) fn take_away(
    writing: &Writing<'_>,
    app: &Path,
    bundle: &str,
) -> Result<(), ChangeError> {
    clear(writing, app, bundle)?;
    match writing.fs.remove_dir_all(&folder(app, bundle)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ChangeError::Failed {
            path: folder(app, bundle).display().to_string(),
            why: e.to_string(),
        }),
        _ => Ok(()),
    }
}
