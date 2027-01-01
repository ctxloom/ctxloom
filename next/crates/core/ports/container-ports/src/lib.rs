//! What ctxloom-next asks of the outside to build an image and to try the wall: the container runtimes on the machine (podman and
//! docker, both without administrator's rights), the project's own files, the machine's addresses, a service of the check's own, and
//! the owners of what is made. As small as those two commands need; what the proxy and the start need is added when they are built.
//!
//! Everything a command makes in a runtime carries ctxloom's label with its owner ([`LABEL_OWNER`]), so that the next command finds
//! what a killed one left (an owner that is gone) and nothing else.

mod error;
#[cfg(feature = "test-support")]
pub mod fakes;
mod types;
mod way_out;

#[cfg(feature = "test-support")]
use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

pub use container_rules::way_out::{answer, Answer, Cidr, Sites};
pub use container_rules::{Runtime, RuntimeFacts};
pub use error::{diagnostic_samples, ProxyError, RuntimeError, EN_US};
#[cfg(feature = "test-support")]
pub use types::HoleNetwork;
pub use types::{
    AgentBox, AgentPipes, BoxNetwork, BoxOutcome, BoxRun, BuildContext, Claim, ClosedNetwork,
    Connection, Containerfile, Cut, DevcontainerFile, ImageBuild, ImageFacts, Kind, Labelled,
    Mount, NetworkFacts, NetworkKind, NetworkMake, Outcome, OutwardNetwork, RunningBox, ServiceBox,
    ServiceNetwork, StreamBox, StreamOutcome, LABEL_IMAGE, LABEL_OWNER, LABEL_PROGRAM, LABEL_PROXY,
    LABEL_PROXY_SHA256, LABEL_VERSION,
};
pub use way_out::Control;
#[cfg(feature = "test-support")]
pub use way_out::Weakening;
pub use way_out::{
    ArchiveMember, Fetched, Limits, Placed, PlanFile, Proxies, ProxyAdapter, ProxyNeeds, ProxyPlan,
    ReleasePin,
};

/// The runtimes that are installed on the machine.
pub trait Runtimes: Send + Sync {
    /// Each runtime that is installed, with what is known of it: whether it answers and whether it runs without administrator's rights.
    fn installed(&self) -> Vec<RuntimeFacts>;
    /// The runtime, to be driven.
    fn open(&self, runtime: Runtime) -> Arc<dyn ContainerRuntime>;
}

/// One container runtime. Every box it makes keeps the wall of ISO-WALL-001 but for the network that the request names: no right of an
/// administrator, nothing of the person's mounted, an empty environment, IPv6 off.
pub trait ContainerRuntime: Send + Sync {
    fn runtime(&self) -> Runtime;

    /// The name by which a box of this runtime reaches the machine, for the attempt at it. Only the attack suite asks.
    #[cfg(feature = "test-support")]
    fn host_name(&self) -> &'static str;

    /// Builds an image, telling `log` each line the runtime said; its facts.
    fn build(
        &self,
        build: &ImageBuild,
        log: &mut dyn FnMut(&str),
    ) -> Result<ImageFacts, RuntimeError>;

    /// The image that `reference` (a tag or an id) names, if it is there.
    fn image(&self, reference: &str) -> Result<Option<ImageFacts>, RuntimeError>;

    /// Whether this runtime, for this user, can hold a limit on the memory of a box: a rootless podman on a system that does not give the
    /// user the memory controller cannot, and makes a box without the limit. Docker is taken to be able.
    fn can_limit_memory(&self) -> bool {
        true
    }

    /// The images that carry the label `label`, whatever its value.
    fn images_labelled(&self, label: &str) -> Result<Vec<ImageFacts>, RuntimeError>;

    /// Removes the image `reference` names, only its names and what nothing else uses.
    fn remove_image(&self, reference: &str) -> Result<(), RuntimeError>;

    /// Makes a box, runs its command to its end (ended after `run.wait`), takes what it said, and removes it, whatever came of it.
    fn run_box(&self, run: &BoxRun) -> Result<BoxOutcome, RuntimeError>;

    /// A box in which an agent works: made, its environment looked at (a variable that is not allowed ends it before it is started),
    /// then started, with its input and its two outputs as streams. The box is removed by [`RunningBox::wait`]; what a killed command
    /// left of it is found by its label.
    fn start_agent(
        &self,
        agent: &AgentBox,
    ) -> Result<(Arc<dyn RunningBox>, AgentPipes), RuntimeError>;

    /// A box that writes a stream: made, given its input, started, and its output written to `sink` as bytes, at most `run.max_bytes` of
    /// it and for at most `run.within`; past either it is ended by its name (the rest of what it says is thrown away) and the outcome says
    /// which. The box is removed whatever came of it.
    fn run_stream(
        &self,
        run: &StreamBox,
        sink: &mut dyn std::io::Write,
    ) -> Result<StreamOutcome, RuntimeError>;

    /// A closed network: one that leads nowhere, without an address of the runtime's own on it.
    fn make_network(&self, make: &NetworkMake) -> Result<NetworkFacts, RuntimeError>;

    /// The network that a box without a network of its own is on: the runtime's default. Only the attack suite asks.
    #[cfg(feature = "test-support")]
    fn default_network(&self) -> Result<NetworkFacts, RuntimeError>;

    /// A box that stays: made, joined to each of its networks, and started. It is not removed when it ends: [`ContainerRuntime::remove`]
    /// does that.
    fn start_service(&self, service: &ServiceBox) -> Result<(), RuntimeError>;

