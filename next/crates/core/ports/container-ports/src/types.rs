//! The words of the ports.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

/// The label on what a command makes to be removed again (containers and networks): the owner's id.
pub const LABEL_OWNER: &str = "io.ctxloom.next.owner";
/// The label on an image that ctxloom-next built: what it is, `base` or `agent`.
pub const LABEL_IMAGE: &str = "io.ctxloom.next.image";
/// The label on an agent image: the agent's program.
pub const LABEL_PROGRAM: &str = "io.ctxloom.next.program";
/// The label on an image: the version of ctxloom-next that built it.
pub const LABEL_VERSION: &str = "io.ctxloom.next.version";
/// The label on a proxy's image: the proxy's adapter, by name.
pub const LABEL_PROXY: &str = "io.ctxloom.next.proxy";
/// The label on a proxy's image: the checksum (sha256, hexadecimal) of the proxy's program that is in it.
pub const LABEL_PROXY_SHA256: &str = "io.ctxloom.next.proxy-sha256";

/// Where the instructions of a build are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Containerfile {
    /// A file of the project.
    Path(PathBuf),
    /// Text that ctxloom brings.
    Text(String),
}

/// What a build may read besides its instructions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildContext {
    /// A folder of the project.
    Folder(PathBuf),
    /// Nothing: an empty folder.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageBuild {
    /// The name that the image is given.
    pub tag: String,
    pub containerfile: Containerfile,
    pub context: BuildContext,
    pub target: Option<String>,
    /// Build arguments, by name.
    pub args: Vec<(String, String)>,
    pub labels: Vec<(String, String)>,
}

/// An image as the runtime knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageFacts {
    /// Its id, `sha256:` and sixty-four hexadecimal digits: what a start uses.
    pub id: String,
    pub size: u64,
    /// When it was made, as the runtime says it (a time that sorts as text).
    pub created: String,
    pub tags: Vec<String>,
    pub labels: BTreeMap<String, String>,
}

/// The network that a box is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoxNetwork {
    /// None at all.
    Nothing,
    /// A closed network that [`crate::ContainerRuntime::make_network`] made, by name.
    Closed(ClosedNetwork),
    /// A closed network that keeps the runtime's own address: the part of the wall taken away, for a control. Only the attack suite
    /// has it: the program that people use has no such box.
    #[cfg(feature = "test-support")]
    Hole(HoleNetwork),
    /// A network that leads out: the part of the wall taken away, for a control. Only the attack suite has it.
    #[cfg(feature = "test-support")]
    Outward(OutwardNetwork),
    /// The runtime's default network: without the wall. Only the attack suite has it.
    #[cfg(feature = "test-support")]
    Default,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxRun {
    pub name: String,
    pub image: String,
    pub network: BoxNetwork,
    /// The box is given the runtime's name for the machine ([`crate::ContainerRuntime::host_name`]).
    pub host_name: bool,
    pub command: Vec<String>,
    pub labels: Vec<(String, String)>,
    /// How long the command may take before the box is ended.
    pub wait: Duration,
}

/// A directory of the machine that a box sees: read-only unless it says `write`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    /// Where it is on the machine.
    pub outside: PathBuf,
    /// Where the box sees it. A worktree is at the same path as outside, so that what the program keeps by a path is found again.
    pub inside: PathBuf,
    pub write: bool,
}

/// A box in which an agent works: made, looked at before it can do anything, and started with its input and its two outputs as
/// streams. It keeps the wall of every box (no right of an administrator, no new right, the system read-only, IPv6 off), is on a closed
/// network and nothing else, and has what it is given and nothing besides. Its memory is limited, swap counted in; its processes are as
/// many as the runtime allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentBox {
    pub name: String,
    /// The image's id.
    pub image: String,
    pub network: ClosedNetwork,
    /// Every one of ctxloom's labels, the owner's among them (`LABEL_OWNER`).
    pub labels: Vec<(String, String)>,
    pub mounts: Vec<Mount>,
    /// The environment that ctxloom gives the box, besides what the image and the role set. The runtime is told to pass nothing of the
    /// person's own environment in. A value is given to the box's first process on the box's own input, before the request, and to the
    /// runtime nowhere: not in a command line, not in its environment, not in what it keeps of the box on a disk.
    pub env: Vec<(String, String)>,
    pub work_dir: PathBuf,
    pub command: Vec<String>,
    /// The most memory that the box may use, swap counted in, in megabytes: a program of it that wants more is ended by the runtime.
    pub memory_mb: u32,
}

