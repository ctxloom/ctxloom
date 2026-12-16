//! The tests' own files: real paths on the host, reached through the
//! file-system seam (the tests run the real binary, which names real paths),
//! under a root the test owns and removes.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Kind, Open, Perms, Rooted};
use os::Mode;

/// Whether this host runs the tests' fake programs: unix, or Windows with a
/// Git Bash `sh` on the PATH (`fixture_program::install_program` makes a
/// `.cmd` there that runs the script with it). Elsewhere the asking test is
/// skipped and says so on stderr, `SKIP <test>: <why>`, never silently.
pub(crate) fn runs_scripts() -> bool {
    if fixture_program::runs_scripts() {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: its fake programs are sh scripts and no sh is on the PATH",
        test.name().unwrap_or("a test")
    );
    false
}

/// Whether this host has the POSIX processes a test drives with `kill` and
/// `ps` (signals, process groups, a parent's pid): unix only. A test that
/// needs them is skipped elsewhere and says so on stderr, never silently.
pub(crate) fn unix_only() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: it drives POSIX signals or processes (unix only)",
        test.name().unwrap_or("a test")
    );
    false
}

/// `first` led onto the host's search path `host`, joined as the platform
/// joins one: `;` on Windows, `:` elsewhere.
pub(crate) fn path_led_by(first: &Path, host: &std::ffi::OsStr) -> String {
    let separator = if os::host().flavor() == os::Flavor::Windows {
        ';'
    } else {
        ':'
    };
    format!("{}{separator}{}", first.display(), host.to_string_lossy())
}

/// A path as text, as the platform reads it: every separator alike, and the
/// `/c/Users/..` a Git Bash `sh` shows a Windows path as the same as
/// `C:\Users\..`. What a test compares when a path crossed a shell or was
/// joined on a Windows host (`\` and `/` together).
pub(crate) fn path_key(text: &str) -> String {
    let text = text.replace('\\', "/");
    let mut chars = text.chars();
    let (first, second, third) = (chars.next(), chars.next(), chars.next());
    match (first, second, third) {
        (Some('/'), Some(drive), Some('/')) if drive.is_ascii_alphabetic() => {
            format!("{}:{}", drive.to_ascii_uppercase(), &text[2..])
        }
        (Some(drive), Some(':'), _) if drive.is_ascii_alphabetic() => {
            format!("{}{}", drive.to_ascii_uppercase(), &text[1..])
        }
        _ => text,
    }
}

/// The variable that picks the flavour the acceptance tests build and run:
/// `plain` (the default build, which shows the deleting verbs and refuses them) or `purge` (the
/// `purge` feature, which runs them); unset is `purge`, so a local run covers
/// every scenario. Read by `main.test.rs`'s `binary()` and by
/// `scripts/nextest-build-binaries.sh`, which must agree.
pub(crate) const FLAVOUR_VARIABLE: &str = "CTXLOOM_TEST_FLAVOUR";

/// Whether the acceptance binary is the `purge` flavour. A test that runs a
/// destroy verb asks it first and, in the plain flavour, is skipped and says
/// so on stderr, `SKIP <test>: <why>`, never silently.
pub(crate) fn purge_flavour() -> bool {
    crate::tests::host_var(FLAVOUR_VARIABLE).is_none_or(|flavour| flavour != "plain")
}

/// [`purge_flavour`], saying the skip for the asking test when it is not.
pub(crate) fn needs_purge() -> bool {
    if purge_flavour() {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: it runs a destroy verb, which only a `purge` build has",
        test.name().unwrap_or("a test")
    );
    false
}

/// Whether this host keeps a file's execute bits: unix. Windows keeps none
/// (a file is one it would run by its extension), so a test of what a bit on
/// disk does is skipped there and says so, `SKIP <test>: <why>`.
pub(crate) fn keeps_exec_bits() -> bool {
    keeps_exec_bits_for("it sets an execute bit on disk")
}

/// [`keeps_exec_bits`] for a part of a test, `what`, the rest of which runs
/// on every host: `SKIP <test>: <what>, ...` where the part is skipped.
pub(crate) fn keeps_exec_bits_for(what: &str) -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: {what}, which Windows keeps no execute bit for",
        test.name().unwrap_or("a test")
    );
    false
}

