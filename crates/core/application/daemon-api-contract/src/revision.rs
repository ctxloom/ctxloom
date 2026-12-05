//! The revision a client speaks and a daemon accepts: the proto package
//! families, each versioned on its own (`ctxloom.sessions.v1`). A client's
//! `speaks` lists the package of every family it sends; a daemon's `accepts`
//! says, per family, the oldest version it lifts and the newest it compiles.
//! A client is admitted when every package it speaks lies in its family's
//! range, whatever its build stamp.

use daemon_proto::v1;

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
pub fn speaks() -> Vec<String> {
    FAMILIES
        .iter()
        .map(|family| format!("{}.v{}", family.name, family.current))
        .collect()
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

/// Whether `speaks` is admitted by `accepts`: every package lies in its
/// family's range, and the daemon API's is among them. A package of a family
/// the daemon does not know, or that names no version, is newer than anything
/// it serves (`current` 0). One below a floor, or no daemon API spoken at all
/// (revision 0), is unliftable. Admitted, it names the packages below their
/// family's current: those the daemon lifts.
pub fn admit(accepts: &[v1::PackageRange], speaks: &[String]) -> Result<Vec<String>, ApiRefusal> {
    let mut lifted = Vec::new();
    for package in speaks {
        let range = split(package).and_then(|(family, version)| {
            let range = accepts.iter().find(|range| range.family == family)?;
            Some((range, version))
        });
        let Some((range, version)) = range else {
            return Err(ApiRefusal::of(&v1::ClientRevisionNewer {
                package: package.clone(),
                current: 0,
            }));
        };
        if version > range.current {
            return Err(ApiRefusal::of(&v1::ClientRevisionNewer {
                package: package.clone(),
                current: range.current,
            }));
        }
        if version < range.floor {
            return Err(unliftable(package, range.floor));
        }
        if version < range.current {
            lifted.push(package.clone());
        }
    }
    let api = accepts.iter().find(|range| range.family == API_FAMILY);
    let speaks_api = speaks
        .iter()
        .any(|package| split(package).is_some_and(|(family, _)| family == API_FAMILY));
    match (api, speaks_api) {
        (Some(range), false) => Err(unliftable(
            &format!("{API_FAMILY}.v{}", range.floor),
            range.floor,
        )),
        _ => Ok(lifted),
    }
}

fn unliftable(package: &str, floor: u32) -> ApiRefusal {
    ApiRefusal::of(&v1::ClientRevisionUnliftable {
        package: package.to_string(),
        floor,
    })
}

#[cfg(test)]
#[path = "revision.test.rs"]
mod tests;
