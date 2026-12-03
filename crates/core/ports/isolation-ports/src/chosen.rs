//! What a container spec's `validate` is given beside the spec: the user's and
//! the layers' choices ([`Chosen`]) and what must stay out of reach
//! ([`Protected`]). Value types only; nothing here does I/O.
//!
//! The layer list is empty until the layer-declared mounts exist.

use crate::ProjectMaps;

/// The mounts the layers (the VCS module first) declared for one run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerMounts {
    mounts: Vec<()>,
}

impl LayerMounts {
    /// No layer declared a mount.
    pub fn empty() -> LayerMounts {
        LayerMounts::default()
    }

    /// Whether no layer declared a mount.
    pub fn is_empty(&self) -> bool {
        self.mounts.is_empty()
    }
}

/// The user's and the layers' choices a spec may mount beyond its own kind's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    pub maps: ProjectMaps,
    pub layers: LayerMounts,
}

/// What a path to hide is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskShape {
    File,
    Dir,
}

/// One path hidden inside a container, as the container names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub dst: String,
    pub shape: MaskShape,
}

/// What a container must not be able to reach or change: the project's own
/// overlay entries, the mask set and the leaves the launch makes first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Protected {
    /// Container paths the project's own overlays cover.
    pub overlays: Vec<String>,
    pub masks: Vec<Mask>,
    /// Host paths the launch creates before the container starts.
    pub ensure: Vec<String>,
}

impl Protected {
    /// Nothing protected.
    pub fn empty() -> Protected {
        Protected::default()
    }
}