/// The `file://` URL of the absolute `path`, as git reads one and a person
/// writes one: `file:///a/b` on unix; `file:///C:/a/b` on Windows, whose path
/// is spelled with `/` in a URL.
pub(crate) fn file_url(path: &Path) -> String {
    let shown = path.display().to_string();
    match os::host().flavor() {
        os::Flavor::Unix => format!("file://{shown}"),
        os::Flavor::Windows => format!("file:///{}", shown.replace('\\', "/")),
    }
}

/// The path a `file://` URL names, the inverse of [`file_url`]: on Windows
/// `file:///C:/a/b` is `C:/a/b` (no leading `/` before the drive); anything
/// that is not a file URL is the path as written.
pub(crate) fn path_of_file_url(url: &str) -> PathBuf {
    let Some(rest) = url.strip_prefix("file://") else {
        return PathBuf::from(url);
    };
    match os::host().flavor() {
        os::Flavor::Unix => PathBuf::from(rest),
        os::Flavor::Windows => PathBuf::from(rest.strip_prefix('/').unwrap_or(rest)),
    }
}

/// CI on Windows (2026-11-19): a lock's `file:///C:/...` URL was read as the
/// path `/C:/...`, which is no directory there. A URL made of a path is read
/// back as that path.
#[test]
fn a_file_url_is_read_back_as_the_path_it_was_made_of() {
    let dir = root();
    let path = dir.root().join("remote.git");
    assert_eq!(path_of_file_url(&file_url(&path)), path);
    assert_eq!(
        path_of_file_url("/plain/path"),
        PathBuf::from("/plain/path")
    );
}

/// The host's own filesystem (no root), for real paths.
pub(crate) fn fs() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).unwrap())
}

/// A temporary root, removed when dropped.
pub(crate) fn root() -> Rooted {
    Rooted::temp().unwrap()
}

pub(crate) fn mkdirs(path: impl AsRef<Path>) {
    fs().create_dir_all(path.as_ref(), Mode::from_bits(0o777))
        .expect("a directory");
}

/// A file with this content, its directory made.
pub(crate) fn put(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
    put_mode(path, bytes, 0o644);
}

/// A file with this content and mode, its directory made.
pub(crate) fn put_mode(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>, mode: u32) {
    if let Some(parent) = path.as_ref().parent() {
        mkdirs(parent);
    }
    fs().write_atomic(
        path.as_ref(),
        bytes.as_ref(),
        Perms::Exact(Mode::from_bits(mode)),
    )
    .expect("a file");
}

/// A program that runs `text`, a script for `sh`: written beside the program
/// and linked to a shim, so no file the test wrote is exec'd (ETXTBSY). The
/// only way a test makes a file to run; its directory made. The program's
/// path is returned: it is the path given on unix, and `<path>.exe` on
/// Windows, so a test that runs it by path runs the returned one.
///
/// Where the host cannot run one (`install_program` refuses `Unsupported`)
/// it panics with [`UNSUPPORTED`] and the reason: a plain test asks
/// [`runs_scripts`] first and never gets here, and the feature runner calls
/// the scenario whose step did skipped (`gherkin_common::run_feature`).
pub(crate) fn put_program(path: impl AsRef<Path>, text: &str) -> PathBuf {
    if let Some(parent) = path.as_ref().parent() {
        mkdirs(parent);
    }
    match fixture_program::install_program(&*fs(), path.as_ref(), text) {
        Ok(program) => program,
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => panic!("{UNSUPPORTED}{e}"),
        Err(e) => panic!("a program: {e:?}"),
    }
}

/// Whether a program [`put_program`] made at `path` is there: the file
/// itself, or (Windows) its `<path>.exe`.
pub(crate) fn program_exists(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    let mut exe = path.as_os_str().to_owned();
    exe.push(".exe");
    exists(path) || exists(PathBuf::from(exe))
}

/// How [`put_program`]'s panic begins where the host runs no fake program:
/// what follows it is the reason a skipped scenario is said with.
pub(crate) const UNSUPPORTED: &str = "unsupported on this host: ";

pub(crate) fn set_mode(path: impl AsRef<Path>, mode: u32) {
    fs().set_permissions(path.as_ref(), Mode::from_bits(mode))
        .expect("a mode");
}

