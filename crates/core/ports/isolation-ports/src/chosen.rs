//! What a container spec's `validate` is given beside the spec: the user's and
//! the layers' choices ([`Chosen`]) and what must stay out of reach
//! ([`Protected`]). Value types only; nothing here does I/O.

use crate::{LayerMounts, ProjectMaps};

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