    /// Whether the box `name` has said `mark` in its log within `within`: false when it has not (it ended, or the time is out).
    fn wait_logged(&self, name: &str, mark: &str, within: Duration) -> Result<bool, RuntimeError>;

    /// Everything that the box `name` has said, both streams, in the order that it was said.
    fn logs(&self, name: &str) -> Result<String, RuntimeError>;

    /// Ends the box `name` at once, without removing it: the way a running box is ended from another thread, and from the next command
    /// after a killed one.
    fn kill(&self, name: &str) -> Result<(), RuntimeError>;

    /// Whether the box `name` is running now: false for one that has ended or is not there.
    fn is_running(&self, name: &str) -> Result<bool, RuntimeError>;

    /// Waits, for at most `within`, until the box `name` has ended (or is not there) and says whether it has: the runtime's own wait, so
    /// that an end is heard when it comes and no box is looked at on a clock. False when it still runs after `within`.
    fn wait_ended(&self, name: &str, within: Duration) -> Result<bool, RuntimeError>;

    /// The ranges (`a.b.c.d/n`) of every network that the runtime has, ctxloom's or not: what a new range must not overlap.
    fn subnets_in_use(&self) -> Result<Vec<String>, RuntimeError>;

    /// The containers and networks that carry the label `label`, whatever its value.
    fn labelled(&self, label: &str) -> Result<Vec<Labelled>, RuntimeError>;

    /// Removes a container (running or not) or a network that [`ContainerRuntime::labelled`] named.
    fn remove(&self, thing: &Labelled) -> Result<(), RuntimeError>;
}

/// Who owns what a command makes: the command itself, until it ends or is killed.
pub trait Owners: Send + Sync {
    /// A new owner, living until the claim is dropped or the process ends.
    fn claim(&self) -> Result<Claim, RuntimeError>;
    /// Whether the owner `owner` is gone: it was claimed by a process that ended. An owner that is not known is gone.
    fn is_gone(&self, owner: &str) -> bool;
    /// Whether `owner` was made by this data directory: its id says whose it is. A command removes what it finds only if it is its own;
    /// what another data directory made may be living, and its lock files are not here to say.
    fn mine(&self, _owner: &str) -> bool {
        true
    }
    /// The owner has settled all that it made: what the owner kept of itself (its lock file) goes. Nothing where there is none.
    fn forget(&self, _owner: &str) {}
}

/// The project that the command is run in.
pub trait ProjectFiles: Send + Sync {
    /// The project's dev container file, where the dev container specification puts it; none when it has none.
    fn devcontainer(&self) -> Result<Option<DevcontainerFile>, RuntimeError>;
    /// Whether the person has trusted the project (`ctxloom-next project trust`).
    fn trusted(&self) -> bool;
    /// The project's folder, where an image's Dockerfile and context lie.
    fn folder(&self) -> std::path::PathBuf;
}

/// The machine's own addresses.
pub trait MachineAddresses: Send + Sync {
    /// Every IPv4 address of the machine's network cards but the loopback's.
    fn ipv4(&self) -> Result<Vec<Ipv4Addr>, RuntimeError>;
    /// The ranges (`a.b.c.d/n`) that the machine's routes lead to: what a new network's range must not overlap. None where they cannot be read.
    fn routes(&self) -> Result<Vec<String>, RuntimeError> {
        Ok(Vec::new())
    }
}

/// The id of an image that ctxloom itself built (a proxy's, an agent program's), kept in a file of the data directory that only ctxloom
/// writes, under the proxy's name, or `agent-` and the program's name. That id alone is started: an image
/// that merely carries its labels is anybody's.
pub trait RecordedImages: Send + Sync {
    fn record(&self, runtime: Runtime, name: &str, id: &str) -> Result<(), RuntimeError>;
    fn recorded(&self, runtime: Runtime, name: &str) -> Result<Option<String>, RuntimeError>;
}

/// The files that a run's proxy is given, made for it in a directory that only its box sees.
pub trait RunFiles: Send + Sync {
    /// Writes `files` into a new directory of the owner `owner`, readable by the box and by nobody that may write it, and reads each back.
    fn put(&self, owner: &str, files: &[PlanFile]) -> Result<Placed, RuntimeError>;
    /// Removes a directory that [`RunFiles::put`] made.
    fn drop_dir(&self, dir: &std::path::Path) -> Result<(), RuntimeError>;
    /// Removes every directory that [`RunFiles::put`] made for `owner`, which a command that was killed did not remove itself.
    fn drop_owned(&self, _owner: &str) {}
}

/// The program of a proxy, from where its makers released it.
pub trait Releases: Send + Sync {
    /// Fetches the archive of `pin`, compares its checksum and each member's with the pin's, and puts the members and `containerfile`
    /// into a new directory. A file that is not the pinned one is refused: nothing of it is kept.
    fn fetch(&self, pin: &ReleasePin, containerfile: &str) -> Result<Fetched, ProxyError>;
}

/// A service of the attack suite's own, on every address of the machine, which says what was said to it.
#[cfg(feature = "test-support")]
pub trait Beacons: Send + Sync {
    fn start(&self) -> Result<Box<dyn Beacon>, RuntimeError>;
}

/// A running service. It is ended when it is dropped.
#[cfg(feature = "test-support")]
pub trait Beacon: Send {
    /// The port it listens on.
    fn port(&self) -> u16;
    /// Each word that a connection brought, one for each connection made.
    fn heard(&self) -> BTreeSet<String>;
    /// How many connections it took in all, whatever they said: that a request was forwarded to it, which has no word of one's own to say.
    fn connected(&self) -> usize {
        0
    }
}