/// The permission bits; none where the host has none.
pub(crate) fn mode_of(path: impl AsRef<Path>) -> Option<u32> {
    let meta = fs().metadata(path.as_ref()).ok()?;
    meta.mode.map(|m| m.bits())
}

/// A file's size and its modification time; none where it is not there.
pub(crate) fn size_and_modified(path: impl AsRef<Path>) -> Option<(u64, std::time::SystemTime)> {
    let meta = fs().metadata(path.as_ref()).ok()?;
    Some((meta.len, meta.modified))
}

pub(crate) fn read(path: impl AsRef<Path>) -> std::io::Result<String> {
    fs().read_to_string(path.as_ref())
}

pub(crate) fn read_bytes(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    fs().read(path.as_ref())
}

pub(crate) fn exists(path: impl AsRef<Path>) -> bool {
    fs().exists(path.as_ref()).unwrap_or(false)
}

/// Whether a directory is there, links followed.
pub(crate) fn is_dir(path: impl AsRef<Path>) -> bool {
    fs().metadata(path.as_ref())
        .is_ok_and(|meta| meta.kind == Kind::Dir)
}

pub(crate) fn remove(path: impl AsRef<Path>) {
    fs().remove_file(path.as_ref()).expect("a file to remove");
}

/// A directory and everything below it.
pub(crate) fn remove_tree(path: impl AsRef<Path>) {
    fs().remove_dir_all(path.as_ref())
        .expect("a directory to remove");
}

/// A directory and everything below it, removed while a process still
/// writing into it may refill it once more (a live daemon's last round
/// before it sees its home gone, CI on macOS 2026-11-19): a removal that
/// finds it refilled (`DirectoryNotEmpty`) is made again, at most
/// [`SETTLE_TRIES`] times.
pub(crate) fn remove_tree_settling(path: impl AsRef<Path>) {
    remove_tree_settling_by(path.as_ref(), |dir| fs().remove_dir_all(dir));
}

/// How many removals [`remove_tree_settling`] makes.
const SETTLE_TRIES: u32 = 20;

/// Whether a removal failed for a reason that passes: the directory refilled
/// under it, or (on Windows, which cannot remove a file a process holds
/// open) a file is still in use by a process on its way out.
fn passes(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::DirectoryNotEmpty
        || (os::host().flavor() == os::Flavor::Windows
            && matches!(error.raw_os_error(), Some(5 | 32 | 145)))
}

/// [`remove_tree_settling`], each removal made by `remove`.
fn remove_tree_settling_by(path: &Path, mut remove: impl FnMut(&Path) -> std::io::Result<()>) {
    let tries = if os::host().flavor() == os::Flavor::Windows {
        SETTLE_TRIES * 10
    } else {
        SETTLE_TRIES
    };
    for _ in 1..tries {
        match remove(path) {
            Err(error) if passes(&error) => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            done => return done.expect("a directory to remove"),
        }
    }
    remove(path).expect("a directory to remove");
}

/// The same: the race forced, its first removal finding the directory
/// refilled.
#[test]
fn a_tree_refilled_under_its_removal_is_removed_again() {
    let root = root();
    let dir = root.root().join("refilled");
    put(dir.join("a/b.txt"), "b");
    let mut made = 0;
    remove_tree_settling_by(&dir, |dir| {
        made += 1;
        if made == 1 {
            return Err(std::io::Error::from(std::io::ErrorKind::DirectoryNotEmpty));
        }
        fs().remove_dir_all(dir)
    });
    assert_eq!(made, 2);
    assert!(!exists(&dir), "it is gone");
}

pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) {
    fs().rename(from.as_ref(), to.as_ref()).expect("a rename");
}

pub(crate) fn canonical(path: impl AsRef<Path>) -> PathBuf {
    fs().canonicalize(path.as_ref()).expect("a real path")
}

/// The paths directly in a directory; none where it cannot be read.
pub(crate) fn children(path: impl AsRef<Path>) -> Vec<PathBuf> {
    let Ok(entries) = fs().read_dir(path.as_ref()) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .map(|e| path.as_ref().join(e.name))
        .collect()
}

/// A file opened to append to (its times set, say).
pub(crate) fn open_append(path: impl AsRef<Path>) -> std::io::Result<File> {
    fs().open(path.as_ref(), Open::Append(Mode::FILE))
}

