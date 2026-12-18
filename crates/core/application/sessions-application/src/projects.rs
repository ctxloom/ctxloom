//! A project's registration without a root (ruling K4: the project's id IS its harp, so there is
//! nothing to name). A client resolves a project and registers its root through the daemon
//! (`ResolveProject`); a daemon-side session that has no root to register (a one-shot outside any
//! project, a seeded session) records the project, rootless, through the owner of the store.

use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
use angzarr_embedded::CommandBookExt;

use crate::dispatch::Dispatch;
use crate::AppError;
use ports::Project;
use projects::{RegisterProject, PROJECTS_DOMAIN};
use sessions::project_id_root;

/// `project_id`'s project stream, rooted on the id.
fn project_cover(project_id: &str) -> Cover {
    Cover {
        aggregate: PROJECTS_DOMAIN.to_string(),
        root: Some(project_id_root(project_id)),
        edition: None,
    }
}

/// The id of the rootless registration of `project_id`, derived (so a rerun, whoever runs it, is
/// a DUPLICATE).
fn registration_id(project_id: &str) -> Uuid {
    let root = uuid::Uuid::from_slice(&project_id_root(project_id).value).unwrap_or_default();
    Uuid::from_bytes(*uuid::Uuid::new_v5(&root, b"register-rootless").as_bytes())
}

/// Record `project` through the owner of the store (ONE WRITER), with no root: a command SENT
/// under an id derived from the project, so a rerun is a DUPLICATE. A project registered
/// already records nothing. The project's harp is its id.
pub async fn register_rootless<K: Dispatch>(
    sink: &mut K,
    project: &Project,
) -> Result<(), AppError> {
    let register = RegisterProject {
        project_id: project.id.clone(),
        ..RegisterProject::default()
    };
    let book = CommandBook::command_of(
        project_cover(&project.id),
        &projects::ProjectCommand::from(register),
    );
    sink.send(project, book, &registration_id(&project.id))
        .await?
        .map_err(AppError::from)?;
    Ok(())
}
