//! The guest-binary layer: the static ctxloom a contained child runs, bound
//! read-only at `/usr/local/bin/ctxloom`, which the image's `PATH` finds as
//! plain `ctxloom` (the name the engines' MCP and hook entries carry). The
//! image never carries a ctxloom of its own, and the host's dynamic binary
//! does not run in it, so the one the daemon was installed with is mounted
//! into each child. A source that is a link, absent or not a regular file is
//! refused.

use std::path::Path;

use crate::{
    walk, Access, HostTree, LayerAt, LayerMount, LayerName, LayerRefusal, MountLayer, TreeKind,
    Walked,
};

const NAME: LayerName = LayerName::new("guest-binary");

/// Where the guest binary shows in the container.
pub const GUEST_TARGET: &str = "/usr/local/bin/ctxloom";

/// The guest binary of one run: the host file it is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestBinaryLayer {
    host: String,
}

impl GuestBinaryLayer {
    /// The layer of the guest binary at `host`.
    pub fn of(host: &str) -> GuestBinaryLayer {
        GuestBinaryLayer {
            host: host.to_string(),
        }
    }
}

impl MountLayer for GuestBinaryLayer {
    fn name(&self) -> LayerName {
        NAME
    }

    fn mounts(&self, _: &LayerAt, tree: &dyn HostTree) -> Result<Vec<LayerMount>, LayerRefusal> {
        let unavailable = || LayerRefusal::GuestUnavailable {
            path: self.host.clone(),
        };
        let rel = Path::new(&self.host)
            .strip_prefix("/")
            .map_err(|_| unavailable())?;
        match walk(tree, Path::new("/"), rel)? {
            Walked::Found(_, TreeKind::File) => Ok(vec![LayerMount::declared_at(
                NAME,
                self.host.clone(),
                GUEST_TARGET.to_string(),
                Access::Ro,
                "guest binary: the static ctxloom the child's MCP server and hooks run, read-only"
                    .to_string(),
            )]),
            _ => Err(unavailable()),
        }
    }
}

#[cfg(test)]
#[path = "guest.test.rs"]
mod tests;
