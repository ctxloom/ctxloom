//! The ports the core needs from outside: the project's content tree and its
//! config layers (S1), and what the write side adds to them (S2): changes to a
//! bundle's tree, the user's own files (export and import), the config layers
//! written, an editor run, and a companion probed. The library read model holds
//! no path and reads no file; an adapter (`content-fs`, `config-files`,
//! `editor-process`, `companion-probe`) does, and hands the text and the bytes
//! over.

mod operation;
mod scan;
mod vcs;

use std::collections::BTreeMap;

use coded_diagnostic::Diagnostic;

pub use operation::{
    Base, Operated, Operation, Operations, Point, LOCK_DIR, STAGING_DIR, STATE_DIR, TRASH_DIR,
};
pub use scan::{LibraryScanner, LIBRARY_PATHS};
pub use vcs::{Checkout, Commit, Integrated, LibraryVcs, Revision};

/// Why an adapter could not do what it was asked: its own diagnostic.
pub type Failure = Box<dyn Diagnostic>;

/// What a reader of the home library asks first: whether the home's layout may be read at all.
/// It refuses a home that still holds its files at the old place, so a reader never sees an
/// empty home where there is an unmigrated one.
pub type LayoutGuard = std::sync::Arc<dyn Fn() -> Result<(), Failure> + Send + Sync>;

/// A bundle's files by path relative to the bundle (`bundle.yaml`,
/// `fragments/solid.md`, `skills/code-reviewer/.meta.yaml`), slash separated.
pub type TreeFiles = BTreeMap<String, Vec<u8>>;

/// A file to put somewhere: its path below the directory it lands in, slash
/// separated.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Put {
    pub path: String,
    pub bytes: Vec<u8>,
    /// Whether it carries the execute bits.
    pub executable: bool,
}

impl Put {
    /// A plain file.
    pub fn file(path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Put {
        Put {
            path: path.into(),
            bytes: bytes.into(),
            executable: false,
        }
    }
}

/// One change to a bundle's tree.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Change {
    /// A file written whole (replacing the one there), its directories made.
    Write(Put),
    /// A file taken away; no error where it is not there.
    Remove { path: String },
    /// A directory taken away with everything in it; no error where it is not
    /// there.
    RemoveDir { path: String },
}

/// The project's authored bundles: `<app dir>/content/bundles/v2/<name>/`,
/// where a directory holding a `bundle.yaml` is a bundle (and everything
/// below it is its items), however deep its name's path is.
pub trait ContentRepo {
    /// The text of the tree's MCP secrets overlay for the server `server` of
    /// the bundle `bundle` (`secrets/<bundle>/<server>.yaml` beside the
    /// bundles, D-secrets), none where there is none. Two bundles' servers of
    /// one name have overlays of their own. A tree without an overlay (every
    /// project's) holds none.
    fn secret_overlay(&self, bundle: &str, server: &str) -> Result<Option<String>, Failure> {
        let _ = (bundle, server);
        Ok(None)
    }

    /// Write the overlay of `server` of `bundle` whole (`secrets/<bundle>/<server>.yaml`, private),
    /// before the bundle's file that names its references is written. Whether the tree keeps an
    /// overlay at all: a tree that does not (every project's) writes none and answers false, and
    /// its values stay in the file.
    fn write_secret_overlay(
        &self,
        bundle: &str,
        server: &str,
        text: &str,
    ) -> Result<bool, Failure> {
        let _ = (bundle, server, text);
        Ok(false)
    }

    /// Whether the bundles directory is there at all.
    fn has_root(&self) -> Result<bool, Failure>;

    /// The names of the bundles (their paths below the root, slash
    /// separated), sorted. None when the root is not there.
    fn bundle_names(&self) -> Result<Vec<String>, Failure>;

    /// The files of the bundle `name`'s tree.
    fn read_tree(&self, name: &str) -> Result<TreeFiles, Failure>;

    /// Where the bundle's `bundle.yaml` is, as the user is shown it.
    fn manifest_path(&self, name: &str) -> String;

    /// Apply `changes` to the tree of the bundle `name`, in order, each file
    /// written atomically and its directories made. A path that is absolute,
    /// climbs out of the bundle or goes through a link is refused before
    /// anything is changed.
    fn apply(&self, name: &str, changes: &[Change]) -> Result<(), Failure>;

    /// Claim the directory of a new bundle in one step (a race between two
    /// creators has one winner): true when this call made it, false when
    /// anything was there already.
    fn claim(&self, name: &str) -> Result<bool, Failure>;

    /// Take the bundle's whole tree away; no error where it is not there.
    fn remove_bundle(&self, name: &str) -> Result<(), Failure>;

    /// Where the bundle's directory is, as the user is shown it.
    fn bundle_dir(&self, name: &str) -> String;

