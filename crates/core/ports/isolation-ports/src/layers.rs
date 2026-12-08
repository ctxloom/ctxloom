//! Layer-declared mounts: a layer is compiled code that knows which host
//! paths its tool needs to work in a container (git needs the common git
//! directory of a project whose `.git` is a file). It is not a user choice and
//! is not configured; no user input reaches it.
//!
//! A [`LayerMount`] can be built only inside this module tree
//! ([`LayerMount::declared`] is crate-private), so a mount of the `Layer` kind
//! names a declaration and never a path string. Its target is always the
//! identity image of its host path: a tool's own absolute paths (a gitfile)
//! must resolve inside as they do on the host.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

use crate::{Access, HostTree, WalkRefusal};

pub(crate) mod git;
pub(crate) mod guest;
pub(crate) mod secrets;
pub(crate) mod session;

pub use git::{git_dirs, GitDirs, GitLayer};
pub use guest::{GuestBinaryLayer, GUEST_TARGET};
pub use secrets::SecretFilesLayer;
pub use session::SessionHomeLayer;

/// A layer's name, as a notice and `doctor --check container` print it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerName(&'static str);

impl LayerName {
    pub(crate) const fn new(name: &'static str) -> LayerName {
        LayerName(name)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

/// One host path a layer needs, where it shows in the container, its access
/// and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerMount {
    layer: LayerName,
    host: String,
    target: String,
    access: Access,
    why: String,
}

impl LayerMount {
    pub(crate) fn declared(
        layer: LayerName,
        host: String,
        access: Access,
        why: String,
    ) -> LayerMount {
        LayerMount {
            layer,
            target: host.clone(),
            host,
            access,
            why,
        }
    }

    /// A mount of `host` shown at `target`, which is not its identity path (a
    /// secret file at `/run/secrets/NAME`).
    pub(crate) fn declared_at(
        layer: LayerName,
        host: String,
        target: String,
        access: Access,
        why: String,
    ) -> LayerMount {
        LayerMount {
            layer,
            host,
            target,
            access,
            why,
        }
    }

    pub fn layer(&self) -> LayerName {
        self.layer
    }

    /// The host path.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Where the container shows it: the identity image of the host path,
    /// but for a layer whose tool is not told a host path (a secret file).
    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn access(&self) -> Access {
        self.access
    }

    /// One line, for the launch notice and `doctor --check container`.
    pub fn why(&self) -> &str {
        &self.why
    }
}

/// An implicit mount a run always has (the project, or the checkout and the
/// live project): its host path and access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImplicitMount {
    pub host: String,
    pub access: Access,
}

/// What a layer is asked about: the implicit mounts of the run.
#[derive(Clone, Copy, Debug)]
pub struct LayerAt<'a> {
    pub implicit: &'a [ImplicitMount],
}

/// A layer. Built into the layer list in one place (`targets::selection`).
pub trait MountLayer: Send + Sync {
    fn name(&self) -> LayerName;
    /// The host directories this layer needs beyond (or with more access
    /// than) the implicit mounts give.
    fn mounts(&self, at: &LayerAt, tree: &dyn HostTree) -> Result<Vec<LayerMount>, LayerRefusal>;
}

/// What every layer declared for one run, in layer order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerMounts {
    mounts: Vec<LayerMount>,
}

impl LayerMounts {
    /// No layer declared a mount.
    pub fn empty() -> LayerMounts {
        LayerMounts::default()
    }

    /// Ask each layer in order; the first refusal ends it.
    pub fn ask(
        layers: &[&dyn MountLayer],
        at: &LayerAt,
        tree: &dyn HostTree,
    ) -> Result<LayerMounts, LayerRefusal> {
        let mut mounts = Vec::new();
        for layer in layers {
            mounts.extend(layer.mounts(at, tree)?);
        }
        Ok(LayerMounts { mounts })
    }

    pub fn is_empty(&self) -> bool {
        self.mounts.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &LayerMount> {
        self.mounts.iter()
    }
}

/// Why a layer could not say what its tool needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerRefusal {
    /// A link or a non-directory on the path to a layer's entry, or an
    /// unreadable tree.
    Walk(WalkRefusal),
    /// A gitfile whose git directory or `commondir` does not resolve to an
    /// existing directory.
    GitDirUnresolved { project: String, path: String },
    /// The session home of a contained child is not a plain directory.
    SessionHomeUnavailable { path: String },
    /// A secret file a contained child's environment is read from is not a
    /// plain file.
    SecretFileUnavailable { path: String },
    /// The guest binary a contained child runs ctxloom from is not a plain
    /// file.
    GuestUnavailable { path: String },
}

impl From<WalkRefusal> for LayerRefusal {
    fn from(refusal: WalkRefusal) -> LayerRefusal {
        LayerRefusal::Walk(refusal)
    }
}

impl fmt::Display for LayerRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for LayerRefusal {}

impl Diagnostic for LayerRefusal {
    fn code(&self) -> &str {
        match self {
            LayerRefusal::Walk(w) => w.code(),
            LayerRefusal::GitDirUnresolved { .. } => code!("git-dir-unresolved"),
            LayerRefusal::SessionHomeUnavailable { .. } => code!("session-home-unavailable"),
            LayerRefusal::SecretFileUnavailable { .. } => code!("secret-file-unavailable"),
            LayerRefusal::GuestUnavailable { .. } => code!("guest-unavailable"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            LayerRefusal::Walk(w) => w.args(),
            LayerRefusal::GitDirUnresolved { project, path } => vec![
                ("project", project.as_str().into()),
                ("path", path.as_str().into()),
            ],
            LayerRefusal::SessionHomeUnavailable { path }
            | LayerRefusal::SecretFileUnavailable { path }
            | LayerRefusal::GuestUnavailable { path } => vec![("path", path.as_str().into())],
        }
    }
}

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(LayerRefusal::GitDirUnresolved {
            project: "/w/proj".to_string(),
            path: "/r/.git/worktrees/proj".to_string(),
        }),
        Box::new(LayerRefusal::SessionHomeUnavailable {
            path: "/h/.ctxloom/projects/p/sessions/kid/home".to_string(),
        }),
        Box::new(LayerRefusal::SecretFileUnavailable {
            path: "/h/.config/secrets/token".to_string(),
        }),
        Box::new(LayerRefusal::GuestUnavailable {
            path: "/h/.local/lib/ctxloom/ctxloom-guest".to_string(),
        }),
    ]
}
