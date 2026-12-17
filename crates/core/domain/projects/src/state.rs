//! The project, folded from its events, and its wire form.

use angzarr_embedded::WireError;

/// The projects' domain: one stream per project (ruling K4: its id IS its harp).
pub const PROJECTS_DOMAIN: &str = "projects";

/// A project, folded from its events: its id (empty until registered), its name for display
/// only, and its registration (owner, 2026-11-12): the root a daemon client last saw it at and
/// its VCS identity, empty until registered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectState {
    pub project_id: String,
    /// For display only: never an address, a key or a path.
    pub name: String,
    /// The last root seen.
    pub root: String,
    pub git_common_dir: String,
    pub root_commit: String,
}

impl From<ProjectState> for projects_proto::state::v1::ProjectState {
    fn from(value: ProjectState) -> Self {
        projects_proto::state::v1::ProjectState {
            project_id: value.project_id,
            name: value.name,
            root: value.root,
            git_common_dir: value.git_common_dir,
            root_commit: value.root_commit,
        }
    }
}

impl TryFrom<projects_proto::state::v1::ProjectState> for ProjectState {
    type Error = WireError;

    fn try_from(value: projects_proto::state::v1::ProjectState) -> Result<Self, WireError> {
        Ok(ProjectState {
            project_id: value.project_id,
            name: value.name,
            root: value.root,
            git_common_dir: value.git_common_dir,
            root_commit: value.root_commit,
        })
    }
}
