//! What an earlier command left.

use container_ports::{ContainerRuntime, Kind, Owners, RuntimeError, LABEL_OWNER};

/// Removes the containers and then the networks that carry ctxloom's label and whose owner is gone: never anything else. How many
/// were removed.
pub fn clear(runtime: &dyn ContainerRuntime, owners: &dyn Owners) -> Result<usize, RuntimeError> {
    let mut left: Vec<_> = runtime
        .labelled(LABEL_OWNER)?
        .into_iter()
        .filter(|thing| owners.is_gone(&thing.owner))
        .collect();
    // A network that a container is on cannot be removed: the containers go first.
    left.sort_by_key(|thing| matches!(thing.kind, Kind::Network));
    for thing in &left {
        runtime.remove(thing)?;
    }
    Ok(left.len())
}

#[cfg(test)]
#[path = "leftovers.test.rs"]
mod tests;
