//! The axes' vocabulary: the words a binding, a command and a record say, and
//! the order in which runtimes contain.

use crate::Unknown;

/// The workspace axis.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Workspace {
    /// The live project directory.
    None,
    /// A git worktree on the agent's own branch.
    Worktree,
}

/// Who owns the container runtime's daemon.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ownership {
    Rootless,
    Rootful,
}

/// The runtime axis.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Runtime {
    Host,
    Container(Ownership),
}

impl Workspace {
    /// Every word that names a workspace.
    pub const WORDS: [&'static str; 2] = ["none", "worktree"];

    /// The workspace a word names.
    pub fn of(word: &str) -> Result<Workspace, Unknown> {
        match word {
            "none" => Ok(Workspace::None),
            "worktree" => Ok(Workspace::Worktree),
            other => Err(Unknown::Workspace {
                value: other.to_string(),
            }),
        }
    }

    /// The word that names it; [`Workspace::of`] reads it back.
    pub fn word(self) -> &'static str {
        match self {
            Workspace::None => "none",
            Workspace::Worktree => "worktree",
        }
    }
}

impl Runtime {
    /// The word of the host runtime.
    pub const HOST_WORD: &'static str = "host";

    /// The words of the container runtimes.
    pub const CONTAINER_WORDS: [&'static str; 2] = ["container-rootless", "container-rootful"];

    /// Every word that names a runtime.
    pub const WORDS: [&'static str; 3] = [
        Self::HOST_WORD,
        Self::CONTAINER_WORDS[0],
        Self::CONTAINER_WORDS[1],
    ];

    /// The runtime a word names.
    pub fn of(word: &str) -> Result<Runtime, Unknown> {
        match word {
            "host" => Ok(Runtime::Host),
            "container-rootless" => Ok(Runtime::Container(Ownership::Rootless)),
            "container-rootful" => Ok(Runtime::Container(Ownership::Rootful)),
            other => Err(Unknown::Runtime {
                value: other.to_string(),
            }),
        }
    }

    /// The word that names it; [`Runtime::of`] reads it back.
    pub fn word(self) -> &'static str {
        match self {
            Runtime::Host => "host",
            Runtime::Container(Ownership::Rootless) => "container-rootless",
            Runtime::Container(Ownership::Rootful) => "container-rootful",
        }
    }

    /// How contained the runtime is: host < container-rootful <
    /// container-rootless. Only the order means anything, not the numbers.
    /// The workspace axis has no rank.
    pub fn rank(self) -> u8 {
        match self {
            Runtime::Host => 0,
            Runtime::Container(Ownership::Rootful) => 1,
            Runtime::Container(Ownership::Rootless) => 2,
        }
    }
}

/// Whether a child on `child` is at least as contained as its owner on
/// `owner`: a run never launches a less contained child.
pub fn no_less_contained(child: Runtime, owner: Runtime) -> bool {
    child.rank() >= owner.rank()
}
