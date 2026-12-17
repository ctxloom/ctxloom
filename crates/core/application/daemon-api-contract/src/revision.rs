//! The packages a client offers and a daemon accepts: the proto package
//! families, each versioned on its own (`ctxloom.sessions.v1`). A client's
//! offer lists the package of every family it sends, in the `ctxloom-api`
//! request header; a daemon's `accepts` says, per family, the oldest version
//! it lifts and the newest it compiles. The daemon agrees on an offer when
//! every package it names lies in its family's range, whatever the client's
//! build stamp, and echoes the agreement in the answer's `ctxloom-api` header
//! (proactive content negotiation, RFC 9110 section 12). The judge reads
//! headers alone, never a body.

use daemon_proto::{v1, Packages, API_FAMILY};

use crate::{ApiRefusal, ApiRejection, Rejection};

/// The runner protocol's family (`ctxloom.runner.v1`): what a session's
/// runner and the daemon speak on the runner's own streams. Accepted like
/// every family, but offered only by a runner ([`runner_offer`]), never in
/// the shared [`offer`]: a daemon that predates it would refuse every client
/// whose offer named it.
pub const RUNNER_FAMILY: &str = "ctxloom.runner";

/// The station's family (`ctxloom.station.v1`): the attachment of a site's
/// station, its credential and its lapse. Its messages are commands and facts
/// the daemon records (the host site's attachment) and, later, the station's
/// own process sends; no CLI, hook or runner sends one, and the user's
/// allowlist names none. Accepted like every family, but in no shared offer
/// ([`offer`] and [`runner_offer`] leave it out): a daemon that predates it
/// would refuse every client whose offer named it.
pub const STATION_FAMILY: &str = "ctxloom.station";

/// The families a runner speaks besides its own: the daemon API (its reads
/// and use cases) and the domains whose facts and commands it writes.
const RUNNER_SPEAKS: [&str; 3] = [API_FAMILY, "ctxloom.runs", "ctxloom.sessions"];

/// The families whose services a call's path is held to: a call on one is
/// refused unless the offer named the package of the service it calls.
const PATH_FAMILIES: [&str; 2] = [API_FAMILY, RUNNER_FAMILY];

/// One family of proto packages, and the range of its versions.
struct Family {
    name: &'static str,
    floor: u32,
    current: u32,
}

/// Every family of packages under `proto/ctxloom/` that a peer sends: the daemon API and the
/// domains' inputs, each aggregate that has a package of its own (`ctxloom.sessions.names`) a
/// family of its own, versioned apart. The value-type, option, policy and read-model packages are
/// imported and never offered (`ctxloom.type`, `ctxloom.options`, `ctxloom.policies`,
/// `ctxloom.readmodels`), nor are the daemon's on-disk file formats (`ctxloom.daemon.*`) or an aggregate's snapshot state (`ctxloom.<aggregate>.state`). `floor == current` until a family has a second package.
const FAMILIES: [Family; 15] = [
    Family {
        name: "ctxloom",
        floor: 1,
        current: 2,
    },
    Family {
        name: "ctxloom.approvals",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.approvals.names",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.library",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.projects",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.projects.names",
        floor: 1,
        current: 1,
    },
    Family {
        name: RUNNER_FAMILY,
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.runs",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.runs.distill",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.sessions",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.sessions.names",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.settings",
        floor: 1,
        current: 1,
    },
    Family {
        name: STATION_FAMILY,
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.tree_viewers",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.trust",
        floor: 1,
        current: 1,
    },
];

/// The package of every family this build's clients send, at its current
/// version: every family but the runner's and the station's.
pub fn offer() -> Packages {
    offer_of(|name| name != RUNNER_FAMILY && name != STATION_FAMILY)
}

/// What a runner offers: its own family's package and those of the
/// families it speaks, at their current versions, in the family table's
/// order.
pub fn runner_offer() -> Packages {
    offer_of(|name| name == RUNNER_FAMILY || RUNNER_SPEAKS.contains(&name))
}

fn offer_of(offered: impl Fn(&str) -> bool) -> Packages {
    Packages::of(
        FAMILIES
            .iter()
            .filter(|family| offered(family.name))
            .map(|family| format!("{}.v{}", family.name, family.current)),
    )
}

/// This build's `Daemon.accepts`.
pub fn accepts() -> Vec<v1::PackageRange> {
    FAMILIES
        .iter()
        .map(|family| v1::PackageRange {
            family: family.name.to_string(),
            floor: family.floor,
            current: family.current,
        })
        .collect()
}

/// `package` as its family and version (`ctxloom.sessions.v2`: `ctxloom.sessions`,
/// 2); none for a name that ends in no `.v<N>`.
fn split(package: &str) -> Option<(&str, u32)> {
    let (family, version) = package.rsplit_once('.')?;
    Some((family, version.strip_prefix('v')?.parse().ok()?))
}

/// What a daemon agreed on: the packages of an offer, and which of them it
/// lifts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agreed {
    /// The packages agreed, in `accepts` order: what the answer echoes.
    pub packages: Packages,
    /// The packages below their family's current: those the daemon lifts.
    pub lifted: Vec<String>,
}

impl Agreed {
    /// What the daemon's log says of this agreement; none for a client of
    /// the daemon's current revision.
    pub fn said(&self) -> Option<String> {
        (!self.lifted.is_empty()).then(|| {
            format!(
                "agreed to a client offering {}, lifted to this daemon's current",
                self.lifted.join(", ")
            )
        })
    }
}

