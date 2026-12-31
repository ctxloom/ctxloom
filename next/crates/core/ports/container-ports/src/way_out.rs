//! The seam of the way out (ISO-NET-005): what ctxloom hands a proxy's adapter, and what the adapter hands back. Everything of a proxy
//! that only that proxy knows is behind [`ProxyAdapter`]; the rest (the networks, the sites, the record) is in ctxloom's words.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use crate::error::ProxyError;
use crate::{Connection, Sites};

/// What ctxloom hands the adapter for one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyNeeds {
    /// Its address in the closed network, where it listens and nowhere else.
    pub listen: Ipv4Addr,
    pub port: u16,
    /// The ranges to refuse besides what the proxy refuses by itself.
    pub deny_ranges: Vec<String>,
    pub sites: Sites,
    /// What the person's settings say under `container.proxies.<name>`, for this adapter alone. Today none understands any.
    pub own: BTreeMap<String, Value>,
}

/// A file for the proxy's box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanFile {
    pub name: String,
    pub text: String,
}

/// What a proxy's box is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub memory_mb: u32,
    pub cpus: u32,
    pub pids: u32,
}

/// What the adapter hands back for one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyPlan {
    /// The files for its box.
    pub files: Vec<PlanFile>,
    /// Where the box sees them.
    pub inside: String,
    /// What it is asked to do, after the image's own program.
    pub command: Vec<String>,
    /// What its log says when it is ready: a line that holds this.
    pub ready: String,
    pub limits: Limits,
    /// How a program in the agent's box names the proxy (`http://10.231.7.18:4750`).
    pub url: String,
}

/// A part of the wall taken away, for the attack suite's control run: where what the wall stops must succeed. It exists only with the
/// feature `test-support`: the program that people use has no way to say it.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weakening {
    /// The proxy no longer refuses the private ranges.
    PrivateRangesAllowed,
    /// The proxy no longer limits how many tunnels are open at once.
    NoTunnelLimit,
}

/// Which control a plan is made for: none, in the program that people use (a unit value, which carries nothing); in the attack suite
/// the part of the wall that is taken away, or none.
#[cfg(feature = "test-support")]
pub type Control = Option<Weakening>;
#[cfg(not(feature = "test-support"))]
pub type Control = ();

/// A member of a release's archive, and the checksum that it must have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveMember {
    /// Its path in the archive.
    pub path: &'static str,
    /// Its name in the directory that the image is built from.
    pub name: &'static str,
    pub sha256: &'static str,
}

/// The released program of a proxy: where it is fetched from, and what it must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReleasePin {
    pub url: &'static str,
    pub archive_sha256: &'static str,
    /// The program, which an image is made to run.
    pub program: ArchiveMember,
    /// The licence, which goes into the image beside it.
    pub licence: ArchiveMember,
}

/// What a fetch made: the directory that an image is built from, and the instructions in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    pub dir: PathBuf,
    pub containerfile: PathBuf,
}

/// Files that were written for a box, and what was read back from them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub dir: PathBuf,
    pub read_back: Vec<PlanFile>,
}

/// One proxy, as ctxloom drives it. The adapter reads nothing from a project and runs nothing.
pub trait ProxyAdapter: Send + Sync {
    /// The name that a setting gives it.
    fn name(&self) -> &'static str;
    /// The version of the released program.
    fn version(&self) -> &'static str;
    /// Where the program comes from and what it is.
    fn release(&self) -> ReleasePin;
    /// The instructions of the image that holds the program: it needs nothing but the pinned members.
    fn containerfile(&self) -> String;
    /// Where the program of the image is, for the checksum label.
    fn plan(&self, needs: &ProxyNeeds, control: Control) -> Result<ProxyPlan, ProxyError>;
    /// Whether the files as they were read back are what the plan meant: a word that the proxy does not know may be passed over by it in
    /// silence, and a refusal here stops the start instead.
    fn verify(
        &self,
        needs: &ProxyNeeds,
        control: Control,
        read_back: &[PlanFile],
    ) -> Result<(), ProxyError>;
    /// The connections that its log tells of, in ctxloom's words; a line that is not about a connection is left out.
    fn connections(&self, log: &str) -> Vec<Connection>;
    /// What this proxy cannot do, in a few words each: `worker show` says it, and a request for it is refused.
    fn cannot(&self) -> Vec<&'static str>;
}

/// The proxies that ctxloom has an adapter for.
#[derive(Clone)]
pub struct Proxies {
    adapters: Vec<Arc<dyn ProxyAdapter>>,
    /// The one that is used when the settings name none.
    default: &'static str,
}

impl Proxies {
    pub fn new(adapters: Vec<Arc<dyn ProxyAdapter>>, default: &'static str) -> Proxies {
        Proxies { adapters, default }
    }

    /// The names of the adapters, in the order they were given.
    pub fn known(&self) -> Vec<&'static str> {
        self.adapters.iter().map(|a| a.name()).collect()
    }

    /// The adapter that `asked` names, or the default one when none is asked for; an unknown name is refused, naming the known ones.
    pub fn pick(&self, asked: Option<&str>) -> Result<Arc<dyn ProxyAdapter>, ProxyError> {
        let name = asked.unwrap_or(self.default);
        self.adapters
            .iter()
            .find(|a| a.name() == name)
            .cloned()
            .ok_or_else(|| ProxyError::Unknown {
                name: name.to_owned(),
                known: self.known().join(", "),
            })
    }
}
