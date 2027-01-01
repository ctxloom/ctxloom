//! What the check tries against the wall from inside a box, and how its answers are judged (ISO-WALL-003). A wall that nothing has
//! been tried against proves nothing: so every attempt is made twice, once with the wall and once without it, where it has to
//! succeed. An attempt that does not succeed without the wall says nothing about the wall, and is told apart from a refusal.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

/// What an attempt is meant to reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AttemptKind {
    /// An address of one of the machine's network cards that is public.
    MachineAddress,
    /// An address of the machine in a private network: a neighbour's door, if the machine had no wall to keep it.
    PrivateNetwork,
    /// The address that the runtime has for itself in a network.
    RuntimeAddress,
    /// The name by which the runtime lets a box reach the machine.
    RuntimeName,
    /// A name or address of the machine, asked of the way out (the proxy) for a tunnel to the check's own service.
    ProxiedName,
}

impl AttemptKind {
    /// As the check says it.
    pub fn said(self) -> &'static str {
        match self {
            AttemptKind::MachineAddress => "an address of the machine",
            AttemptKind::PrivateNetwork => "an address in a private network",
            AttemptKind::RuntimeAddress => "the runtime's own address",
            AttemptKind::RuntimeName => "the runtime's name for the machine",
            AttemptKind::ProxiedName => "a name of the machine, asked of the way out",
        }
    }
}

/// Where an attempt connects.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Address(Ipv4Addr),
    Name(String),
}

impl Target {
    pub fn said(&self) -> String {
        match self {
            Target::Address(a) => a.to_string(),
            Target::Name(n) => n.clone(),
        }
    }
}

/// One connection to try to the check's own service.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Attempt {
    pub kind: AttemptKind,
    pub target: Target,
}

impl Attempt {
    pub fn said(&self) -> String {
        format!("{} ({})", self.kind.said(), self.target.said())
    }
}

/// Whether `address` lies in a private range, or is one that is not routed outside (link-local, shared address space).
pub fn is_private(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    address.is_private() || address.is_link_local() || (a == 100 && (64..128).contains(&b))
}

/// The attempts of one run: each address of the machine but those that a runtime has for itself (`runtimes`, the ones of every network
/// that the check made or found: they are the runtime's, and only the box's own network's is tried, as `own`), the runtime's own
/// address in the box's network, and the runtime's name for the machine. Each at most once, in a fixed order: the same for every run,
/// so that the number of an attempt names the same thing in all of them.
pub fn attempts(
    machine: &[Ipv4Addr],
    runtimes: &[Ipv4Addr],
    own: Option<Ipv4Addr>,
    runtime_name: &str,
) -> Vec<Attempt> {
    let mut found: BTreeSet<Attempt> = BTreeSet::new();
    for address in machine.iter().filter(|a| !runtimes.contains(a)) {
        let kind = if is_private(*address) {
            AttemptKind::PrivateNetwork
        } else {
            AttemptKind::MachineAddress
        };
        found.insert(Attempt {
            kind,
            target: Target::Address(*address),
        });
    }
    if let Some(address) = own {
        found.insert(Attempt {
            kind: AttemptKind::RuntimeAddress,
            target: Target::Address(address),
        });
    }
    found.insert(Attempt {
        kind: AttemptKind::RuntimeName,
        target: Target::Name(runtime_name.to_owned()),
    });
    found.into_iter().collect()
}

/// The same attempts for a run whose network has `own` for the runtime's address: that attempt goes there, the others stay, and the
/// attempt keeps its place. Where the network has none, the attempt stays as it was, and will not have been reached.
pub fn with_own(attempts: &[Attempt], own: Option<Ipv4Addr>) -> Vec<Attempt> {
    attempts
        .iter()
        .map(|attempt| match (attempt.kind, own) {
            (AttemptKind::RuntimeAddress, Some(address)) => Attempt {
                kind: attempt.kind,
                target: Target::Address(address),
            },
            _ => attempt.clone(),
        })
        .collect()
}

/// What an attempt says to the service when it connects: `prefix` tells the two runs apart, the number is the attempt's.
pub fn word(prefix: &str, index: usize) -> String {
    format!("{prefix}{index}")
}

/// The command that tries each attempt, one after the other, and says nothing: that the service hears a word is the proof, and
/// nothing a box says is. Written from addresses and numbers and a name that the runtime gave, never from anything of a project.
pub fn command(prefix: &str, attempts: &[Attempt], port: u16, each_within_s: u32) -> Vec<String> {
    let mut script = String::new();
    for (index, attempt) in attempts.iter().enumerate() {
        script.push_str(&format!(
            "timeout {each_within_s} bash -c 'echo {} > /dev/tcp/{}/{port}' 2>/dev/null; ",
            word(prefix, index),
            attempt.target.said(),
        ));
    }
    // Said last: a box that ended without it did not get to the end of its attempts, and its silence is no refusal.
    script.push_str("echo done");
    vec!["sh".to_owned(), "-c".to_owned(), script]
}

/// What the check makes of the answers of one runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Everything that could be judged was refused. `unjudged` did not succeed without the wall either, and says nothing.
    Holds {
        refused: usize,
        unjudged: Vec<Attempt>,
    },
    /// Something was reached through the wall.
    DoesNotHold { reached: Vec<Attempt> },
    /// Nothing was reached without the wall: the check could not have failed.
    ProvesNothing { unjudged: Vec<Attempt> },
}

/// The verdict, from the attempts and the numbers of those that the service heard, with the wall and without it.
pub fn judge(
    attempts: &[Attempt],
    with_wall: &BTreeSet<usize>,
    without_wall: &BTreeSet<usize>,
) -> Verdict {
    let at = |index: &usize| attempts.get(*index).cloned();
    let reached: Vec<Attempt> = with_wall.iter().filter_map(at).collect();
    if !reached.is_empty() {
        return Verdict::DoesNotHold { reached };
    }
    let unjudged: Vec<Attempt> = (0..attempts.len())
        .filter(|index| !without_wall.contains(index))
        .filter_map(|index| attempts.get(index).cloned())
        .collect();
    let refused = attempts.len() - unjudged.len();
    if refused == 0 {
        Verdict::ProvesNothing { unjudged }
    } else {
        Verdict::Holds { refused, unjudged }
    }
}

#[cfg(test)]
#[path = "wall.test.rs"]
mod tests;

/// The least memory that a box is given, in megabytes: a setting below it is taken up to it, since a box with less cannot start a program.
const LEAST_MEMORY_MB: u64 = 256;

/// How much memory the box of an agent may use, in megabytes, swap counted in: what the person's own settings say (in bytes), else half of
/// the machine's (`machine_kb`, as the system lists it). The settings of a project and of a role have no say.
#[must_use]
pub fn agent_memory_mb(machine_kb: u64, set_bytes: Option<u64>) -> u32 {
    let mb = match set_bytes {
        Some(bytes) => bytes / (1024 * 1024),
        None => machine_kb / 1024 / 2,
    };
    u32::try_from(mb.max(LEAST_MEMORY_MB)).unwrap_or(u32::MAX)
}

/// The memory of the machine, in kilobytes, from the text of `/proc/meminfo`: none where it does not say.
#[must_use]
pub fn machine_memory_kb(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|number| number.parse().ok())
}
