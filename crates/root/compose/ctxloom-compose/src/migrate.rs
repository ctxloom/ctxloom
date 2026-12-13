//! `ctxloom library migrate`: the home's library files move from the root of
//! ctxloom's data directory into its library directory (D-layout), the
//! originals kept whole beside it with a manifest that says the way back, and
//! an MCP server's secrets split out of the copy into the overlay (D-secrets).
//!
//! Nothing here deletes or rewrites a user's file: the library is built in a
//! directory of its own from COPIES, put in place by one rename, and only then
//! are the originals renamed (not copied, not read) into the backup. A
//! migration cut off before the rename leaves the home as it was and a
//! staging directory the next run removes; one cut off after it leaves the
//! library in place and some originals still at the root, which nothing reads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use config_files::{home_library, HOME_LIBRARY_DIR, SECRETS_DIR};
use ctxloom_ports::Failure;
use file_system::{Fs, Kind, Perms};
use os::Mode;

use crate::LibError;

/// Where the originals are kept, beside the library, with their manifest.
pub const BACKUP_DIR: &str = "library-pre-migrate";
/// The manifest in the backup: what moved, what was split, how to go back.
pub const MANIFEST: &str = "MIGRATED";
/// The library as it is built, before it is put in place.
const STAGING: &str = "library.migrating";
/// What a home's root held of its library, moved as it is.
const MOVED: [&str; 6] = [
    "config.yaml",
    "remotes.yaml",
    "lock.yaml",
    "content",
    "state",
    "cache",
];

/// What a migration came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Migration {
    /// The home has its library directory already: left as it is.
    AlreadyMigrated,
    /// The home holds no library file at its root: nothing to move.
    NothingToMigrate,
    Done(Migrated),
}

/// A migration that moved a home's library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migrated {
    /// What was moved, by name.
    pub moved: Vec<String>,
    /// The servers whose secrets were split out, by name.
    pub split: Vec<String>,
    /// The servers whose `url` or `args` hold a value, as `bundle/server (field)`:
    /// a launch seals only env and headers, so these are left as written.
    pub unsplit: Vec<String>,
    /// Where the originals are.
    pub backup: PathBuf,
    /// Whether the library was made a repository of ctxloom's own.
    pub repository: bool,
}

fn failed(step: &str, detail: impl ToString) -> LibError {
    LibError::LibraryMigrate {
        step: step.to_string(),
        detail: detail.to_string(),
    }
}

/// Move the library files of the data directory `home` into its library
/// directory. `own` makes the library a repository ctxloom owns (the version
/// control's own, the only writer of the mark) and says whether it did.
pub fn migrate_home(
    fs: &Arc<dyn Fs>,
    home: &Path,
    own: &dyn Fn(&str) -> Result<bool, Failure>,
    serving: &dyn Fn() -> Option<u32>,
) -> Result<Migration, LibError> {
    let library = home_library(home);
    let library_there = fs.metadata(&library).is_ok();
    if library_there && !config_files::holds_old_layout(fs.as_ref(), home) {
        return Ok(Migration::AlreadyMigrated);
    }
    let present: Vec<&str> = MOVED
        .iter()
        .copied()
        .filter(|name| fs.symlink_metadata(&home.join(name)).is_ok())
        .collect();
    if present.is_empty() {
        return Ok(Migration::NothingToMigrate);
    }
    if let Some(pid) = serving() {
        return Err(failed(
            "daemon",
            format!("the daemon (pid {pid}) is serving this home and its writes would recreate files at the old root: run `ctxloom daemon stop`, then migrate"),
        ));
    }
    if library_there {
        // Old files beside a library directory: an empty one (made by
        // anything) is moved into; one holding files is never merged or
        // overwritten.
        fs.remove_dir(&library).map_err(|_| {
            failed(
                "library",
                format!(
                    "{} holds files and so does the root of the home: move one of them aside",
                    library.display()
                ),
            )
        })?;
    }
    let backup = home.join(BACKUP_DIR);
    if fs.symlink_metadata(&backup).is_ok() {
        return Err(failed(
            "backup",
            format!(
                "{} is there already: a migration's originals are kept, never overwritten; move it aside",
                backup.display()
            ),
        ));
    }
    let staging = home.join(STAGING);
    if fs.symlink_metadata(&staging).is_ok() {
        fs.remove_dir_all(&staging)
            .map_err(|e| failed("staging", e))?;
    }
    fs.create_dir_all(&staging, Mode::DIR)
        .map_err(|e| failed("staging", e))?;
    let mut secrets: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut split = Vec::new();
    let mut unsplit = Vec::new();
    for name in &present {
        copy(
            fs.as_ref(),
            &home.join(name),
            &staging.join(name),
            name,
            &mut |rel, text| split_server(rel, text, &mut secrets, (&mut split, &mut unsplit)),
        )?;
    }
    write_overlays(fs.as_ref(), &staging, &secrets)?;
    // The library is in place by one rename; only then are the originals
    // renamed into the backup.
    fs.rename_noreplace(&staging, &library)
        .map_err(|e| failed("library", e))?;
    fs.create_dir_all(&backup, Mode::from_bits(0o700))
        .map_err(|e| failed("backup", e))?;
    fs.set_permissions(&backup, Mode::from_bits(0o700))
        .map_err(|e| failed("backup", e))?;
    for name in &present {
        fs.rename(&home.join(name), &backup.join(name))
            .map_err(|e| failed("backup", e))?;
    }
    fs.write_atomic(
        &backup.join(MANIFEST),
        manifest(home, &present, &split).as_bytes(),
        Perms::Exact(Mode::PRIVATE_FILE),
    )
    .map_err(|e| failed("manifest", e))?;
    let repository = own(&library.display().to_string()).unwrap_or(false);
    Ok(Migration::Done(Migrated {
        moved: present.iter().map(ToString::to_string).collect(),
        split,
        unsplit,
        backup,
        repository,
    }))
}

