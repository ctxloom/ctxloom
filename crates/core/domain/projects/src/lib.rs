//! The projects domain. A project's id IS its harp, held in the committed
//! `.ctxloom/project` marker, and its stream's root is the UUIDv5 of its
//! resource name `projects/{id}` ([`sessions::project_id_root`], ruling K4):
//! a clone, a shallow clone and a worktree agree, a fork shares the project
//! until it is re-minted, and a re-minted project starts empty under a new
//! id. The project has a name for display only, never an address.
//!
//! The domain types, their wire conversions and the [`ProjectCommand`] and
//! [`ProjectEvent`] payloads are generated from `proto/ctxloom/projects/v1`
//! (angzarr-build's markup layer); [`ProjectState`] and the rules are this
//! crate's, with [`ProjectRejection`] the refusals the commands raise.

// Generated code: the event enum's conversions grow a line per event.
#[allow(dead_code, clippy::too_many_lines)]
mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.projects.v1.domain.rs"));
}
/// The aggregate's state, in the package of its own (`ctxloom.projects.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.projects.state.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
/// The status a refusal message of a type URL declares: the wire crate's table, the one source.
pub use projects_proto::refusal_status_of;
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_project {
    pub use crate::ProjectAggregate as DefaultProject;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod aggregate;
mod refusal;
mod rejection;
mod state;

pub use aggregate::{fold_project, ProjectAggregate};
pub use domain::*;
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{ProjectRejection, EN_US};
pub use state::{ProjectState, PROJECTS_DOMAIN};
