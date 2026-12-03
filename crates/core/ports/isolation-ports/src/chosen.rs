//! What a container spec's `validate` is given beside the spec: the user's and
//! the layers' choices ([`Chosen`]) and what must stay out of reach
//! ([`Protected`]). Value types only; nothing here does I/O.

use crate::{Ensure, LayerMounts, MountPlan, ProjectMaps};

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

/// What a container must not be able to reach or change, as the proofs of
/// `ContainerSpec::validate` judge a rendered argv: the host paths laid
/// read-only over themselves, the paths dropped from protection, the masks,
/// the leaves a launch makes first, and the ctxloom home's sensitive entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Protected {
    /// Host paths that exist (an absent leaf is counted once ensured) and
    /// must be read-only wherever a mount shows them.
    pub overlays: Vec<String>,
    /// Host paths dropped from protection for this run: absent, and under
    /// read-only mounts only, so no mount may name any image of them.
    pub absent: Vec<String>,
    pub masks: Vec<Mask>,
    /// Host paths the launch creates before the container starts.
    pub ensure: Vec<String>,
    /// The ctxloom home, canonical.
    pub home: String,
    /// The sensitive entries of the home that exist, as host paths.
    pub sensitive: Vec<String>,
}

impl Protected {
    /// Nothing protected.
    pub fn empty() -> Protected {
        Protected::default()
    }

    /// What `plan` protected, for the proofs: the plan's own record of what it
    /// overlaid, dropped, masked and will make.
    pub fn of_plan(plan: &MountPlan, home: &str) -> Protected {
        Protected {
            overlays: plan.overlaid.clone(),
            absent: plan.absent.clone(),
            masks: plan.masks.clone(),
            ensure: plan
                .ensure
                .iter()
                .map(|Ensure::Leaf { parent, name }| format!("{parent}/{name}"))
                .collect(),
            home: home.to_string(),
            sensitive: plan.sensitive.clone(),
        }
    }
}
