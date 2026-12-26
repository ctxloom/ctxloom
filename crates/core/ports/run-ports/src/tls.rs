//! The names a container listener's certificate is asked for (owner rulings
//! 2026-11-09, items 35-37): [`CertNames::for_plan`] is KEPT for M10b's
//! container arrival (OD-13). The certificate and its environment form are
//! `engine-ports`'.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::bind::BindPlan;

/// Every address a child may dial for one run: the ips and the dns names the
/// certificate must cover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertNames {
    ips: Vec<IpAddr>,
    dns: Vec<String>,
}

impl CertNames {
    /// These names, sorted, none twice.
    pub fn new(ips: Vec<IpAddr>, dns: Vec<String>) -> CertNames {
        CertNames {
            ips: ips
                .into_iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            dns: dns
                .into_iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        }
    }

    /// The loopback addresses, the bind and the told host of `plan`.
    pub fn for_plan(plan: &BindPlan) -> CertNames {
        let mut ips = BTreeSet::from([
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            plan.bind_addr,
        ]);
        let mut dns = BTreeSet::new();
        match plan.told_host.parse::<IpAddr>() {
            Ok(told) => ips.insert(told),
            Err(_) => dns.insert(plan.told_host.clone()),
        };
        CertNames {
            ips: ips.into_iter().collect(),
            dns: dns.into_iter().collect(),
        }
    }

    /// The IP addresses, sorted, none twice.
    pub fn ips(&self) -> Vec<IpAddr> {
        self.ips.clone()
    }

    /// The dns names, sorted, none twice.
    pub fn dns(&self) -> Vec<String> {
        self.dns.clone()
    }
}

#[cfg(test)]
#[path = "tls.test.rs"]
mod tests;
