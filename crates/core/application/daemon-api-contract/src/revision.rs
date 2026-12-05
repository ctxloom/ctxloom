//! The packages a client offers and a daemon accepts: the proto package
//! families, each versioned on its own (`ctxloom.sessions.v1`). A client's
//! offer lists the package of every family it sends, in the `ctxloom-api`
//! request header; a daemon's `accepts` says, per family, the oldest version
//! it lifts and the newest it compiles. The daemon agrees on an offer when
//! every package it names lies in its family's range, whatever the client's
//! build stamp, and echoes the agreement in the answer's `ctxloom-api` header
//! (proactive content negotiation, RFC 9110 section 12). The judge reads
//! headers alone, never a body.

use daemon_proto::{v1, Packages};

use crate::ApiRefusal;

/// One family of proto packages, and the range of its versions.
struct Family {
    name: &'static str,
    floor: u32,
    current: u32,
}

/// Every family under `proto/ctxloom/`: the daemon API and the domains'.
/// `floor == current` until a family has a second package.
const FAMILIES: [Family; 7] = [
    Family {
        name: "ctxloom",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.approvals",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.library",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.runs",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.sessions",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.settings",
        floor: 1,
        current: 1,
    },
    Family {
        name: "ctxloom.trust",
        floor: 1,
        current: 1,
    },
];

/// The family a client must speak to call the daemon at all.
const API_FAMILY: &str = "ctxloom";

/// The package of every family this build sends, at its current version.
pub fn offer() -> Packages {
    Packages::of(
        FAMILIES
            .iter()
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
