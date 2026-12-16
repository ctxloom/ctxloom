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

use config_files::{home_library, HOME_LIBRARY_DIR, MIGRATION_BACKUP_DIR, SECRETS_DIR};
use ctxloom_ports::Failure;
use file_system::{Fs, Kind, Perms};
use os::Mode;

use crate::LibError;

/// Where the originals are kept, beside the library, with their manifest.
pub const BACKUP_DIR: &str = MIGRATION_BACKUP_DIR;
/// The home config's name.
const CONFIG: &str = config_files::CONFIG_FILE_NAME;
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

/// A step a migration has completed: where a kill can land, and where a test says it did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// The library is built in staging, its repository made.
    Staged,
    /// The backup directory and its manifest are there.
    Prepared,
    /// The library is in place.
    Placed,
    /// One original is in the backup.
    Moved(String),
}

/// What a migration asks of the world, each a seam a test replaces.
pub struct Seams<'a> {
    /// Makes the tree a repository of ctxloom's own, whether it did; an error is a repository
    /// that could not be made, which ends the migration before anything is changed.
    pub own: &'a dyn Fn(&str) -> Result<bool, Failure>,
    /// The pid of a daemon serving the home, if one is.
    pub serving: &'a dyn Fn() -> Option<u32>,
    /// Told of each completed step; an error is the process dying there.
    pub reached: &'a dyn Fn(&Step) -> Result<(), String>,
}

/// A migration that moved a home's library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migrated {
    /// What was moved, by name.
    pub moved: Vec<String>,
    /// The servers whose secrets were split out, by name.
    pub split: Vec<String>,
    /// Where the originals are.
    pub backup: PathBuf,
    /// Whether the library is a repository of ctxloom's own.
    pub repository: bool,
    /// Whether this finished a migration an earlier run was cut off in.
    pub resumed: bool,
}

/// A failure before the library is in place: nothing of the user's was changed.
fn failed(step: &str, detail: impl ToString) -> LibError {
    LibError::LibraryMigrate {
        step: step.to_string(),
        detail: detail.to_string(),
        placed: false,
    }
}

/// A failure after the library is in place: the originals are partly moved, and the next run
/// finishes them.
fn failed_placed(step: &str, detail: impl ToString) -> LibError {
    LibError::LibraryMigrate {
        step: step.to_string(),
        detail: detail.to_string(),
        placed: true,
    }
}

