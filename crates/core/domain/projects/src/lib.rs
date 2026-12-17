//! The projects domain. A project's id IS its harp, held in the committed
//! `.ctxloom/project` marker, and its stream's root is the UUIDv5 of its
//! resource name `projects/{harp}` ([`sessions::project_id_root`], ruling K4):
//! a clone, a shallow clone and a worktree agree, a fork shares the project
//! until it is re-minted, and a re-minted project starts empty under a new
//! harp. The harp is minted once and never changed; the `project-names`
//! claim, rooted on the same name in its own domain, keeps a harp unique for
//! the user because a stream is.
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
/// The aggregate's state, in the package of its own (`ctxloom.projects.names.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod project_names_state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.projects.names.state.v1.domain.rs"
    ));
}
/// The project-name claim's own package (`ctxloom.projects.names.v1`): its layer, apart from the
/// project's. Generated: the layer's handler context is imported whole and this claim's handlers
/// use some of it.
#[allow(dead_code, unused_imports)]
mod project_names {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.projects.names.v1.domain.rs"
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
mod default_project_name {
    pub use crate::ProjectNameAggregate as DefaultProjectName;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod aggregate;
mod refusal;
mod rejection;
mod state;

pub use aggregate::{fold_project, ProjectAggregate, ProjectNameAggregate};
pub use domain::*;
// The name-claim layer's own handler context (`Bug`, `Context`, ...) is not re-exported: it would
// collide with the project layer's.
pub use project_names::{
    ClaimProjectName, ClaimProjectNameEmits, ProjectName, ProjectNameClaimed, ProjectNameCommand,
    ProjectNameEvent, ProjectNameOutput, ProjectNameRoot, ProjectNameTaken,
};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{ProjectRejection, EN_US};
pub use state::{ProjectNameState, ProjectState, PROJECTS_DOMAIN, PROJECT_NAMES_DOMAIN};
