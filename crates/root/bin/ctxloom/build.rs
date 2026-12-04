//! The binary's version stamp (`src/stamp.rs`, the shape and its pieces):
//! the repository's VERSION and git's HEAD, tag and tracked-file state,
//! passed to rustc as `CTXLOOM_VERSION_STAMP`. It needs git and nothing else
//! (no versionator: that tool is the release recipes'). It shells out and
//! reads files only; what it makes of them is `stamp`'s, which the binary's
//! tests hold.
//!
//! It runs again when a commit, a checkout, a staged change or an edit to a
//! tracked file could change the stamp (the git directory's HEAD, index, the
//! branch's ref, the tags and packed-refs, each tracked file and VERSION); on
//! a dirty tree, at every build, so each build has a
//! time of its own.

// A build script runs before any crate, the file-system seam included: it
// reads the git directory's files itself.
#![allow(clippy::disallowed_methods)]

use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "src/stamp.rs"]
mod stamp;

fn main() {
    if let Err(why) = stamped() {
        eprintln!("error: {why}");
        std::process::exit(1);
    }
}

fn stamped() -> Result<(), String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    // crates/root/bin/ctxloom: the repository is four up.
    let root = manifest
        .ancestors()
        .nth(4)
        .ok_or("the binary's crate is not at crates/root/bin/ctxloom")?;
    let version = root.join("VERSION");
    watch(&version);
    if !version.is_file() {
        return Err(stamp::no_version_file(&version));
    }
    let text = read(&version)?;
    let commit = run(root, "git", &["rev-parse", "HEAD"])
        .map_err(|why| format!("`git rev-parse HEAD` failed: {why}"))?;
    // A tracked file changed, as `git describe --dirty` means it: ctxloom
    // writes untracked files into its own checkout, which must not make every
    // build a dirty one.
    let changed = run(
        root,
        "git",
        &["status", "--porcelain", "--untracked-files=no"],
    )
    .map_err(|why| format!("`git status` failed: {why}"))?;
    // The release's tag is looked for among the commit's.
    let tags = run(root, "git", &["tag", "--points-at", "HEAD"]).unwrap_or_default();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("the clock is before 1970: {e}"))?;
    let stamp = stamp::compose(
        &text,
        &stamp::short_hash(&String::from_utf8_lossy(&commit)),
        &stamp::utc_compact(now.as_secs()),
        !changed.is_empty(),
        &String::from_utf8_lossy(&tags),
    )?;
    if stamp.dirty {
        // Never there, so cargo runs this again at every build.
        watch(&manifest.join("build.rs.dirty-tree-rebuilds-every-time"));
    } else {
        watch_git(root)?;
    }
    println!("cargo::rustc-env=CTXLOOM_VERSION_STAMP={}", stamp.text);
    Ok(())
}

fn watch(path: &Path) {
    println!("cargo::rerun-if-changed={}", path.display());
}

/// The git files and each tracked file: a clean tree's stamp holds until one
/// of them changes.
fn watch_git(root: &Path) -> Result<(), String> {
    let dot_git = root.join(".git");
    let file = dot_git.is_file().then(|| read(&dot_git)).transpose()?;
    let git_dir = stamp::git_dir(root, file.as_deref())
        .ok_or_else(|| format!("{} names no git directory", dot_git.display()))?;
    let commondir = read_if_there(&git_dir.join("commondir"));
    let common = stamp::common_dir(&git_dir, commondir.as_deref());
    let head = read(&git_dir.join("HEAD"))?;
    for path in stamp::git_watched(&git_dir, &common, stamp::head_ref(&head)) {
        watch(&path);
    }
    let listing = run(root, "git", &["ls-files", "-z"])
        .map_err(|why| format!("`git ls-files` failed: {why}"))?;
    for path in stamp::tracked(root, &listing) {
        watch(&path);
    }
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn read_if_there(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn run(root: &Path, program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