/// A file opened for reading.
pub(crate) fn open_read(path: impl AsRef<Path>) -> std::io::Result<File> {
    fs().open(path.as_ref(), Open::Read)
}

/// A copy of a file, its mode kept.
pub(crate) fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) {
    let fs = fs();
    let bytes = fs.read(from.as_ref()).expect("a file");
    let mode = fs
        .metadata(from.as_ref())
        .ok()
        .and_then(|meta| meta.mode)
        .unwrap_or(Mode::FILE);
    fs.write_atomic(to.as_ref(), &bytes, Perms::Exact(mode))
        .expect("a file copy");
}

/// The host's `PATH` with every directory holding one of the companions
/// ctxloom ships (`ltk`, `taskloom`, `reprise`) left out, after `first`: a
/// first init offers each shipped companion it finds, so a test that answers
/// init's questions must not depend on what this machine has installed.
pub(crate) fn path_without_shipped_companions(first: &[PathBuf]) -> String {
    let host = crate::tests::host_var("PATH").unwrap_or_default();
    let mut paths: Vec<PathBuf> = first.to_vec();
    paths.extend(search_path(&host).into_iter().filter(|dir| {
        !["ltk", "taskloom", "reprise", "ctxloom-companion-local-pins"]
            .iter()
            .any(|program| program_exists(dir.join(program)))
    }));
    std::env::join_paths(paths)
        .expect("a PATH")
        .to_string_lossy()
        .into_owned()
}

/// The directories of a `PATH`, as the host reads one.
pub(crate) fn search_path(path: &std::ffi::OsStr) -> Vec<PathBuf> {
    os::host().flavor().split_search_path_os(path)
}

/// A session's directory: `<ctxloom home>/projects/<project id>/sessions/<harp>`,
/// the ctxloom home being `<user home>/.ctxloom` and the id the one in
/// `project`'s marker, which a seeded or run session writes. Spelled out
/// here, not asked of the code under test.
pub(crate) fn session_dir(user_home: &Path, project: &Path, harp: &str) -> PathBuf {
    sessions_dir(user_home, project).join(harp)
}

/// The directory holding `project`'s sessions' directories.
pub(crate) fn sessions_dir(user_home: &Path, project: &Path) -> PathBuf {
    user_home
        .join(".ctxloom/projects")
        .join(project_id(project))
        .join("sessions")
}

/// The directory holding `project`'s sessions' checkouts, in its entry:
/// `<ctxloom home>/projects/<project id>/worktrees`.
pub(crate) fn worktrees_dir(user_home: &Path, project: &Path) -> PathBuf {
    user_home
        .join(".ctxloom/projects")
        .join(project_id(project))
        .join("worktrees")
}

/// A session's lock: `<ctxloom home>/projects/<project id>/locks/<harp>.lock`.
pub(crate) fn session_lock(user_home: &Path, project: &Path, harp: &str) -> PathBuf {
    user_home
        .join(".ctxloom/projects")
        .join(project_id(project))
        .join("locks")
        .join(format!("{harp}.lock"))
}

/// The entries of `project`'s sessions directory: none while its marker is
/// not written or nothing was made.
pub(crate) fn session_entries(user_home: &Path, project: &Path) -> Vec<PathBuf> {
    match try_project_id(project) {
        Some(_) => children(sessions_dir(user_home, project)),
        None => Vec::new(),
    }
}

/// Whether no session directory was made for `project`: its marker is not
/// written, or its sessions directory is absent.
pub(crate) fn no_sessions(user_home: &Path, project: &Path) -> bool {
    !exists(project.join(".ctxloom/project")) || !exists(sessions_dir(user_home, project))
}

/// The id in `project`'s marker, none while the marker is not written.
pub(crate) fn try_project_id(project: &Path) -> Option<String> {
    read(project.join(".ctxloom/project"))
        .ok()
        .map(|id| id.trim().to_string())
}

/// The id in `project`'s marker (`.ctxloom/project`).
pub(crate) fn project_id(project: &Path) -> String {
    let marker = project.join(".ctxloom/project");
    read(&marker)
        .unwrap_or_else(|e| panic!("{}: {e}", marker.display()))
        .trim()
        .to_string()
}
