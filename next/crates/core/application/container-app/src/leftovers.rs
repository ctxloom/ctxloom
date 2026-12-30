//! What an earlier command left.

use container_ports::{ContainerRuntime, Kind, Owners, RuntimeError, LABEL_OWNER};

/// What a clean-up did.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Cleared {
    /// How many containers and networks were removed.
    pub removed: usize,
    /// The names of what carries ctxloom's label and another data directory's owner: left alone, for it may be living, and said.
    pub left_alone: Vec<String>,
}

/// Removes the containers and then the networks that carry ctxloom's label, whose owner is this data directory's and gone: never anything
/// else. What another data directory's owners made is named and left.
pub fn clear(runtime: &dyn ContainerRuntime, owners: &dyn Owners) -> Result<Cleared, RuntimeError> {
    let (mine, others): (Vec<_>, Vec<_>) = runtime
        .labelled(LABEL_OWNER)?
        .into_iter()
        .partition(|thing| owners.mine(&thing.owner));
    let mut left: Vec<_> = mine
        .into_iter()
        .filter(|thing| owners.is_gone(&thing.owner))
        .collect();
    // A network that a container is on cannot be removed: the containers go first.
    left.sort_by_key(|thing| matches!(thing.kind, Kind::Network));
    for thing in &left {
        runtime.remove(thing)?;
    }
    Ok(Cleared {
        removed: left.len(),
        left_alone: others.into_iter().map(|t| t.name).collect(),
    })
}

#[cfg(test)]
#[path = "leftovers.test.rs"]
mod tests;