    /// Where the bundle `name` is in ANOTHER tree, the one whose `.ctxloom`
    /// is `app_dir` (the same place below it), as the user is shown it.
    fn bundle_dir_in(&self, app_dir: &str, name: &str) -> String;

    /// The bundle `name` renamed whole into ANOTHER tree (`app_dir`, its
    /// `.ctxloom`), at the same place below it, in one rename and never
    /// over what is there (step 10b, QUESTIONS 1(a)): false when something
    /// is there, and nothing was moved.
    fn move_into(&self, name: &str, app_dir: &str) -> Result<bool, Failure>;
}

/// The user's own files, outside the project's content: where a bundle is
/// exported to and imported from, a profile too, a skill's archive. Paths are
/// as the user typed them (relative to the working directory).
pub trait UserFiles {
    /// Whether anything is at `path`.
    fn exists(&self, path: &str) -> Result<bool, Failure>;

    /// Whether a directory is at `path`.
    fn is_dir(&self, path: &str) -> Result<bool, Failure>;

    /// The file's bytes.
    fn read_file(&self, path: &str) -> Result<Vec<u8>, Failure>;

    /// Every file below the directory, by path below it; links are not
    /// followed. No mode is read: a file's executability is its skill
    /// sidecar's to say (owner ruling 2026-11-12).
    fn read_tree(&self, dir: &str) -> Result<TreeFiles, Failure>;

    /// The file written whole, its directories made. With `overwrite` false
    /// nothing is replaced: the answer is false and nothing is written when
    /// a file is there.
    fn write_file(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<bool, Failure>;

    /// The files put in as the new directory `dir`, whole or not at all,
    /// never over anything there (D2's EXCEPTION for a tree written outside
    /// ctxloom's trees: staged beside it, renamed in NOREPLACE).
    fn write_tree(&self, dir: &str, files: &[Put]) -> Result<(), Failure>;
}

/// Where a program is on the user's `PATH`.
pub trait Executables {
    /// The path of the first file named `name` on the `PATH` that may be
    /// run, as it is shown; none where there is none. A `name` with a path
    /// separator is the file it names, and the `PATH` is not searched.
    fn find(&self, name: &str) -> Option<String>;
}

/// The identity git commits with where ctxloom was run: `user.name` and
/// `user.email` as git resolves them there, in the user's own environment (her
/// `HOME`, the repository's configuration, includes followed), never in
/// ctxloom's home, which `CTXLOOM_DATA_DIR` may put elsewhere. The identity a
/// session home is seeded with (owner ruling 112).
pub trait GitIdentity {
    /// Whether git knows both `user.name` and `user.email` there; false
    /// when it knows either not, or cannot be asked.
    fn is_known(&self) -> bool;
}

/// A git worktree of the project that ctxloom did not create: neither the
/// project's own checkout nor one under ctxloom's sessions' checkouts
/// (`isolation_ports::worktrees_root`). Each state is what git answered this
/// time; none when it could not be measured, never assumed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ForeignWorktree {
    pub path: String,
    /// Its branch, short (`stale-feature`); empty when detached.
    pub branch: String,
    /// Whether its branch is merged into the project's checked-out HEAD.
    pub merged: Option<bool>,
    /// Whether it holds uncommitted changes.
    pub dirty: Option<bool>,
}

/// What listing the project's foreign worktrees came to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ForeignListing {
    /// The project is not a git repository: nothing to list.
    NotARepository,
    /// git could not list them: its words.
    Unlisted(String),
    /// Every foreign worktree, sorted by path.
    Listed(Vec<ForeignWorktree>),
}

/// The project's worktrees ctxloom did not create (j001300: doctor reports
/// them, and nothing removes them). Read-only.
pub trait ForeignWorktrees {
    /// The foreign worktrees of the repository at `project_dir`.
    fn foreign(&self, project_dir: &str) -> ForeignListing;
}

/// The environment ctxloom was launched in, as far as credentials go: whether
/// a variable is exported with a value, and nothing more. The value is not on
/// offer, so no use case can print or store it.
pub trait ExportedVars {
    /// Whether `name` is exported with a non-empty value.
    fn is_exported(&self, name: &str) -> bool;
}

/// Where the configuration came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// A project's `.ctxloom` (named by `CTXLOOM_ROOT`, or found by walking
    /// up from the working directory).
    Project,
    /// No project: the home's `~/.ctxloom` alone.
    Home,
}

/// Which config file: the project's, or the home's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Project,
    Home,
}

/// One config file's text.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LayerText {
    /// The file's path, as the user is shown it.
    pub path: String,
    pub text: String,
}

/// The layered `config.yaml` files.
pub trait ConfigFiles {
    /// Where this invocation's configuration is from.
    fn source(&self) -> Source;

