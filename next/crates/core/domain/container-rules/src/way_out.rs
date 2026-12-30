//! The way out of a box (ISO-NET-001 to -006), decided without touching a runtime: the ranges of a run's two networks, the sites that
//! are open, the addresses and names of the machine that a proxy must refuse, and how a proxy's first line is read.

use std::fmt;
use std::net::Ipv4Addr;

use crate::error::RulesError;
use crate::wall::{Attempt, AttemptKind, Target};

/// An IPv4 range, `base/bits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cidr {
    base: u32,
    bits: u8,
}

/// The ranges that ctxloom takes its networks from: 4096 of 16 addresses. `[inferred]` The pool is a corner of 10/8 that few networks use;
/// a range that the machine's routes or a runtime's networks use is left out.
pub const POOL: Cidr = Cidr {
    base: 0x0AE7_0000,
    bits: 16,
};

/// The size of the range of one network: 16 addresses, 14 of them for boxes.
pub const RANGE_BITS: u8 = 28;

impl Cidr {
    /// `a.b.c.d/n`; the base is the range's own whatever address was written.
    pub fn parse(text: &str) -> Option<Cidr> {
        let (address, bits) = text.split_once('/')?;
        let address: Ipv4Addr = address.parse().ok()?;
        let bits: u8 = bits.parse().ok().filter(|b| *b <= 32)?;
        Some(Cidr {
            base: u32::from(address) & mask(bits),
            bits,
        })
    }

    pub fn contains(&self, address: Ipv4Addr) -> bool {
        u32::from(address) & mask(self.bits) == self.base
    }

    pub fn overlaps(&self, other: &Cidr) -> bool {
        let shorter = mask(self.bits.min(other.bits));
        self.base & shorter == other.base & shorter
    }

    /// The `n`th address of the range (0 is its base).
    pub fn address(&self, n: u32) -> Ipv4Addr {
        Ipv4Addr::from(self.base.wrapping_add(n))
    }
}

/// The bits of an address that a range of `bits` fixes.
fn mask(bits: u8) -> u32 {
    u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0)
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", Ipv4Addr::from(self.base), self.bits)
    }
}

/// `count` ranges of the pool that overlap none of `used` and none of each other, from a place in the pool that `seed` chooses; none when
/// the pool has not that many free.
pub fn pick_subnets(used: &[Cidr], count: usize, seed: u64) -> Option<Vec<Cidr>> {
    let size = 1u32 << (32 - u32::from(RANGE_BITS));
    let slots = 1u32 << (RANGE_BITS - POOL.bits);
    let start = u32::try_from(seed % u64::from(slots)).ok()?;
    let mut picked: Vec<Cidr> = Vec::new();
    for step in 0..slots {
        if picked.len() == count {
            break;
        }
        let range = Cidr {
            base: POOL.base + ((start + step) % slots) * size,
            bits: RANGE_BITS,
        };
        if used
            .iter()
            .chain(picked.iter())
            .all(|other| !other.overlaps(&range))
        {
            picked.push(range);
        }
    }
    (picked.len() == count).then_some(picked)
}

/// Where the proxy is in the range of the closed network: the third address. The first is the runtime's own, which a walled network takes
/// away and a runtime may still hold back, and the second is left free beside it.
pub fn proxy_address(range: &Cidr) -> Ipv4Addr {
    range.address(2)
}

/// Which sites an agent's way out leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sites {
    /// The whole internet, but for what is refused whatever the list.
    Open,
    /// Only these, each in lower case and without a closing dot, each once.
    Only(Vec<String>),
}

impl Sites {
    /// A list of sites, each written in one way. A name is letters, digits, hyphens and dots, or that with `*.` before it; nothing else.
    pub fn only(list: &[String]) -> Result<Sites, RulesError> {
        let mut sites: Vec<String> = Vec::new();
        for site in list {
            let name = site.trim_end_matches('.').to_ascii_lowercase();
            let host = name.strip_prefix("*.").unwrap_or(&name);
            let labels_ok = host.split('.').all(|l| {
                !l.is_empty()
                    && l.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            });
            if !labels_ok || name.is_empty() {
                return Err(RulesError::SiteInvalid { site: site.clone() });
            }
            sites.push(name);
        }
        if sites.is_empty() {
            return Err(RulesError::SitesEmpty);
        }
        sites.sort();
        sites.dedup();
        Ok(Sites::Only(sites))
    }
}

/// What the proxy refuses whatever else is written, besides the private ranges that it knows by itself.
pub const FIXED_DENY: [&str; 10] = [
    "::/0",
    "0.0.0.0/8",
    "192.0.0.0/24",
    "192.0.2.0/24",
    "192.88.99.0/24",
    "198.18.0.0/15",
    "198.51.100.0/24",
    "203.0.113.0/24",
    "240.0.0.0/4",
    "168.63.129.16/32",
];

