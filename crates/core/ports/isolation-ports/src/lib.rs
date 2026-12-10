//! The ports isolation needs from outside. Each is a trait a driven adapter
//! implements; nothing here does I/O.
//!
//! - [`Workspaces`]: prepare, list and reclaim the workspace axis's
//!   checkouts (`worktree-git`). A prepared workspace is a git worktree on
//!   the session's own branch for its agent, under ctxloom's home and
//!   outside the project ([`session_worktrees`]); the scratch checkouts a
//!   crashed run left behind are found, inspected and removed through it.
//! - [`ContainerRuntimes`]: the runtime axis's facts about this machine
//!   (`container-runtime`): whether this process is inside a container, which
//!   runtimes are installed and reachable.
//! - [`Backends`]: the engines `container` may be asked about.
//! - [`Companions`]: the tooling the registered companions declare.

use std::path::{Path, PathBuf};

mod chosen;
mod container_releases;
mod ensure;
mod host_tree;
mod images;
mod layers;
mod maps;
mod plan_types;
mod project_maps;
mod sources;
#[cfg(any(test, feature = "test-support"))]
#[path = "tree_fake_test_support.rs"]
mod tree_fake_test_support;
#[cfg(any(test, feature = "test-support"))]
pub use tree_fake_test_support::{FakeTree, OnCreate};
mod worktree;

pub use chosen::{Chosen, Mask, MaskShape, Protected};
pub use container_releases::{ContainerReleased, ContainerReleases};
pub use ensure::{ensure_and_replan, ensure_leaves, EnsureRefusal};
pub use images::{
    identity, is_image_ref, source_of, tag, Devcontainer, ImageChoice, ImageError, Images, Source,
};
pub use layers::{
    git_dirs, GitDirs, GitLayer, GuestBinaryLayer, ImplicitMount, LayerAt, LayerMount, LayerMounts,
    LayerName, LayerRefusal, MountLayer, SecretFilesLayer, SessionHomeLayer, GUEST_TARGET,
};
pub use maps::plan;
pub use plan_types::{
    DroppedMap, Ensure, MountKind, MountPlan, Origin, PlanInput, PlanRefusal, PlannedMount,
    RunShape, SensitiveSet,
};
pub use project_maps::{
    bind, Access, HomeView, MapsFor, MapsIgnored, ProjectMapSource, ProjectMaps, RegisteredIds,
    UserMap,
};

pub use host_tree::{walk, HostTree, TreeError, TreeKind, WalkRefusal, Walked};
pub use sources::{check_source, Platform, SourceRefusal, SourceRules, SYSTEM_ROOTS};
pub use worktree::WorktreeUnavailable;

use coded_diagnostic::Diagnostic;

/// One value of every error this crate raises, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let mut all = images::diagnostic_samples();
    all.extend(sources::diagnostic_samples());
    all.extend(host_tree::diagnostic_samples());
    all.extend(layers::diagnostic_samples());
    all.extend(ensure::diagnostic_samples());
    all.extend(plan_types::diagnostic_samples());
    all.extend(worktree::diagnostic_samples());
    all
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// Why an adapter could not do what it was asked: its own diagnostic.
pub type Failure = Box<dyn Diagnostic>;

/// Where ctxloom keeps one project's checkouts (owner ruling 2026-11-12,
/// Q1): under its home, outside the project, so an engine in a checkout does
/// not also read the project's own `CLAUDE.md` above it, and nothing in the
/// project moves under it; in the project's own entry,
/// `<home>/projects/<project-id>/worktrees` (owner ruling 2026-12-09), so
/// everything of a project is in one place and renaming the project's id
/// moves its checkouts with it. `home` is the ctxloom state directory,
/// `~/.ctxloom` on a default install.
pub fn worktrees_root(home: &Path, project_id: &str) -> PathBuf {
    home.join(PROJECTS).join(project_id).join(WORKTREES)
}

/// Where a project's checkouts were kept before they moved into its entry,
/// `<home>/worktrees/<project-id>`: what the daemon-start move empties, and
/// nothing makes any more.
pub fn legacy_worktrees_root(home: &Path, project_id: &str) -> PathBuf {
    home.join(WORKTREES).join(project_id)
}

/// The project whose checkouts `path` is in, when it is one of ctxloom's
/// (or within one): inside some project's [`worktrees_root`], or inside a
/// [`legacy_worktrees_root`] not yet moved. Either tree is wholly ctxloom's,
/// so a worktree in it is never a person's. Neither checkouts directory
/// itself is a checkout. A pure reading of the path's spelling.
pub fn checkout_project(home: &Path, path: &Path) -> Option<String> {
    let name = |c: std::path::Component<'_>| c.as_os_str().to_string_lossy().into_owned();
    if let Ok(rest) = path.strip_prefix(home.join(WORKTREES)) {
        let mut parts = rest.components();
        let project = parts.next().map(name)?;
        return parts.next().map(|_| project);
    }
    let mut parts = path.strip_prefix(home.join(PROJECTS)).ok()?.components();
    let project = parts.next().map(name)?;
    let worktrees = parts.next()?;
    (worktrees.as_os_str() == WORKTREES && parts.next().is_some()).then_some(project)
}

/// The home's directory of project entries.
const PROJECTS: &str = "projects";

/// The checkouts' directory: in a project's entry, and (legacy) in the home.
const WORKTREES: &str = "worktrees";

/// One session's checkouts: `<worktrees_root>/<harp>`, a [`Request`]'s
/// `work_dir`; its agent's checkout is `<that>/<agent>`.
pub fn session_worktrees(home: &Path, project_id: &str, harp: &str) -> PathBuf {
    worktrees_root(home, project_id).join(harp)
}