    /// The project's `.ctxloom` directory as shown (or the home's, with no
    /// project).
    fn app_dir(&self) -> String;

    /// The layers' files that are there, lowest first: the home's, then the
    /// project's (the home's alone with no project, and not twice when they
    /// are one file).
    fn layers(&self) -> Result<Vec<LayerText>, Failure>;

    /// The text of `scope`'s config file, if it is there.
    fn layer(&self, scope: Scope) -> Result<Option<LayerText>, Failure>;

    /// Where `scope`'s config file is, as the user is shown it.
    fn layer_path(&self, scope: Scope) -> String;

    /// `scope`'s config file written whole and atomically (its directory
    /// made); an existing file keeps its mode.
    fn write_layer(&self, scope: Scope, text: &str) -> Result<(), Failure>;

    /// The path (as `layers` shows it) of the project's own config file
    /// among the layers: none with no project, or when the project's file is
    /// the home's. A project's config may not set what only the home's may.
    fn project_layer_path(&self) -> Option<String> {
        None
    }

    /// A `CTXLOOM_ROOT` that named no directory, and so was ignored.
    fn ignored_root(&self) -> Option<String> {
        None
    }

    /// The text of the live project's `.env`, READ ONLY, for the templates of
    /// `engines.<e>.env` (owner rulings 2026-11-27, task threefold-canyon):
    /// the file at the project's root, which for a git worktree is its
    /// primary checkout's, never a copy, never `~/.env`. The caller decides
    /// whether the project is trusted before it asks to `read`: without it
    /// (an untrusted project) the file is not opened, and only whether there is
    /// one is said ([`ProjectDotenvText::Withheld`]).
    fn project_dotenv(&self, _read: bool) -> ProjectDotenvText {
        ProjectDotenvText::Absent
    }

    /// The text of the secret file `${file:PATH}` names (owner ruling
    /// 2026-12-06, task unstopped-nanometer), READ ONLY and whole: `path` is
    /// absolute or `~/...` (the user's own home), and a relative one is
    /// refused. None where there is no such file; a file that is there and
    /// cannot be read (not text, over a cap, no access) is a failure naming
    /// the path and never a byte of the file. The caller decides whether the
    /// layer that named the path is trusted before it asks.
    fn secret_file(&self, _path: &str) -> Result<Option<String>, Failure> {
        Ok(None)
    }
}

/// What the project's `.env` came to when it was asked for.
#[derive(Clone, PartialEq, Eq)]
pub enum ProjectDotenvText {
    /// There is no project, no file, or one that is not read: not a regular
    /// file, over 64 KiB, not text, or a link out of the project.
    Absent,
    /// The file's text.
    Text(String),
    /// There is a file, and it was not opened: the project is not trusted.
    Withheld,
}

impl std::fmt::Debug for ProjectDotenvText {
    /// The size alone: the file holds credentials as often as not.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectDotenvText::Absent => f.write_str("Absent"),
            ProjectDotenvText::Text(text) => write!(f, "Text({} bytes)", text.len()),
            ProjectDotenvText::Withheld => f.write_str("Withheld"),
        }
    }
}

/// Where a new project is made: the `.ctxloom` under the working directory
/// (not the one found by walking up, which may be another project's or the
/// home's).
pub trait Scaffold {
    /// That directory, as the user is shown it.
    fn app_dir(&self) -> String;

    /// Whether the file at `rel` below that directory is there.
    fn exists(&self, rel: &str) -> Result<bool, Failure>;

    /// The files written below that directory, each atomically, its
    /// directories made (mode 0644 files, 0755 directories).
    fn write(&self, files: &[Put]) -> Result<(), Failure>;

    /// Whether that directory itself is not there yet (step 10c U6: a first
    /// init's tree, created whole). False by default: a scaffold that keeps
    /// no directory is never new.
    // Equivalent: its one mutant is this default body.
    #[cfg_attr(test, mutants::skip)]
    fn is_new(&self) -> Result<bool, Failure> {
        Ok(false)
    }

    /// The bytes of the file at `rel` below that directory; none where it
    /// is not there (step 10c U5: what a write compares itself with). None
    /// by default: a scaffold that keeps no file to read reads as empty.
    // Equivalent: its one mutant is this default body.
    #[cfg_attr(test, mutants::skip)]
    fn read(&self, rel: &str) -> Result<Option<Vec<u8>>, Failure> {
        let _ = rel;
        Ok(None)
    }
}

/// An editor to run: a program and the arguments that come before the file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EditorCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// The user's editor.
pub trait Editor {
    /// `content` handed to the editor in a file named `file_name`, and what
    /// the editor left in it. The file is removed afterwards.
    fn edit(
        &self,
        command: &EditorCommand,
        file_name: &str,
        content: &str,
    ) -> Result<String, Failure>;

