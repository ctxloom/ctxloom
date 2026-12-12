//! The value types of the mount plan: what `plan` is given and returns, and
//! why it refuses. Nothing here does I/O.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

use crate::{Chosen, LayerName, LayerRefusal, Mask, WalkRefusal};

/// What a mount is there for. A closed set: a mount of any other kind cannot
/// be built, so a source that is none of them is a plan bug.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MountKind {
    Project,
    LiveProject,
    Checkout,
    Layer,
    Mapped,
    /// Unversioned private state of `.ctxloom`, read-only over itself.
    PrivateState,
    /// `<common>/hooks` of a git directory, read-only over itself.
    Hooks,
    /// The project's committed marker, `.ctxloom/project`, read-only over
    /// itself: only `ctxloom project remint`, run outside the container,
    /// changes it.
    Marker,
    /// A directory bound rw over itself so it cannot be renamed or removed.
    Anchor,
}

/// Who asked for a mount, as `doctor --check container` prints it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Project,
    Layer(LayerName),
    /// The user's map at this index.
    Map(usize),
    Ctxloom,
}

/// One bind mount, source and destination as the plan names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedMount {
    pub kind: MountKind,
    pub src: String,
    pub dst: String,
    pub access: crate::Access,
    pub origin: Origin,
}

/// What the launcher must make, one level, before the engine creates the
/// container: an absent protected directory a container could otherwise
/// create. The plan lists it and writes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ensure {
    Leaf { parent: String, name: String },
}

/// A user map the plan left out, and who holds its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroppedMap {
    pub map: usize,
    pub holder: String,
    pub why: String,
}

/// The host paths of the ctxloom home that stay out of a container: files and
/// directories, absolute.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SensitiveSet {
    pub files: Vec<String>,
    pub dirs: Vec<String>,
}

/// The shape of the run's own files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunShape<'a> {
    /// The project, rw at its real path.
    Project { project: &'a str },
    /// A checkout rw, the live project read-only at its real path.
    Worktree { checkout: &'a str, live: &'a str },
}

/// Everything `plan` reads besides the host tree.
#[derive(Clone, Copy, Debug)]
pub struct PlanInput<'a> {
    pub run: RunShape<'a>,
    pub chosen: &'a Chosen,
    /// `PRIVATE_STATE_PATTERNS`, handed in as data.
    pub private_state: &'a [&'a str],
    pub sensitive: &'a SensitiveSet,
    /// The ctxloom home, canonical.
    pub home: &'a str,
}

/// The ordered (ancestors first) mounts, the masks and what to make first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MountPlan {
    pub mounts: Vec<PlannedMount>,
    pub masks: Vec<Mask>,
    pub ensure: Vec<Ensure>,
    pub dropped: Vec<DroppedMap>,
    /// The host paths overlaid read-only (an ensured leaf included).
    pub overlaid: Vec<String>,
    /// The host paths dropped from protection: absent, under read-only
    /// mounts only.
    pub absent: Vec<String>,
    /// The sensitive entries of the ctxloom home that exist.
    pub sensitive: Vec<String>,
}

/// Why a plan was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanRefusal {
    Walk(WalkRefusal),
    Layer(LayerRefusal),
    MapSourceMissing {
        source: String,
    },
    MapSourceNotDirectory {
        source: String,
    },
    MapTargetReserved {
        target: String,
        reserved: String,
    },
    MapTargetDuplicate {
        target: String,
    },
    SourceInsideProtected {
        source: String,
        protected: String,
        origin: String,
    },
    /// Two implicit mounts want one destination with different sources.
    DestinationConflict {
        dst: String,
    },
}

impl From<WalkRefusal> for PlanRefusal {
    fn from(refusal: WalkRefusal) -> PlanRefusal {
        PlanRefusal::Walk(refusal)
    }
}

impl From<LayerRefusal> for PlanRefusal {
    fn from(refusal: LayerRefusal) -> PlanRefusal {
        PlanRefusal::Layer(refusal)
    }
}

impl fmt::Display for PlanRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for PlanRefusal {}

impl Diagnostic for PlanRefusal {
    fn code(&self) -> &str {
        match self {
            PlanRefusal::Walk(w) => w.code(),
            PlanRefusal::Layer(l) => l.code(),
            PlanRefusal::MapSourceMissing { .. } => code!("map-source-missing"),
            PlanRefusal::MapSourceNotDirectory { .. } => code!("map-source-not-directory"),
            PlanRefusal::MapTargetReserved { .. } => code!("map-target-reserved"),
            PlanRefusal::MapTargetDuplicate { .. } => code!("map-target-duplicate"),
            PlanRefusal::SourceInsideProtected { .. } => code!("source-inside-protected"),
            PlanRefusal::DestinationConflict { .. } => code!("plan-destination-conflict"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            PlanRefusal::Walk(w) => w.args(),
            PlanRefusal::Layer(l) => l.args(),
            PlanRefusal::MapSourceMissing { source }
            | PlanRefusal::MapSourceNotDirectory { source } => {
                vec![("source", source.as_str().into())]
            }
            PlanRefusal::MapTargetReserved { target, reserved } => vec![
                ("target", target.as_str().into()),
                ("reserved", reserved.as_str().into()),
            ],
            PlanRefusal::MapTargetDuplicate { target } => vec![("target", target.as_str().into())],
            PlanRefusal::SourceInsideProtected {
                source,
                protected,
                origin,
            } => vec![
                ("source", source.as_str().into()),
                ("protected", protected.as_str().into()),
                ("origin", origin.as_str().into()),
            ],
            PlanRefusal::DestinationConflict { dst } => vec![("dst", dst.as_str().into())],
        }
    }
}

/// One value of every error this module raises, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(PlanRefusal::MapSourceMissing {
            source: "/gone".to_string(),
        }),
        Box::new(PlanRefusal::MapSourceNotDirectory {
            source: "/etc/hosts".to_string(),
        }),
        Box::new(PlanRefusal::MapTargetReserved {
            target: "/w/p/.ctxloom".to_string(),
            reserved: "/w/p/.ctxloom".to_string(),
        }),
        Box::new(PlanRefusal::MapTargetDuplicate {
            target: "/data".to_string(),
        }),
        Box::new(PlanRefusal::SourceInsideProtected {
            source: "/w/p/.ctxloom/cache/repos".to_string(),
            protected: "/w/p/.ctxloom/cache".to_string(),
            origin: "map".to_string(),
        }),
        Box::new(PlanRefusal::DestinationConflict {
            dst: "/w/p".to_string(),
        }),
    ]
}