/// What a workspace is asked for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Request {
    /// The project's directory (a git repository, or not).
    pub project_dir: String,
    /// The session's checkouts directory, [`session_worktrees`]: under
    /// ctxloom's home, `<home>/projects/<project-id>/worktrees/<harp>`,
    /// never under the project. The agent's checkout is `<work_dir>/<agent>`.
    pub work_dir: String,
    /// The agent the checkout is for; it names the checkout and its branch.
    pub agent: String,
    /// The paths ctxloom writes into a working tree, hidden from the
    /// project's git status by its shared exclude file.
    pub artifact_patterns: Vec<String>,
}

/// A checkout prepared for an agent.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Checkout {
    pub path: String,
    /// The session's own branch for its agent (`ctxloom/<harp>/<agent>`).
    pub branch: String,
    /// The repository it was cut from.
    pub repo_dir: String,
    /// Whether this is an earlier run's own checkout, re-entered in place.
    pub reused: bool,
}

/// One scratch checkout under a session's checkouts directory.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Scratch {
    pub harp: String,
    pub path: String,
}

/// Whether a checkout holds anything worth keeping.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Safety {
    Clean,
    /// Uncommitted changes, gitignored files, or a state git would not
    /// answer for: why. An unreadable state is never read as clean.
    Unsafe(String),
}

/// What a checkout is, asked of git without changing anything.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Standing {
    /// The repository it belongs to could not be resolved: why.
    Unresolved(String),
    Resolved {
        repo_dir: String,
        safety: Safety,
    },
}

/// What removing a checkout came to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Removal {
    Removed,
    /// Left in place, and why. Removal is never forced.
    Left(String),
}

/// A file a launch places in a checkout: its path relative to the checkout,
/// its bytes, and whether it is written executable (a skill's file its
/// sidecar declares).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedFile {
    pub rel: String,
    pub bytes: Vec<u8>,
    pub executable: bool,
}

impl PlacedFile {
    /// A file that is not executable.
    pub fn plain(rel: &str, bytes: &[u8]) -> PlacedFile {
        PlacedFile {
            rel: rel.to_string(),
            bytes: bytes.to_vec(),
            executable: false,
        }
    }
}
/// The workspace axis.
pub trait Workspaces {
    /// A worktree for `request.agent` on its own branch in `request.work_dir`.
    /// None that cannot be had is a [`WorktreeUnavailable`] refusal, never a
    /// fall back to the live project. An earlier run's own checkout at the
    /// agent's path is re-entered; anything else at that path is a refusal
    /// (the `Err`), never a degrade and never adopted.
    fn prepare(&self, request: &Request) -> Result<Checkout, Failure>;

    /// Whether the project holds session `harp` at all: its directory, or
    /// the lock its state is read from.
    fn session_known(&self, harp: &str) -> Result<bool, Failure>;

    /// The scratch checkouts under the project's sessions' checkouts
    /// directories ([`worktrees_root`]): one session's, or every session's.
    fn scratch(&self, harp: Option<&str>) -> Result<Vec<Scratch>, Failure>;

    /// Write `files` into the checkout at `checkout`, its directories made:
    /// what a launch carries that its engine reads only from where it works,
    /// each executable where it says so. A path that is not plainly relative
    /// is refused, and nothing outside it written.
    fn place_files(&self, checkout: &str, files: &[PlacedFile]) -> Result<(), Failure>;

    /// Take out of the checkout at `checkout` the files at `rels` that a
    /// launch placed there, best effort, so they do not keep it from being
    /// removed (git counts an excluded file as work).
    fn remove_files(&self, checkout: &str, rels: &[String]);

    /// What `path` is, changing nothing.
    fn inspect(&self, path: &str) -> Standing;

    /// Remove the checkout WIP-safely (nested worktrees first, each checked;
    /// never forced), and say whether it is gone.
    fn remove(&self, repo_dir: &str, path: &str) -> Removal;
}

/// A container runtime installed on this machine.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RuntimeFacts {
    /// The runtime's name, one of [`ContainerRuntimes::known`].
    pub name: String,
    /// Whether its daemon answered.
    pub reachable: bool,
}

/// The runtime axis's facts about this machine.
pub trait ContainerRuntimes {
    /// The names the machine's runtimes are known by, in preference order.
    fn known(&self) -> Vec<String>;

    /// Why this process looks to be inside a container (the markers that
    /// matched); empty when it is not.
    fn in_container(&self) -> Vec<String>;

    /// The runtimes installed, in preference order, each probed.
    fn installed(&self) -> Vec<RuntimeFacts>;

    /// The runtime a rootless container runs under: the one selection of it,
    /// the daemon's start of a contained child and `container build` alike.
    /// None when no installed runtime that answers is rootless.
    fn rootless_runtime(&self) -> Option<String>;

    /// Whether a container of `image` under `runtime` shares a directory with
    /// the host: `ok`, `mismatch: ...` or `unprobed: ...`.
    fn shared_fs(&self, runtime: &str, image: &str) -> String;
}

/// The engines a `container` command may be asked about.
pub trait Backends {
    /// Every engine's name.
    fn names(&self) -> Vec<String>;

    /// The engine a bare command means: the configured default, else the
    /// first engine. None when there are no engines.
    fn default_backend(&self) -> Option<String>;
}

/// One companion's declaration of the tools its content needs in the agent
/// image.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tooling {
    /// The companion's ref, so every proposed change traces to it.
    pub source: String,
    pub content: String,
}

/// The registered companions' declarations. Only a REGISTERED companion is
/// ever run; one nobody registered declares nothing.
pub trait Companions {
    fn tooling(&self) -> Result<Vec<Tooling>, Failure>;
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