    /// The editor opened on the file at `path`, which it edits in place.
    fn open(&self, command: &EditorCommand, path: &str) -> Result<(), Failure>;
}

/// Where a companion is probed (D1): the caller's environment and the
/// directory it runs in, handed in with every call, never a snapshot the
/// adapter holds, so the same probe serves whoever calls it from wherever
/// the agent runs (OD-8). Its `Debug` names the variables and withholds every
/// value (the environment may hold a secret).
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ProbeSite {
    /// The environment the program runs in, exactly; its `PATH` is where the
    /// program is found.
    pub env: Vec<(String, String)>,
    /// The directory it runs in: the caller's project root (its working
    /// directory where there is no project).
    pub cwd: String,
}

impl std::fmt::Debug for ProbeSite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("ProbeSite")
            .field("env", &names)
            .field("cwd", &self.cwd)
            .finish()
    }
}

/// What asking a companion's program for its loadout came to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CompanionLoadout {
    /// It printed a loadout document: its text.
    Loaded(String),
    /// Its program is not on the site's `PATH`.
    Absent,
    /// It ran and exited with a status other than success: the program is
    /// there and offers no loadout. The status, as shown.
    NoLoadout(String),
    /// It ran, succeeded and printed nothing.
    Silent,
    /// It could not be run, was killed, or took too long: what happened.
    ProbeFailed(String),
}

/// A companion's program, found and asked (Go's `companions.Verify` and
/// `Prober.ProbeCompanionLoadouts`): the one place a companion is run, for
/// every caller (OD-8). A program is named, never a path: it is found on the
/// `PATH` of the site it is asked at (OD-10).
pub trait CompanionProbe {
    /// The path `program` resolves to on `site`'s `PATH`: looked for, never
    /// run; none where it is not there.
    fn find(&self, program: &str, site: &ProbeSite) -> Option<String>;

    /// `<program> loadout --format yaml`, the program found on `site`'s
    /// `PATH` and run in `site.cwd` with `site.env` exactly, bounded in time.
    /// Never fatal: every way it can fail is an outcome.
    fn loadout(&self, program: &str, site: &ProbeSite) -> CompanionLoadout;
}

/// The project's regenerable cache (`.ctxloom/cache`): measured and removed
/// by path below the app dir, nothing else (S12, `ctxloom project clean`).
pub trait ProjectCache {
    /// The project's `.ctxloom` directory, as the user is shown it.
    fn app_dir(&self) -> String;

    /// The bytes of the files below `rel` (a file's own size); none where
    /// nothing is at `rel`. A file that vanishes mid-walk counts nothing.
    fn measure(&self, rel: &str) -> Result<Option<u64>, Failure>;

    /// Every file at or below `rel` (links not followed), each as its path
    /// below the app dir and the content id of the bytes read there: what
    /// removing `rel` takes, for the removal to be refused when it is not
    /// what is there then. None where nothing is at `rel`.
    fn identify(&self, rel: &str) -> Result<Vec<Base>, Failure>;

    /// Everything at `rel` removed; nothing there is not a failure.
    fn remove(&self, rel: &str) -> Result<(), Failure>;
}

/// Whether `name` is a slash-separated relative path of plain segments: not
/// empty, not absolute, and no empty, `.` or `..` segment, so it cannot climb
/// out of the directory it is joined to. The same on every host: a backslash
/// (Windows' separator, so `a\..\b` would climb there) and a drive prefix
/// (`C:`, rooted there) are refused on Linux too. An adapter adds what its
/// own filesystem also refuses (a NUL). Windows' own name rules are held on
/// every host too: no `:` (NTFS reads `name:stream` as an alternate data
/// stream), no reserved device name (`NUL`, `CON`, `PRN`, `AUX`, `COM1-9`,
/// `LPT1-9`, with or without an extension), and no segment ending in a dot or
/// a space (Windows drops it, so two names become one).
pub fn is_plain_relative(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && !has_drive_prefix(name)
        && !name.split('/').any(|part| {
            part.is_empty()
                || part == "."
                || part == ".."
                || part.ends_with('.')
                || part.ends_with(' ')
                || is_reserved_device(part)
        })
}

/// Whether a segment's stem (before its first dot) is a Windows device name.
fn is_reserved_device(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    let upper = stem.to_ascii_uppercase();
    match upper.as_str() {
        "NUL" | "CON" | "PRN" | "AUX" => true,
        _ => {
            (upper.starts_with("COM") || upper.starts_with("LPT"))
                && upper.len() == 4
                && matches!(upper.as_bytes()[3], b'1'..=b'9')
        }
    }
}

/// Whether `name` starts with a Windows drive, a letter and a colon.
fn has_drive_prefix(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
