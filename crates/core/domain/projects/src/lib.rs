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
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.projects.v1.domain.rs"));
}
mod aggregate;
mod refusal;
mod rejection;
mod state;

/// The project aggregate's commands (S54).
pub type ProjectCommand = ProjectStateCommand;
/// The project aggregate's events (S54).
pub type ProjectEvent = ProjectStateEvent;
/// The project harp claim's commands (S54).
pub type ProjectNameCommand = ProjectNameStateCommand;
/// The project harp claim's events (S54).
pub type ProjectNameEvent = ProjectNameStateEvent;

pub use aggregate::{fold_project, ProjectAggregate, ProjectNameAggregate};
pub use generated::*;
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{ProjectRejection, EN_US};
pub use state::{ProjectNameState, ProjectState, PROJECTS_DOMAIN, PROJECT_NAMES_DOMAIN};