/// `ctxloom library migrate`: this process's home migrated, its library made
/// a repository ctxloom owns through the version control (git, as the
/// caller's environment finds it; none, no repository, said).
pub fn run(wiring: &crate::Wiring) -> Result<Migration, LibError> {
    let fs = wiring.fs();
    let vcs = worktree_git::GitLibraryVcs::new(
        Arc::clone(&fs),
        worktree_git::Git::on(Arc::clone(&fs), Arc::clone(wiring.env())),
    );
    migrate_home(&fs, wiring.home(), &|tree| vcs.create_owned(tree), &|| {
        crate::daemon::serving_patient(wiring)
    })
}

/// `from` copied to `to` (a file, or a directory whole), where `rel` is its
/// path in the library. `rewrite` may change a file's text on the way. A link
/// or anything that is not a file or a directory is refused: nothing is made.
fn copy(
    fs: &dyn Fs,
    from: &Path,
    to: &Path,
    rel: &str,
    rewrite: &mut dyn FnMut(&str, &str) -> Option<String>,
) -> Result<(), LibError> {
    let meta = fs
        .symlink_metadata(from)
        .map_err(|e| failed("copy", format!("{}: {e}", from.display())))?;
    match meta.kind {
        Kind::Dir => {
            fs.create_dir_all(to, Mode::DIR)
                .map_err(|e| failed("copy", format!("{}: {e}", to.display())))?;
            let mut names: Vec<_> = fs
                .read_dir(from)
                .map_err(|e| failed("copy", format!("{}: {e}", from.display())))?
                .into_iter()
                .map(|entry| entry.name)
                .collect();
            names.sort();
            for name in names {
                let child = name.to_string_lossy().to_string();
                copy(
                    fs,
                    &from.join(&name),
                    &to.join(&name),
                    &format!("{rel}/{child}"),
                    rewrite,
                )?;
            }
            Ok(())
        }
        Kind::File => {
            let bytes = fs
                .read(from)
                .map_err(|e| failed("copy", format!("{}: {e}", from.display())))?;
            let bytes = match std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| rewrite(rel, text))
            {
                Some(text) => text.into_bytes(),
                None => bytes,
            };
            let perms = meta.mode.map_or(Perms::KeepOr(Mode::FILE), Perms::Exact);
            fs.write_atomic(to, &bytes, perms)
                .map_err(|e| failed("copy", format!("{}: {e}", to.display())))
        }
        Kind::Symlink | Kind::Other => Err(failed(
            "copy",
            format!(
                "{} is a link or a special file: move it by hand, then run the migration again",
                from.display()
            ),
        )),
    }
}