/// Move the library files of the data directory `home` into its library
/// directory, or finish moving them where an earlier run was cut off.
///
/// The order is the way back: the library is built whole in staging (copies,
/// the secrets split out, its repository made and marked); the backup
/// directory and its manifest are made; the library is renamed into place;
/// and only then is each original renamed into the backup. A cut anywhere
/// leaves either the home as it was (before the rename: the next run
/// rebuilds) or the library in place with some originals still at the root,
/// beside a backup directory, which readers refuse until the next run has
/// moved them.
pub fn migrate_home(
    fs: &Arc<dyn Fs>,
    home: &Path,
    seams: &Seams<'_>,
) -> Result<Migration, LibError> {
    let library = home_library(home);
    let backup = home.join(BACKUP_DIR);
    let library_there = fs.metadata(&library).is_ok();
    let backup_there = fs.symlink_metadata(&backup).is_ok();
    let present: Vec<&str> = MOVED
        .iter()
        .copied()
        .filter(|name| fs.symlink_metadata(&home.join(name)).is_ok())
        .collect();
    // Beside a backup directory, anything of the library still at the root is an unfinished move
    // (the state and the cache included, which readers do not refuse for).
    let unfinished = backup_there && !present.is_empty();
    let partial = library_there && !present.is_empty() && is_upcast_partial(fs.as_ref(), &library);
    if library_there
        && !unfinished
        && !partial
        && !config_files::holds_old_layout(fs.as_ref(), home)
    {
        return Ok(Migration::AlreadyMigrated);
    }
    if present.is_empty() {
        return Ok(Migration::NothingToMigrate);
    }
    if let Some(pid) = (seams.serving)() {
        return Err(failed(
            "daemon",
            format!("the daemon (pid {pid}) is serving this home and its writes would recreate files at the old root: run `ctxloom daemon stop`, then migrate"),
        ));
    }
    if partial {
        return complete_partial(fs, home, &present, seams);
    }
    if library_there && backup_there {
        return finish(fs, home, &present, seams);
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
    if backup_there {
        clear_unplaced_backup(fs.as_ref(), &backup)?;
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
    for name in &present {
        copy(
            fs.as_ref(),
            &home.join(name),
            &staging.join(name),
            name,
            &mut |rel, text| split_server(rel, text, &mut secrets, &mut split),
        )?;
    }
    write_overlays(fs.as_ref(), &staging, &secrets)?;
    // The repository is made here, in what nobody reads yet, so the library
    // appears whole: files, mark, ignore list and first revision at once.
    let repository =
        (seams.own)(&staging.display().to_string()).map_err(|e| failed("repository", e))?;
    reached(seams, Step::Staged, false)?;
    prepare_backup(fs.as_ref(), home, &present, &split)?;
    reached(seams, Step::Prepared, false)?;
    fs.rename_noreplace(&staging, &library)
        .map_err(|e| failed("library", e))?;
    reached(seams, Step::Placed, true)?;
    let moved = move_originals(fs.as_ref(), home, &present, seams)?;
    Ok(Migration::Done(Migrated {
        moved,
        split,
        backup,
        repository,
        resumed: false,
    }))
}

/// Whether `library` is what a config write on an old-layout home leaves, or a completion of it
/// cut off: its `config.yaml`, no repository, and nothing but the names a migration moves (and
/// the secrets overlay). A library holding anything else is somebody's own.
fn is_upcast_partial(fs: &dyn Fs, library: &Path) -> bool {
    if fs.symlink_metadata(&library.join(".git")).is_ok()
        || fs.symlink_metadata(&library.join(CONFIG)).is_err()
    {
        return false;
    }
    let Ok(entries) = fs.read_dir(library) else {
        return false;
    };
    entries.iter().all(|entry| {
        let name = entry.name.to_string_lossy();
        MOVED.contains(&name.as_ref()) || name == SECRETS_DIR
    })
}

/// Complete a library that is only what a config write left (see [`is_upcast_partial`]): the old
/// names it lacks are copied in whole from staging (the library's own files, its config first,
/// win), its repository is made, and every original, the root's config included, is moved into
/// the backup.
fn complete_partial(
    fs: &Arc<dyn Fs>,
    home: &Path,
    present: &[&str],
    seams: &Seams<'_>,
) -> Result<Migration, LibError> {
    let library = home_library(home);
    let backup = home.join(BACKUP_DIR);
    let staging = home.join(STAGING);
    if fs.symlink_metadata(&staging).is_ok() {
        fs.remove_dir_all(&staging)
            .map_err(|e| failed("staging", e))?;
    }
    fs.create_dir_all(&staging, Mode::DIR)
        .map_err(|e| failed("staging", e))?;
    let mut secrets: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut split = Vec::new();
    let mut staged = Vec::new();
    for name in present {
        if fs.symlink_metadata(&library.join(name)).is_ok() {
            continue;
        }
        copy(
            fs.as_ref(),
            &home.join(name),
            &staging.join(name),
            name,
            &mut |rel, text| split_server(rel, text, &mut secrets, &mut split),
        )?;
        staged.push((*name).to_string());
    }
    write_overlays(fs.as_ref(), &staging, &secrets)?;
    if fs.symlink_metadata(&staging.join(SECRETS_DIR)).is_ok() {
        if fs.symlink_metadata(&library.join(SECRETS_DIR)).is_ok() {
            return Err(failed(
                "secrets",
                format!(
                    "{} is there already: move it aside, then run the migration again",
                    library.join(SECRETS_DIR).display()
                ),
            ));
        }
        staged.push(SECRETS_DIR.to_string());
    }
    reached(seams, Step::Staged, false)?;
    prepare_backup(fs.as_ref(), home, present, &split)?;
    reached(seams, Step::Prepared, false)?;
    for name in &staged {
        fs.rename_noreplace(&staging.join(name), &library.join(name))
            .map_err(|e| failed_placed("library", e))?;
    }
    fs.remove_dir_all(&staging)
        .map_err(|e| failed_placed("staging", e))?;
    let repository =
        (seams.own)(&library.display().to_string()).map_err(|e| failed_placed("repository", e))?;
    reached(seams, Step::Placed, true)?;
    let moved = move_originals(fs.as_ref(), home, present, seams)?;
    Ok(Migration::Done(Migrated {
        moved,
        split,
        backup,
        repository,
        resumed: true,
    }))
}

/// Tell the seam a step is reached; its error is the process dying there.
fn reached(seams: &Seams<'_>, step: Step, placed: bool) -> Result<(), LibError> {
    (seams.reached)(&step).map_err(|died| {
        if placed {
            failed_placed("interrupted", died)
        } else {
            failed("interrupted", died)
        }
    })
}

/// The originals still at the root renamed into the backup, each reported as it lands.
fn move_originals(
    fs: &dyn Fs,
    home: &Path,
    present: &[&str],
    seams: &Seams<'_>,
) -> Result<Vec<String>, LibError> {
    let backup = home.join(BACKUP_DIR);
    for name in present {
        if fs.symlink_metadata(&backup.join(name)).is_ok() {
            return Err(failed_placed(
                "backup",
                format!(
                    "{name} is at the root of the home and in {} too: move one of them aside, then run the migration again",
                    backup.display()
                ),
            ));
        }
        fs.rename(&home.join(name), &backup.join(name))
            .map_err(|e| failed_placed("backup", e))?;
        reached(seams, Step::Moved((*name).to_string()), true)?;
    }
    Ok(present.iter().map(ToString::to_string).collect())
}

/// A migration cut off after its library was put in place: the originals still at the root are
/// moved into the backup, whose manifest is made again if it is not there.
fn finish(
    fs: &Arc<dyn Fs>,
    home: &Path,
    present: &[&str],
    seams: &Seams<'_>,
) -> Result<Migration, LibError> {
    let backup = home.join(BACKUP_DIR);
    if fs.symlink_metadata(&backup.join(MANIFEST)).is_err() {
        write_manifest(fs.as_ref(), home, present, &[])
            .map_err(|e| failed_placed("manifest", e))?;
    }
    let moved = move_originals(fs.as_ref(), home, present, seams)?;
    let library = home_library(home);
    Ok(Migration::Done(Migrated {
        moved,
        split: Vec::new(),
        backup,
        repository: fs.symlink_metadata(&library.join(".git")).is_ok(),
        resumed: true,
    }))
}

/// A backup directory left by a run cut off before its library was put in place holds nothing but
/// its manifest, and is removed; one that holds anything else is somebody's and is never touched.
fn clear_unplaced_backup(fs: &dyn Fs, backup: &Path) -> Result<(), LibError> {
    let names: Vec<_> = fs
        .read_dir(backup)
        .map_err(|e| failed("backup", e))?
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    if names.iter().all(|name| name.to_string_lossy() == MANIFEST) {
        fs.remove_dir_all(backup).map_err(|e| failed("backup", e))
    } else {
        Err(failed(
            "backup",
            format!(
                "{} is there already, holding files: a migration's originals are kept, never overwritten; move it aside",
                backup.display()
            ),
        ))
    }
}

/// The backup directory, private, and its manifest.
fn prepare_backup(
    fs: &dyn Fs,
    home: &Path,
    moving: &[&str],
    split: &[String],
) -> Result<(), LibError> {
    let backup = home.join(BACKUP_DIR);
    fs.create_dir_all(&backup, Mode::from_bits(0o700))
        .map_err(|e| failed("backup", e))?;
    fs.set_permissions(&backup, Mode::from_bits(0o700))
        .map_err(|e| failed("backup", e))?;
    write_manifest(fs, home, moving, split).map_err(|e| failed("manifest", e))
}

fn write_manifest(
    fs: &dyn Fs,
    home: &Path,
    moving: &[&str],
    split: &[String],
) -> std::io::Result<()> {
    fs.write_atomic(
        &home.join(BACKUP_DIR).join(MANIFEST),
        manifest(home, moving, split).as_bytes(),
        Perms::Exact(Mode::PRIVATE_FILE),
    )
}

/// `ctxloom library migrate`: this process's home migrated, its library made
/// a repository ctxloom owns through the version control (git, as the
/// caller's environment finds it; none, no repository, said). A repository
/// that cannot be made ends the migration before anything is changed.
pub fn run(wiring: &crate::Wiring) -> Result<Migration, LibError> {
    let fs = wiring.fs();
    let vcs = worktree_git::GitLibraryVcs::new(
        Arc::clone(&fs),
        worktree_git::Git::on(Arc::clone(&fs), Arc::clone(wiring.env())),
    );
    let own = |tree: &str| vcs.create_owned(tree);
    let serving = || crate::daemon::serving_patient(wiring);
    migrate_home(
        &fs,
        wiring.home(),
        &Seams {
            own: &own,
            serving: &serving,
            reached: &|_| Ok(()),
        },
    )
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
    split: &mut Vec<String>,
) -> Option<String> {
    let (bundle, server) = server_of(rel)?;
    let name = format!("{bundle}/{server}");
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
        "ctxloom library migrate is moving this home's library into {}.\n\nThe originals are moved here, whole, as they were; one that is not here yet is still at the root of the home, and `ctxloom library migrate` run again finishes moving it:\n",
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
