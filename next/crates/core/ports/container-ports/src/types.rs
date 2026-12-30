//! The words of the ports.

use std::collections::BTreeMap;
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
    Closed(String),
    /// The runtime's default network: without the wall.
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
    /// With the options that take the runtime's own address away from the network. Without them it is a network that leads nowhere
    /// and still has the address, which a box can reach: the hole that the options close.
    pub walled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkFacts {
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
