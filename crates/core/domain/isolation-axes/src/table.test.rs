//! The decision table. The rules trace to Go 0.7's chain
//! (`isolation_degrade_guard_test.go`, `chain_adjacency_test.go`),
//! j002200_isolation.feature's refusal rows, and plan 5.5. `decide` takes no
//! `degraded` argument: no flag changes a decision.

use super::{decide, Demand, Facts, Finding, Ownership, Plan, Runtime, Workspace};
use exit_code::Exit;

const WORKSPACES: [Workspace; 2] = [Workspace::None, Workspace::Worktree];
const RUNTIMES: [Runtime; 3] = [
    Runtime::Host,
    Runtime::Container(Ownership::Rootless),
    Runtime::Container(Ownership::Rootful),
];

fn everything() -> Facts {
    Facts {
        offers: vec![Ownership::Rootless, Ownership::Rootful],
        image_available: true,
    }
}

fn demand(runtime: Runtime, workspace: Workspace) -> Demand {
    Demand { runtime, workspace }
}

/// With everything on offer, all six runtime and workspace combinations are granted
/// exactly as demanded.
#[test]
fn six_combinations_with_everything_on_offer_are_granted_as_asked() {
    for runtime in RUNTIMES {
        for workspace in WORKSPACES {
            assert_eq!(
                decide(demand(runtime, workspace), &everything()),
                Ok(Plan { runtime, workspace }),
                "{runtime:?} x {workspace:?}"
            );
        }
    }
}

/// Demanding a container when no runtime is offered refuses fatally and never falls
/// back to a host plan.
#[test]
fn a_container_with_no_runtime_is_fatal_and_never_lands_on_the_host() {
    let facts = Facts {
        offers: Vec::new(),
        ..everything()
    };
    for ownership in [Ownership::Rootless, Ownership::Rootful] {
        for workspace in WORKSPACES {
            let found = decide(demand(Runtime::Container(ownership), workspace), &facts);
            assert_eq!(
                found,
                Err(Finding::NoRuntime {
                    demanded: ownership
                }),
                "{ownership:?} x {workspace:?}"
            );
            assert_eq!(found.unwrap_err().exit(), Exit::FATAL_FINDINGS);
        }
    }
}

/// A demanded ownership the runtime does not offer is refused, never swapped for the
/// other ownership or the host.
#[test]
fn an_ownership_mismatch_is_fatal_and_never_a_substitution() {
    let cases = [
        (Ownership::Rootless, Ownership::Rootful),
        (Ownership::Rootful, Ownership::Rootless),
    ];
    for (demanded, offered) in cases {
        let facts = Facts {
            offers: vec![offered],
            ..everything()
        };
        for workspace in WORKSPACES {
            assert_eq!(
                decide(demand(Runtime::Container(demanded), workspace), &facts),
                Err(Finding::OwnershipMismatch {
                    demanded,
                    offered: vec![offered]
                }),
                "{demanded:?} offered {offered:?}"
            );
        }
    }
}

/// A container whose image cannot be obtained refuses fatally, including with a
/// worktree workspace.
#[test]
fn a_container_whose_image_cannot_be_had_is_fatal() {
    let facts = Facts {
        image_available: false,
        ..everything()
    };
    for workspace in WORKSPACES {
        assert_eq!(
            decide(
                demand(Runtime::Container(Ownership::Rootless), workspace),
                &facts
            ),
            Err(Finding::ImageUnavailable {
                demanded: Ownership::Rootless
            })
        );
    }
}

/// The host needs neither a runtime nor an image, so container facts never change a
/// host decision.
#[test]
fn the_host_ignores_what_the_container_runtime_offers() {
    let facts = Facts {
        offers: Vec::new(),
        image_available: false,
    };
    for workspace in WORKSPACES {
        assert_eq!(
            decide(demand(Runtime::Host, workspace), &facts),
            Ok(Plan {
                runtime: Runtime::Host,
                workspace
            })
        );
    }
}

/// The decision function takes only a demand and the facts, so no flag can degrade a
/// decision.
#[test]
fn decide_takes_no_degraded_argument() {
    let two_arguments: fn(Demand, &Facts) -> Result<Plan, Finding> = decide;
    let _ = two_arguments;
}
