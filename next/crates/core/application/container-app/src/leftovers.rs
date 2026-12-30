//! What an earlier command left.

use container_ports::{ContainerRuntime, Kind, Labelled, Owners, RuntimeError, LABEL_OWNER};

/// What a clean-up did.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Cleared {
    /// How many containers and networks were removed.
    pub removed: usize,
    /// The names of what carries ctxloom's label and another data directory's owner: left alone, for it may be living, and said.
    pub left_alone: Vec<String>,
    /// What stayed because what it knew could not be kept first (the proxy's record), with why: it is tried again by the next clean-up.
    pub kept_back: Vec<String>,
}

/// Removes the containers and then the networks that carry ctxloom's label, whose owner is this data directory's and gone: never anything
/// else. What another data directory's owners made is named and left. `before` is asked before each container goes, to keep what it
/// knows; if it cannot, the container stays, and so do the networks of its owner, and both are named.
pub fn clear(
    runtime: &dyn ContainerRuntime,
    owners: &dyn Owners,
    before: &mut dyn FnMut(&Labelled) -> Result<(), String>,
) -> Result<Cleared, RuntimeError> {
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
    let mut done = Cleared {
        left_alone: others.into_iter().map(|t| t.name).collect(),
        ..Cleared::default()
    };
    let mut held_owners: Vec<String> = Vec::new();
    for thing in &left {
        if held_owners.contains(&thing.owner) {
            done.kept_back.push(thing.name.clone());
            continue;
        }
        if thing.kind == Kind::Container {
            if let Err(why) = before(thing) {
                held_owners.push(thing.owner.clone());
                done.kept_back.push(format!("{} ({why})", thing.name));
                continue;
            }
        }
        runtime.remove(thing)?;
        done.removed += 1;
    }
    Ok(done)
}

#[cfg(test)]
#[path = "leftovers.test.rs"]
mod tests;
