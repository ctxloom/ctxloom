//! The daemon seals the ONE call of a child launch.
//!
//! The caller builds `LaunchChild` whole and sends it, with the launch's
//! environment in the clear, in one request. The gate that admits it
//! (the user's, or a runner's) hands the command to a [`LaunchSealing`] BEFORE
//! it reaches the owner aggregate, so the aggregate, the admission and the
//! mint only ever see the sealed launch. A launch that cannot be sealed is
//! left with none, which the aggregate refuses (`sessions-child-target-missing`,
//! field `launch`); and a gate with no sealing at all drops every value the
//! client sent in the clear rather than record it.

use sessions::{AgentLaunch, LaunchChild};

/// What turns the launch a client sent into the launch the owner records.
pub trait LaunchSealing: Send + Sync {
    /// `asked`'s launch with its environment filtered to what the child may
    /// be given, each value sealed to the child's project's key (the `plain`
    /// of an environment entry moves to its `sealed`), its engine resolved
    /// and its grant stamped; none where it cannot be made (the project's
    /// configuration does not read, the key set cannot seal).
    ///
    /// `asked`'s evidence (the child's project, root and trust) is already
    /// the daemon's.
    fn sealed(&self, asked: &LaunchChild) -> Option<AgentLaunch>;
}

/// `asked` with its launch as `sealing` makes it; with no sealing, the launch
/// as asked with every environment value sent in the clear dropped, so a
/// secret never reaches a stream plain.
pub(crate) fn sealed_by(sealing: Option<&dyn LaunchSealing>, asked: LaunchChild) -> LaunchChild {
    let launch = match sealing {
        Some(sealing) => sealing.sealed(&asked),
        None => asked.launch.clone().map(|mut launch| {
            launch.env.retain(|entry| entry.plain.is_empty());
            launch
        }),
    };
    LaunchChild { launch, ..asked }
}

#[cfg(test)]
#[path = "launch_sealing.test.rs"]
mod tests;
