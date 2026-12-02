//! The table.

use crate::{Finding, Ownership, Runtime, Workspace};

/// What the agent binding and the orchestration ask for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Demand {
    pub runtime: Runtime,
    pub workspace: Workspace,
}

/// What this machine offers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Facts {
    /// The ownership modes a reachable runtime can serve (empty: no runtime).
    pub offers: Vec<Ownership>,
    /// Whether the backend's agent image is present or can be built.
    pub image_available: bool,
}

/// What the run gets: the axes as demanded.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Plan {
    pub runtime: Runtime,
    pub workspace: Workspace,
}

/// Decide the run's isolation, or refuse it. There is no flag: a container
/// that cannot be had with the demanded ownership is a fatal finding, never a
/// substitution and never the host. The workspace axis is granted as asked;
/// whether a worktree can be had in this project is the caller's to refuse.
pub fn decide(demand: Demand, facts: &Facts) -> Result<Plan, Finding> {
    if let Runtime::Container(demanded) = demand.runtime {
        if facts.offers.is_empty() {
            return Err(Finding::NoRuntime { demanded });
        }
        if !facts.offers.contains(&demanded) {
            return Err(Finding::OwnershipMismatch {
                demanded,
                offered: facts.offers.clone(),
            });
        }
        if !facts.image_available {
            return Err(Finding::ImageUnavailable { demanded });
        }
    }
    Ok(Plan {
        runtime: demand.runtime,
        workspace: demand.workspace,
    })
}
