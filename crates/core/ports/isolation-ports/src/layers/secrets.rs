//! The secret-files layer: the files a contained child's environment is read
//! from (`${file:PATH}`, owner ruling 2026-12-06), each bound read-only at
//! `/run/secrets/<NAME>`, NAME the variable it feeds: the Docker/Podman
//! secrets location. The file's bytes never enter an argument or the
//! container's environment, and the image's own `/run/secrets` is the only
//! place they show. A source that is a link, absent, or not a regular file
//! is refused.

use std::path::Path;

use crate::{
    walk, Access, HostTree, LayerAt, LayerMount, LayerName, LayerRefusal, MountLayer, TreeKind,
    Walked,
};

const NAME: LayerName = LayerName::new("secret-files");

/// Where a secret shows in the container.
pub const SECRETS_DIR: &str = "/run/secrets";

/// The secret files of one run: each variable and the host file it is read
/// from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretFilesLayer {
    files: Vec<(String, String)>,
}

impl SecretFilesLayer {
    /// The layer of `files`, each `(variable, host path)`.
    pub fn of(files: Vec<(String, String)>) -> SecretFilesLayer {
        SecretFilesLayer { files }
    }
}

impl MountLayer for SecretFilesLayer {
    fn name(&self) -> LayerName {
        NAME
    }

    fn mounts(&self, _: &LayerAt, tree: &dyn HostTree) -> Result<Vec<LayerMount>, LayerRefusal> {
        let unavailable = |path: &str| LayerRefusal::SecretFileUnavailable {
            path: path.to_string(),
        };
        self.files
            .iter()
            .map(|(variable, host)| {
                let rel = Path::new(host)
                    .strip_prefix("/")
                    .map_err(|_| unavailable(host))?;
                match walk(tree, Path::new("/"), rel)? {
                    Walked::Found(_, TreeKind::File) => Ok(LayerMount::declared_at(
                        NAME,
                        host.clone(),
                        format!("{SECRETS_DIR}/{variable}"),
                        Access::Ro,
                        format!("secret file: the source of {variable}, read-only"),
                    )),
                    _ => Err(unavailable(host)),
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "secrets.test.rs"]
mod tests;