/// A box that writes a stream (the second box, which brings out what an agent committed): the wall of every box, no network, no
/// environment of the person's, no login, no worktree, and nothing that is writable but a small scratch. It sees only the directories it
/// is given, each read-only and at the path it has outside. What it writes on its output is read as bytes, up to a size and a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamBox {
    pub name: String,
    /// The image's id.
    pub image: String,
    /// Every one of ctxloom's labels, the owner's among them (`LABEL_OWNER`), by which a killed command's box is found.
    pub labels: Vec<(String, String)>,
    pub read_only: Vec<PathBuf>,
    pub command: Vec<String>,
    /// What it is given on its input, after which the input is closed.
    pub input: Vec<u8>,
    /// The most that it may write on its output; it is ended by its name when it says more.
    pub max_bytes: u64,
    /// How long it has; it is ended by its name when the time is over.
    pub within: Duration,
}

/// Why the end of a stream box was not its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// It said more than it was allowed: the rest was thrown away and the box was ended by its name.
    TooLong,
    /// Its time was over: the box was ended by its name.
    TimedOut,
}

/// How a stream box ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamOutcome {
    /// The command's exit code; none when the box was ended.
    pub exit: Option<i32>,
    /// What it said on its error output, as far as a few kilobytes of it go.
    pub stderr: String,
    /// How many bytes reached the sink.
    pub bytes: u64,
    pub cut: Option<Cut>,
}

/// What an agent's box takes in and says: its input, and its two outputs, each a stream.
pub struct AgentPipes {
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
}