/// `text` of the library file `rel`, an MCP server's file with secret values
/// in it, as its references; none for any other file or one with nothing to
/// take out. The values are kept in `secrets` by server, the server named in
/// `split`.
fn split_server(
    rel: &str,
    text: &str,
    secrets: &mut BTreeMap<String, BTreeMap<String, String>>,
    (split, unsplit): (&mut Vec<String>, &mut Vec<String>),
) -> Option<String> {
    let (bundle, server) = server_of(rel)?;
    let name = format!("{bundle}/{server}");
    for field in library::mcp_secrets::unsealed_fields(text) {
        unsplit.push(format!("{name} ({field})"));
    }
    let read = library::mcp_secrets::current(text);
    if read.overlay.is_empty() {
        return None;
    }
    secrets
        .entry(name.clone())
        .or_default()
        .extend(read.overlay);
    if !split.contains(&name) {
        split.push(name);
    }
    Some(read.file)
}

/// The bundle and the server a library path names:
/// `content/bundles/v2/<bundle>/mcp/<server>.yaml`. A bundle's name may be a path of its own, so
/// the server is the last `mcp/` below it.
fn server_of(rel: &str) -> Option<(String, String)> {
    let rest = rel.strip_prefix("content/bundles/v2/")?;
    let (bundle, below) = rest.split_once("/mcp/")?;
    let server = below
        .strip_suffix(".yaml")
        .filter(|name| !name.contains('/'))?;
    Some((bundle.to_string(), server.to_string()))
}

/// Each server's secrets as `secrets/<bundle>/<server>.yaml`, private.
fn write_overlays(
    fs: &dyn Fs,
    staging: &Path,
    secrets: &BTreeMap<String, BTreeMap<String, String>>,
) -> Result<(), LibError> {
    if secrets.is_empty() {
        return Ok(());
    }
    let dir = staging.join(SECRETS_DIR);
    fs.create_dir_all(&dir, Mode::from_bits(0o700))
        .map_err(|e| failed("secrets", e))?;
    fs.set_permissions(&dir, Mode::from_bits(0o700))
        .map_err(|e| failed("secrets", e))?;
    for (key, overlay) in secrets {
        let at = dir.join(format!("{key}.yaml"));
        let below = at.parent().unwrap_or(&dir);
        fs.create_dir_all(below, Mode::from_bits(0o700))
            .map_err(|e| failed("secrets", e))?;
        // Each directory made on the way down is private, as `secrets/` is.
        let mut climb = below;
        while climb != dir {
            fs.set_permissions(climb, Mode::from_bits(0o700))
                .map_err(|e| failed("secrets", e))?;
            climb = climb.parent().unwrap_or(&dir);
        }
        fs.write_atomic(
            &at,
            library::mcp_secrets::overlay_text(overlay).as_bytes(),
            Perms::Exact(Mode::PRIVATE_FILE),
        )
        .map_err(|e| failed("secrets", e))?;
    }
    Ok(())
}

/// The backup's manifest.
fn manifest(home: &Path, moved: &[&str], split: &[String]) -> String {
    let mut text = format!(
        "ctxloom library migrate moved this home's library into {}.\n\nThe originals are here, whole, as they were:\n",
        home.join(HOME_LIBRARY_DIR).display()
    );
    for name in moved {
        text.push_str(&format!("  {name}\n"));
    }
    if split.is_empty() {
        text.push_str("\nNo MCP server held a secret value.\n");
    } else {
        text.push_str(
            "\nThese MCP servers held secret values, which are now in the library's secrets/ (mode 0600) and which this directory still holds inline:\n",
        );
        for server in split {
            text.push_str(&format!("  {server}\n"));
        }
        text.push_str("Delete this directory when you no longer need the way back.\n");
    }
    text.push_str(&format!(
        "\nTo go back: stop ctxloom's daemon, remove {library}, and move each entry above back:\n",
        library = home.join(HOME_LIBRARY_DIR).display()
    ));
    for name in moved {
        text.push_str(&format!(
            "  mv {backup}/{name} {home}/{name}\n",
            backup = home.join(BACKUP_DIR).display(),
            home = home.display()
        ));
    }
    text
}

#[cfg(test)]
#[path = "migrate.test.rs"]
mod tests;
