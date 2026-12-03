//! The session-home layer: the one directory the engine of a contained child
//! has as its home, which ctxloom prepared for it (its configuration, its MCP
//! setup, its hooks, its transcripts). Mounted rw at its identity path, and
//! only that directory: nothing above it in the ctxloom home is shown.

use std::path::Path;

use crate::{Access, HostTree, LayerAt, LayerMount, LayerName, LayerRefusal, MountLayer, TreeKind};

const NAME: LayerName = LayerName::new("session-home");

/// The session home of one run, by its host path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHomeLayer {
    dir: String,
}

impl SessionHomeLayer {
    /// The layer of the home at `dir`.
    pub fn of(dir: &str) -> SessionHomeLayer {
        SessionHomeLayer {
            dir: dir.to_string(),
        }
    }
}

impl MountLayer for SessionHomeLayer {
    fn name(&self) -> LayerName {
        NAME
    }

    fn mounts(&self, _: &LayerAt, tree: &dyn HostTree) -> Result<Vec<LayerMount>, LayerRefusal> {
        let kind = tree.kind(Path::new(&self.dir)).map_err(|error| {
            LayerRefusal::Walk(crate::WalkRefusal::Unreadable {
                path: error.path,
                error: error.error,
            })
        })?;
        match kind {
            Some(TreeKind::Dir) => Ok(vec![LayerMount::declared(
                NAME,
                self.dir.clone(),
                Access::Rw,
                "session home: the home ctxloom prepared for the child".to_string(),
            )]),
            _ => Err(LayerRefusal::SessionHomeUnavailable {
                path: self.dir.clone(),
            }),
        }
    }
}

#[cfg(test)]
#[path = "session.test.rs"]
mod tests;
