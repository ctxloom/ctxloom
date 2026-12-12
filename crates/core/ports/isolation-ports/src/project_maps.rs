//! The user's directory maps for one project, and the rule that binds them to
//! the project's registered root.
//!
//! A [`UserMap`] is opaque: its only production constructor is
//! [`UserMap::chosen_in_home_layer`], called from one place (the containment
//! gate's G8b), so no other code can say "mount this path". A map is read from
//! the HOME layer alone; the project layer, overrides and an agent binding
//! cannot reach it.

use std::path::Path;

/// May a map's container write to it. A map that says nothing is `Ro`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Ro,
    Rw,
}

/// What a map shows of a ctxloom home it covers. A map that says nothing is
/// `Masked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeView {
    Masked,
    AsIs,
}

/// One directory the user chose to show a project's containers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMap {
    host: String,
    to: Option<String>,
    access: Access,
    ctxloom_home: HomeView,
}

impl UserMap {
    /// A map the user wrote in the home layer. The only production constructor.
    pub fn chosen_in_home_layer(
        host: String,
        to: Option<String>,
        access: Access,
        ctxloom_home: HomeView,
    ) -> UserMap {
        UserMap {
            host,
            to,
            access,
            ctxloom_home,
        }
    }

    /// The host directory, as the user wrote it with `~` expanded.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The container path, when the user gave one.
    pub fn to(&self) -> Option<&str> {
        self.to.as_deref()
    }

    pub fn access(&self) -> Access {
        self.access
    }

    pub fn ctxloom_home(&self) -> HomeView {
        self.ctxloom_home
    }
}

/// The directory maps of one project, in the order the user listed them. Empty
/// means the project alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectMaps {
    maps: Vec<UserMap>,
}

impl ProjectMaps {
    /// No maps: the project alone.
    pub fn empty() -> ProjectMaps {
        ProjectMaps::default()
    }

    /// These maps, in this order.
    pub fn of(maps: Vec<UserMap>) -> ProjectMaps {
        ProjectMaps { maps }
    }

    pub fn is_empty(&self) -> bool {
        self.maps.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &UserMap> {
        self.maps.iter()
    }
}

/// An entry that was found but not applied: the project id's registered root
/// is not the root launching. The caller raises the notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapsIgnored {
    pub project: String,
    pub registered: String,
    pub launching: String,
}

/// What the home layer says for a launch: the maps that apply, and whether an
/// entry was ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapsFor {
    pub maps: ProjectMaps,
    pub ignored: Option<MapsIgnored>,
}

impl MapsFor {
    /// Nothing to apply and nothing to say.
    pub fn none() -> MapsFor {
        MapsFor {
            maps: ProjectMaps::empty(),
            ignored: None,
        }
    }
}

/// Where a project's maps come from. Implemented in one place (G8b); re-read
/// on every call, keyed by the project id AND its root.
pub trait ProjectMapSource: Send + Sync {
    fn current(&self, project_id: &str, root: &Path) -> MapsFor;
}

/// The registry's recorded root for a project id: the lookup that binds a map
/// to the root it was written for, and binds the project marker to its root.
pub trait RegisteredIds: Send + Sync {
    /// The canonical root the registry holds for `project_id`, if any.
    fn root_of(&self, project_id: &str) -> Option<String>;
    /// The project id the registry holds for the canonical `root`, if any.
    fn id_at(&self, root: &Path) -> Option<String>;
}

/// Bind the home layer's `entry` for `project_id` to the launching `root`. The
/// roots are canonical. An entry applies only when the registry's root for the
/// id is the launching root, which keeps a repository that carries another
/// project's id from claiming its maps; a project with no registered root yet
/// has none.
pub fn bind(
    entry: Option<ProjectMaps>,
    registered: Option<&str>,
    project_id: &str,
    root: &str,
) -> MapsFor {
    let Some(maps) = entry else {
        return MapsFor::none();
    };
    match registered {
        None => MapsFor::none(),
        Some(registered) if registered == root => MapsFor {
            maps,
            ignored: None,
        },
        Some(registered) => MapsFor {
            maps: ProjectMaps::empty(),
            ignored: Some(MapsIgnored {
                project: project_id.to_string(),
                registered: registered.to_string(),
                launching: root.to_string(),
            }),
        },
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "user_map_test_support.rs"]
mod user_map_test_support;

#[cfg(test)]
#[path = "project_maps.test.rs"]
mod tests;