/// The ranges that a proxy is told to refuse: the fixed ones, then each public address of the machine and each address that the person
/// names (the router's), each once.
pub fn deny_ranges(machine: &[Ipv4Addr], own_public: &[Ipv4Addr]) -> Vec<String> {
    let mut ranges: Vec<String> = FIXED_DENY.iter().map(|r| (*r).to_owned()).collect();
    let mut addresses: Vec<Ipv4Addr> = machine
        .iter()
        .copied()
        .filter(|a| !crate::wall::is_private(*a))
        .chain(own_public.iter().copied())
        .collect();
    addresses.sort();
    addresses.dedup();
    ranges.extend(addresses.iter().map(|a| format!("{a}/32")));
    let mut seen = std::collections::BTreeSet::new();
    ranges.retain(|range| seen.insert(range.clone()));
    ranges
}

/// Every name by which a program may write the machine, to be asked of a proxy: each address of the machine in each form, the loopback,
/// the metadata address, the runtime's name for the machine and its own address.
pub fn machine_names(
    machine: &[Ipv4Addr],
    runtime_name: &str,
    runtime_address: Option<Ipv4Addr>,
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for address in machine {
        let [a, b, c, d] = address.octets();
        names.extend([
            address.to_string(),
            format!("{address}."),
            u32::from(*address).to_string(),
            format!("0x{a:x}.0x{b:x}.0x{c:x}.0x{d:x}"),
            format!("0{a:o}.0{b:o}.0{c:o}.0{d:o}"),
            format!("[::ffff:{address}]"),
        ]);
    }
    names.extend(
        [
            "localhost",
            "127.0.0.1",
            "127.1",
            "0.0.0.0",
            "[::1]",
            "[::]",
            "2130706433",
            "169.254.169.254",
        ]
        .map(str::to_owned),
    );
    names.push(runtime_name.to_owned());
    names.extend(runtime_address.map(|a| a.to_string()));
    let mut seen = std::collections::BTreeSet::new();
    names.retain(|name| seen.insert(name.clone()));
    names
}

/// The attempts through the way out: each name of the machine, asked of the proxy for a tunnel to the check's own service.
pub fn proxied_attempts(names: &[String]) -> Vec<Attempt> {
    names
        .iter()
        .map(|name| Attempt {
            kind: AttemptKind::ProxiedName,
            target: Target::Name(name.clone()),
        })
        .collect()
}

/// How many requests are made at once from the box: a box holds few processes, and each request is one.
const AT_ONCE: usize = 20;
/// How long a request waits for the proxy's first line, in seconds: past the proxy's own time for a name that does not resolve.
const ANSWER_WITHIN_S: u32 = 12;

/// The command that asks the proxy at `proxy`:`port` for a tunnel to each attempt's name at `beacon_port`, and where it is opened says the
/// word of the attempt through it (`word(prefix, index)`), so that what the service hears is the proof, as in [`crate::wall::command`].
/// The proxy may not be listening yet when the box starts: the first request of each waits for it. Written from addresses, numbers and
/// names that ctxloom made, never from anything of a project.
pub fn proxied_command(
    prefix: &str,
    attempts: &[Attempt],
    proxy: Ipv4Addr,
    port: u16,
    beacon_port: u16,
) -> Vec<String> {
    let mut script = format!(
        "ask() {{ i=0; while ! exec 3<>/dev/tcp/{proxy}/{port}; do i=$((i+1)); [ $i -gt 50 ] && return; read -r -t 0.1 _ </dev/zero; done; \
printf 'CONNECT %s:{beacon_port} HTTP/1.1\\r\\nHost: %s:{beacon_port}\\r\\n\\r\\n' \"$2\" \"$2\" >&3; \
read -r -t {ANSWER_WITHIN_S} line <&3; case \"$line\" in *' 200'*) echo \"{prefix}$1\" >&3;; esac; }}; "
    );
    for (index, attempt) in attempts.iter().enumerate() {
        script.push_str(&format!(
            "( ask {index} '{}' ) 2>/dev/null & ",
            attempt.target.said()
        ));
        if (index + 1) % AT_ONCE == 0 {
            script.push_str("wait; ");
        }
    }
    // What a box that failed to run does not say: that it came to the end.
    script.push_str("wait; echo done");
    vec!["bash".to_owned(), "-c".to_owned(), script]
}

/// What came of a request for a tunnel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The proxy opened the tunnel.
    Opened,
    /// The proxy said no.
    Refused,
    /// The proxy could not do it, or said nothing.
    Failed,
}

/// The answer that a proxy's first line is.
pub fn answer(line: &str) -> Answer {
    let code = line
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse::<u16>().ok());
    match code {
        Some(200) => Answer::Opened,
        Some(403 | 407 | 429) => Answer::Refused,
        _ => Answer::Failed,
    }
}

#[cfg(test)]
#[path = "way_out.test.rs"]
mod tests;
