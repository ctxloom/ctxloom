//! The project and the harp claim, folded from their events, and their wire
//! forms.

use angzarr_embedded::WireError;

/// The projects' domain (S54): one stream per project, holding its harp.
pub const PROJECTS_DOMAIN: &str = "projects";

/// The project harp claims' domain: one claim stream per harp.
pub const PROJECT_NAMES_DOMAIN: &str = "project-names";

/// A project, folded from its events (S54): its harp, empty until named,
/// and its registration (owner, 2026-11-12): the root a daemon client
/// registered it from and its VCS identity, empty until registered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectState {
    pub project_id: String,
    pub harp: String,
    pub root: String,
    pub git_common_dir: String,
    pub root_commit: String,
    /// The seal keys seen, by id, each with its fingerprint (never a key).
    pub seal_keys: std::collections::BTreeMap<String, String>,
    /// The id of the project's current seal key; empty until one is seen.
    pub current_seal_key: String,
    /// Its directories are keyed by its harp, moved there from its id (owner
    /// rulings 2026-12-08 and 2026-12-09): a client naming it by its harp is
    /// this project.
    pub id_moved: bool,
}

impl From<ProjectState> for projects_proto::state::v1::ProjectState {
    fn from(value: ProjectState) -> Self {
        projects_proto::state::v1::ProjectState {
            project_id: value.project_id,
            harp: value.harp,
            root: value.root,
            git_common_dir: value.git_common_dir,
            root_commit: value.root_commit,
            seal_keys: value.seal_keys.into_iter().collect(),
            current_seal_key: value.current_seal_key,
            id_moved: value.id_moved,
        }
    }
}

impl TryFrom<projects_proto::state::v1::ProjectState> for ProjectState {
    type Error = WireError;

    fn try_from(value: projects_proto::state::v1::ProjectState) -> Result<Self, WireError> {
        Ok(ProjectState {
            project_id: value.project_id,
            harp: value.harp,
            root: value.root,
            git_common_dir: value.git_common_dir,
            root_commit: value.root_commit,
            seal_keys: value.seal_keys.into_iter().collect(),
            current_seal_key: value.current_seal_key,
            id_moved: value.id_moved,
        })
    }
}

/// A project harp's claim, folded from its events: held by a project, or
/// free (never yet claimed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectNameState {
    pub harp: String,
    /// The project that holds the harp; empty while it is free.
    pub project_id: String,
}

impl From<ProjectNameState> for projects_proto::names::state::v1::ProjectNameState {
    fn from(value: ProjectNameState) -> Self {
        projects_proto::names::state::v1::ProjectNameState {
            harp: value.harp,
            project_id: value.project_id,
        }
    }
}

impl TryFrom<projects_proto::names::state::v1::ProjectNameState> for ProjectNameState {
    type Error = WireError;

    fn try_from(
        value: projects_proto::names::state::v1::ProjectNameState,
    ) -> Result<Self, WireError> {
        Ok(ProjectNameState {
            harp: value.harp,
            project_id: value.project_id,
        })
    }
}