/// Whether the offer in `offered` (the `ctxloom-api` request header's text;
/// none when the request carries none) is agreed by `accepts`: every package
/// lies in its family's range, and the daemon API's is among them. A package
/// of a family the daemon does not know is newer than anything it serves
/// (`current` 0). One below a floor, or no daemon API offered at all, is
/// unliftable. An offer that is absent, blank or does not read is refused
/// unoffered. Every refusal says what the daemon accepts. Agreed, it names
/// the packages in `accepts` order, and those below their family's current:
/// the ones the daemon lifts.
pub fn negotiate(
    accepts: &[v1::PackageRange],
    offered: Option<&str>,
) -> Result<Agreed, ApiRefusal> {
    let text = offered.unwrap_or_default();
    let unoffered = || {
        ApiRefusal::of(&v1::ClientRevisionUnoffered {
            offered: text.to_string(),
            accepts: accepts.to_vec(),
        })
    };
    let packages = Packages::read(text).map_err(|_| unoffered())?;
    if packages.is_empty() {
        return Err(unoffered());
    }
    let mut lifted = Vec::new();
    for package in packages.iter() {
        let range = split(package).and_then(|(family, version)| {
            let range = accepts.iter().find(|range| range.family == family)?;
            Some((range, version))
        });
        let Some((range, version)) = range else {
            return Err(newer(accepts, package, 0));
        };
        if version > range.current {
            return Err(newer(accepts, package, range.current));
        }
        if version < range.floor {
            return Err(unliftable(accepts, package, range.floor));
        }
        if version < range.current {
            lifted.push(package.to_string());
        }
    }
    let api = accepts.iter().find(|range| range.family == API_FAMILY);
    if let Some(range) = api {
        if packages.of_family(API_FAMILY).is_empty() {
            let floor = format!("{API_FAMILY}.v{}", range.floor);
            return Err(unliftable(accepts, &floor, range.floor));
        }
    }
    let agreed = accepts
        .iter()
        .flat_map(|range| {
            packages
                .of_family(&range.family)
                .iter()
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    Ok(Agreed {
        packages: Packages::of(agreed),
        lifted,
    })
}

/// The family and package of the service a call's `path`
/// (`/ctxloom.v2.CtxloomService/GetDaemon`,
/// `/ctxloom.runner.v1.RunnerService/Attach`) is made on, when that family
/// is one of [`PATH_FAMILIES`]; none for a path of another service (the
/// coordinator's) or of another family.
fn path_package(path: &str) -> Option<(&str, &str)> {
    let service = path.strip_prefix('/')?.split('/').next()?;
    let (package, _) = service.rsplit_once('.')?;
    let (family, _) = split(package)?;
    PATH_FAMILIES.contains(&family).then_some((family, package))
}

/// [`negotiate`] for the call made on `path`: the offer is agreed as there,
/// and the package of the service the path names, when it is the daemon
/// API's or the runner protocol's, is one the offer agreed of that family.
/// A call on the service of a package it did not name is refused
/// `CallPackageUnoffered` (`agreed`: what was agreed of that family),
/// whatever else is right with it. A lifecycle call (`GetDaemon`,
/// `StopDaemon`) offers the first package alone and calls its service, which
/// this holds; so does a runner, offering [`runner_offer`] and calling its
/// own protocol.
pub fn negotiate_call(
    accepts: &[v1::PackageRange],
    offered: Option<&str>,
    path: &str,
) -> Result<Agreed, ApiRefusal> {
    let agreed = negotiate(accepts, offered)?;
    let Some((family, package)) = path_package(path) else {
        return Ok(agreed);
    };
    let of_family = agreed.packages.of_family(family);
    if of_family.iter().any(|named| named == package) {
        return Ok(agreed);
    }
    Err(ApiRefusal::of(&v1::CallPackageUnoffered {
        package: package.to_string(),
        agreed: of_family.iter().map(str::to_string).collect(),
        accepts: accepts.to_vec(),
    }))
}

/// What a runner makes of a daemon's refusal of its offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerOfferRead {
    /// The daemon is older than the runner (`ClientRevisionNewer`): it does
    /// not serve the runner protocol yet. The runner keeps what it holds and
    /// tries again, as it does with a daemon that is down.
    NotYet,
    /// The runner is older than the daemon's floor
    /// (`ClientRevisionUnliftable`): no daemon of this revision will take
    /// it. The runner ends its session cleanly.
    Unliftable,
}

/// How a runner reads `rejection`, the typed refusal a daemon answered its
/// call with: none for a refusal that is not about the revision of its
/// offer.
pub fn runner_reads(rejection: &Rejection) -> Option<RunnerOfferRead> {
    match rejection {
        Rejection::Api(ApiRejection::ClientRevisionNewer { .. }) => Some(RunnerOfferRead::NotYet),
        Rejection::Api(ApiRejection::ClientRevisionUnliftable { .. }) => {
            Some(RunnerOfferRead::Unliftable)
        }
        _ => None,
    }
}

fn newer(accepts: &[v1::PackageRange], package: &str, current: u32) -> ApiRefusal {
    ApiRefusal::of(&v1::ClientRevisionNewer {
        package: package.to_string(),
        current,
        accepts: accepts.to_vec(),
    })
}

fn unliftable(accepts: &[v1::PackageRange], package: &str, floor: u32) -> ApiRefusal {
    ApiRefusal::of(&v1::ClientRevisionUnliftable {
        package: package.to_string(),
        floor,
        accepts: accepts.to_vec(),
    })
}

#[cfg(test)]
#[path = "revision.test.rs"]
mod tests;
