//! The one [`ProjectMapSource`]: a project's directory maps, read from the HOME
//! layer's text alone (never the merged configuration, so overrides, the
//! project layer and an agent binding cannot reach them) and bound to the
//! root the registry holds for the project id.
//!
//! `root` is the canonical launching root. The home layer is re-read on every
//! call, so an edit takes effect at the next start.

use std::path::Path;
use std::sync::Arc;

use ctxloom_ports::{ConfigFiles, Scope};
use isolation_ports::{
    bind, Access, HomeView, MapsFor, ProjectMapSource, ProjectMaps, RegisteredIds, UserMap,
};
use library::config::isolation::{self, Access as RawAccess, HomeView as RawHomeView};

/// The home layer's text, or none where there is no file or it cannot be read.
type HomeText = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Maps from the home layer, bound by the registry.
pub struct HomeProjectMaps {
    home_text: HomeText,
    ids: Arc<dyn RegisteredIds>,
    user_home: String,
}

impl HomeProjectMaps {
    /// Maps read through `config`'s home layer.
    pub fn over(
        config: Arc<dyn ConfigFiles + Send + Sync>,
        ids: Arc<dyn RegisteredIds>,
        user_home: String,
    ) -> HomeProjectMaps {
        let home_text: HomeText = Arc::new(move || {
            config
                .layer(Scope::Home)
                .ok()
                .flatten()
                .map(|layer| layer.text)
        });
        HomeProjectMaps::from_text(home_text, ids, user_home)
    }

    /// Maps read from whatever `home_text` returns.
    pub fn from_text(
        home_text: HomeText,
        ids: Arc<dyn RegisteredIds>,
        user_home: String,
    ) -> HomeProjectMaps {
        HomeProjectMaps {
            home_text,
            ids,
            user_home,
        }
    }
}

impl ProjectMapSource for HomeProjectMaps {
    fn current(&self, project_id: &str, root: &Path) -> MapsFor {
        let entry = (self.home_text)()
            .and_then(|text| isolation::maps_of(&text, &self.user_home, project_id))
            .map(|raw| {
                ProjectMaps::of(
                    raw.into_iter()
                        .map(|m| {
                            UserMap::chosen_in_home_layer(
                                m.host,
                                m.to,
                                match m.access {
                                    RawAccess::ReadOnly => Access::Ro,
                                    RawAccess::ReadWrite => Access::Rw,
                                },
                                match m.ctxloom_home {
                                    RawHomeView::Masked => HomeView::Masked,
                                    RawHomeView::AsIs => HomeView::AsIs,
                                },
                            )
                        })
                        .collect(),
                )
            });
        let registered = self.ids.root_of(project_id);
        bind(
            entry,
            registered.as_deref(),
            project_id,
            &root.display().to_string(),
        )
    }
}

#[cfg(test)]
#[path = "project_maps.test.rs"]
mod tests;