/// A box that is running, by its name. The box is ended from outside by [`crate::ContainerRuntime::kill`] with that name, from any
/// thread or any later command.
pub trait RunningBox: Send + Sync {
    fn name(&self) -> &str;
    /// The process id, on this machine, of the runtime's own client that is attached to the box: what the run records of its agent.
    /// Ending that process is not ending the box; [`crate::ContainerRuntime::kill`] with the name is.
    fn pid(&self) -> u32;
    /// Waits until the box has ended and removes it, whatever came of it: the command's exit code, none when it was ended by a signal.
    fn wait(&self) -> Result<Option<i32>, crate::RuntimeError>;
    /// As [`RunningBox::wait`] when the box has ended, without waiting: none while it runs.
    fn try_wait(&self) -> Result<Option<Option<i32>>, crate::RuntimeError>;
    /// Whether a program of the box was ended because its memory ran out: known once the box has been waited for.
    fn out_of_memory(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxOutcome {
    /// The command's exit code; none when it was ended.
    pub exit: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkMake {
    pub name: String,
    pub labels: Vec<(String, String)>,
    /// The range that the network has, `a.b.c.d/n`; the runtime's own when none.
    pub subnet: Option<String>,
    pub kind: NetworkKind,
}

/// What a network that is made is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkKind {
    /// Leads nowhere, and has the options that take the runtime's own address away from it: the wall.
    Closed,
    /// Leads nowhere, and keeps the runtime's own address, which a box can reach: the hole that the options close. For the check's control.
    #[cfg(feature = "test-support")]
    ClosedWithHole,
    /// Leads out, as the runtime's default does. No wall's option applies to it.
    Outward,
}

/// A network that leads nowhere and has the wall's options, as a box of an agent may be put on it: only a network that was made and
/// looked at as a closed one gives one, never a request for one and never one that keeps the runtime's own address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedNetwork(String);

impl ClosedNetwork {
    /// The network that [`crate::ContainerRuntime::make_network`] made and found to be a closed one.
    pub fn of(made: &NetworkFacts) -> Option<ClosedNetwork> {
        (made.kind == Some(NetworkKind::Closed)).then(|| ClosedNetwork(made.name.clone()))
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

/// A network that leads nowhere and keeps the runtime's own address, which a box can reach: the attack suite's control. A box of an agent is
/// never put on it, and the program that people use has no such type.
#[cfg(feature = "test-support")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoleNetwork(String);

#[cfg(feature = "test-support")]
impl HoleNetwork {
    /// The network that [`crate::ContainerRuntime::make_network`] made and found to be one with the hole.
    pub fn of(made: &NetworkFacts) -> Option<HoleNetwork> {
        (made.kind == Some(NetworkKind::ClosedWithHole)).then(|| HoleNetwork(made.name.clone()))
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

/// A network that leads out: what the proxy's box is also on, and what a box is put on only to show what the wall stops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutwardNetwork(String);

impl OutwardNetwork {
    /// The network that [`crate::ContainerRuntime::make_network`] made and found to lead out.
    pub fn of(made: &NetworkFacts) -> Option<OutwardNetwork> {
        (made.kind == Some(NetworkKind::Outward)).then(|| OutwardNetwork(made.name.clone()))
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkFacts {
    /// The network's name, as it was made; empty for a network that was only looked at.
    pub name: String,
    /// What it was asked to be and the runtime says that it is: set by `make_network` after it looked at what it made, and by nothing
    /// else. None for a network that was not made here (the runtime's default).
    pub kind: Option<NetworkKind>,
    /// The address that the runtime has for itself in this network (also where it has taken it away): the first of its range.
    pub gateway: Option<Ipv4Addr>,
    pub subnet: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Container,
    Network,
}

/// A container or network that carries ctxloom's label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Labelled {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    /// The owner that the label names.
    pub owner: String,
}

/// A dev container's file, and the folder of the project that it lies in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevcontainerFile {
    /// The folder of the file, relative to the project (empty: the project's own).
    pub dir: String,
    pub text: String,
    /// The file's path relative to the project, as it is said to the person.
    pub path: String,
}

/// A claim on an owner's id, held until it is dropped.
pub struct Claim {
    pub id: String,
    _held: Box<dyn Send + Sync>,
}

impl Claim {
    pub fn new(id: String, held: Box<dyn Send + Sync>) -> Claim {
        Claim { id, _held: held }
    }
}

/// One network that a service is on, and its own address there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceNetwork {
    pub name: String,
    pub ip: Option<Ipv4Addr>,
}

/// A box that is started and left running (a proxy): the wall of every box, an empty environment, one folder of files read-only, and
/// the networks that it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceBox {
    pub name: String,
    pub image: String,
    pub labels: Vec<(String, String)>,
    /// The networks that it is on, the first with its address at the making of the box, the others joined before it starts.
    pub networks: Vec<ServiceNetwork>,
    /// Folders of the machine that the box sees, read-only: where on the machine, and where in the box.
    pub read_only: Vec<(PathBuf, String)>,
    /// What it is asked to do, after the image's own program.
    pub command: Vec<String>,
    pub memory_mb: u32,
    pub cpus: u32,
    pub pids: u32,
    /// The box is given the runtime's name for the machine, as an agent's box in a check is.
    pub host_name: bool,
}

/// One connection that a proxy was asked for, in ctxloom's own words (the names are those of OpenTelemetry's semantic conventions,
/// v1.46.0, where they are stable, and are written by the sink that keeps it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    /// The proxy's own name for it, which ties its lines together.
    pub id: String,
    /// `server.address`, `server.port`: what was asked for.
    pub server_address: String,
    pub server_port: Option<u16>,
    /// `network.peer.address`: the real address, when it is known (not for a connection that is still open or was refused).
    pub peer_address: Option<String>,
    /// `network.transport`: always `tcp` for a tunnel.
    pub transport: &'static str,
    /// `network.protocol.name`: `http` for a request that is not a tunnel, none for a tunnel.
    pub protocol: Option<String>,
    /// Start and end as the proxy says them (RFC 3339); no end while it is open.
    pub start: String,
    pub end: Option<String>,
    pub outcome: Outcome,
    /// `error.type`: why it was refused or failed.
    pub error_type: Option<String>,
    pub bytes_in: Option<u64>,
    pub bytes_out: Option<u64>,
}

/// What came of a connection (`ctxloom.outcome`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Allowed,
    Refused,
    Failed,
}

impl Outcome {
    pub fn word(self) -> &'static str {
        match self {
            Outcome::Allowed => "allowed",
            Outcome::Refused => "refused",
            Outcome::Failed => "failed",
        }
    }
}

#[cfg(test)]
#[path = "types.test.rs"]
mod tests;
