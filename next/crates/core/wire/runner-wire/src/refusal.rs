//! What the daemon says no to: a stable name and arguments on the wire, a typed value here, a code and words for the person.

use std::collections::BTreeMap;
use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

use crate::wire;

/// A refusal of the daemon, which the asker passes on in its own words. The wire holds the [`name`](Refusal::name) and the
/// arguments, never a sentence; a name that this version does not know is [`Refusal::Unknown`], kept whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The two sides speak another version. The daemon did not serve the request.
    ProtocolUnequal { runner: u32, daemon: u32 },
    /// No worker has this name.
    NoSuchWorker { worker: String },
    /// The worker is not a child of the one that asks: only an orchestrator's own children may be stopped or closed.
    NotYourChild { worker: String },
    /// No role of this name is in the data directory.
    NoSuchRole { role: String },
    /// The role says container, and none can be had in this slice.
    NoContainer { role: String },
    /// The role has the program's own prompts off, and the setting that allows that on the host is off.
    PromptsOff { role: String },
    /// The worker that asks is not known as an orchestrator.
    NoOrchestrator { worker: String },
    /// The worker's worktree could not be made, and its role does not say "same folder".
    NoWorktree { worker: String },
    /// The worker was closed: nothing is sent to it, and nothing of it starts.
    WorkerClosed { worker: String },
    /// The worker has children that are not closed, and was not asked to close them too: `children` are their names.
    HasOpenChildren {
        worker: String,
        children: Vec<String>,
    },
    /// A text that cannot arrive: `what` is the message, task, guidance or the messages that wait together; the sizes are bytes.
    TooLarge { what: String, size: u64, limit: u64 },
    /// The sender used this id before, for other words: the same id with the same words is the same message, with others it is refused.
    IdUsed { id: String },
    /// The daemon could not do it now (its store, its bus): the same request, repeated later, may.
    Unavailable { why: String },
    /// A refusal by a newer daemon.
    Unknown {
        name: String,
        args: BTreeMap<String, String>,
    },
}

/// What to do about a refusal, as a message of its own, so that a tool's answer can say both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    TryLater,
    OwnChildrenOnly,
    NameAnotherWorker,
    NameAnotherRole,
    SameVersion,
    NothingToDo,
    PutInAFile,
    NewId,
    CloseWithChildren,
}

fn arg<'a>(args: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    args.get(key).map_or("", String::as_str)
}

impl Refusal {
    /// The name on the wire. Stable: a name is never reused for another refusal.
    pub fn name(&self) -> &str {
        match self {
            Self::ProtocolUnequal { .. } => "protocol_unequal",
            Self::NoSuchWorker { .. } => "no_such_worker",
            Self::NotYourChild { .. } => "not_your_child",
            Self::NoSuchRole { .. } => "no_such_role",
            Self::NoContainer { .. } => "no_container",
            Self::PromptsOff { .. } => "prompts_off",
            Self::NoOrchestrator { .. } => "no_orchestrator",
            Self::NoWorktree { .. } => "no_worktree",
            Self::WorkerClosed { .. } => "worker_closed",
            Self::HasOpenChildren { .. } => "has_open_children",
            Self::Unavailable { .. } => "unavailable",
            Self::TooLarge { .. } => "too_large",
            Self::IdUsed { .. } => "id_used",
            Self::Unknown { name, .. } => name,
        }
    }

    /// What the asker should do: the answer to "what now?" that a tool's refusal carries.
    pub fn advice(&self) -> Advice {
        match self {
            Self::ProtocolUnequal { .. } => Advice::SameVersion,
            Self::NotYourChild { .. } => Advice::OwnChildrenOnly,
            Self::NoSuchWorker { .. } | Self::NoOrchestrator { .. } | Self::WorkerClosed { .. } => {
                Advice::NameAnotherWorker
            }
            Self::NoSuchRole { .. }
            | Self::NoContainer { .. }
            | Self::PromptsOff { .. }
            | Self::NoWorktree { .. } => Advice::NameAnotherRole,
            Self::Unavailable { .. } => Advice::TryLater,
            Self::TooLarge { .. } => Advice::PutInAFile,
            Self::IdUsed { .. } => Advice::NewId,
            Self::HasOpenChildren { .. } => Advice::CloseWithChildren,
            Self::Unknown { .. } => Advice::NothingToDo,
        }
    }

    /// Whether the same request, repeated later, can be answered otherwise.
    pub fn may_pass(&self) -> bool {
        matches!(self, Self::Unavailable { .. })
    }

    /// The wire form.
    pub fn to_wire(&self) -> wire::Refusal {
        let args: BTreeMap<String, String> = match self {
            Self::ProtocolUnequal { runner, daemon } => BTreeMap::from([
                ("runner".to_owned(), runner.to_string()),
                ("daemon".to_owned(), daemon.to_string()),
            ]),
            Self::NoSuchWorker { worker }
            | Self::NotYourChild { worker }
            | Self::NoOrchestrator { worker }
            | Self::NoWorktree { worker }
            | Self::WorkerClosed { worker } => {
                BTreeMap::from([("worker".to_owned(), worker.clone())])
            }
            Self::NoSuchRole { role } | Self::NoContainer { role } | Self::PromptsOff { role } => {
                BTreeMap::from([("role".to_owned(), role.clone())])
            }
            Self::Unavailable { why } => BTreeMap::from([("why".to_owned(), why.clone())]),
            Self::TooLarge { what, size, limit } => BTreeMap::from([
                ("what".to_owned(), what.clone()),
                ("size".to_owned(), size.to_string()),
                ("limit".to_owned(), limit.to_string()),
            ]),
            Self::IdUsed { id } => BTreeMap::from([("id".to_owned(), id.clone())]),
            Self::HasOpenChildren { worker, children } => BTreeMap::from([
                ("worker".to_owned(), worker.clone()),
                ("children".to_owned(), children.join(", ")),
            ]),
            Self::Unknown { args, .. } => args.clone(),
        };
        wire::Refusal {
            name: self.name().to_owned(),
            args,
        }
    }

    /// From the wire form: a name of this version is its variant, any other is kept as it came.
    pub fn from_wire(wired: wire::Refusal) -> Self {
        let wire::Refusal { name, args } = wired;
        let worker = || arg(&args, "worker").to_owned();
        let role = || arg(&args, "role").to_owned();
        match name.as_str() {
            "protocol_unequal" => Self::ProtocolUnequal {
                runner: arg(&args, "runner").parse().unwrap_or(0),
                daemon: arg(&args, "daemon").parse().unwrap_or(0),
            },
            "no_such_worker" => Self::NoSuchWorker { worker: worker() },
            "not_your_child" => Self::NotYourChild { worker: worker() },
            "no_such_role" => Self::NoSuchRole { role: role() },
            "no_container" => Self::NoContainer { role: role() },
            "prompts_off" => Self::PromptsOff { role: role() },
            "no_orchestrator" => Self::NoOrchestrator { worker: worker() },
            "no_worktree" => Self::NoWorktree { worker: worker() },
            "worker_closed" => Self::WorkerClosed { worker: worker() },
            "unavailable" => Self::Unavailable {
                why: arg(&args, "why").to_owned(),
            },
            "too_large" => Self::TooLarge {
                what: arg(&args, "what").to_owned(),
                size: arg(&args, "size").parse().unwrap_or(0),
                limit: arg(&args, "limit").parse().unwrap_or(0),
            },
            "has_open_children" => Self::HasOpenChildren {
                worker: worker(),
                children: arg(&args, "children")
                    .split(", ")
                    .filter(|c| !c.is_empty())
                    .map(str::to_owned)
                    .collect(),
            },
            "id_used" => Self::IdUsed {
                id: arg(&args, "id").to_owned(),
            },
            _ => Self::Unknown { name, args },
        }
    }

    /// One value of each, for the catalog test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn samples() -> Vec<Refusal> {
        vec![
            Self::ProtocolUnequal {
                runner: 1,
                daemon: 2,
            },
            Self::NoSuchWorker {
                worker: "brave-otter".into(),
            },
            Self::NotYourChild {
                worker: "brave-otter".into(),
            },
            Self::NoSuchRole {
                role: "reviewer".into(),
            },
            Self::NoContainer {
                role: "reviewer".into(),
            },
            Self::PromptsOff {
                role: "reviewer".into(),
            },
            Self::NoOrchestrator {
                worker: "brave-otter".into(),
            },
            Self::NoWorktree {
                worker: "brave-otter".into(),
            },
            Self::WorkerClosed {
                worker: "brave-otter".into(),
            },
            Self::Unavailable {
                why: "the store is closed".into(),
            },
            Self::TooLarge {
                what: "message".into(),
                size: 600_000,
                limit: 524_288,
            },
            Self::IdUsed { id: "m1".into() },
            Self::HasOpenChildren {
                worker: "brave-otter".into(),
                children: vec!["brisk-copper-moth".into(), "quiet-silver-fern".into()],
            },
            Self::Unknown {
                name: "from_the_future".into(),
                args: BTreeMap::new(),
            },
        ]
    }
}

impl Diagnostic for Refusal {
    fn code(&self) -> &str {
        match self {
            Self::ProtocolUnequal { .. } => code!("refused-protocol-unequal"),
            Self::NoSuchWorker { .. } => code!("refused-no-such-worker"),
            Self::NotYourChild { .. } => code!("refused-not-your-child"),
            Self::NoSuchRole { .. } => code!("refused-no-such-role"),
            Self::NoContainer { .. } => code!("refused-no-container"),
            Self::PromptsOff { .. } => code!("refused-prompts-off"),
            Self::NoOrchestrator { .. } => code!("refused-no-orchestrator"),
            Self::NoWorktree { .. } => code!("refused-no-worktree"),
            Self::WorkerClosed { .. } => code!("refused-worker-closed"),
            Self::Unavailable { .. } => code!("refused-unavailable"),
            Self::TooLarge { .. } => code!("refused-too-large"),
            Self::IdUsed { .. } => code!("refused-id-used"),
            Self::HasOpenChildren { .. } => code!("refused-has-open-children"),
            Self::Unknown { .. } => code!("refused-unknown"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::ProtocolUnequal { runner, daemon } => vec![
                ("runner", Arg::Uint(u64::from(*runner))),
                ("daemon", Arg::Uint(u64::from(*daemon))),
            ],
            Self::NoSuchWorker { worker }
            | Self::NotYourChild { worker }
            | Self::NoOrchestrator { worker }
            | Self::NoWorktree { worker }
            | Self::WorkerClosed { worker } => vec![("worker", worker.as_str().into())],
            Self::NoSuchRole { role } | Self::NoContainer { role } | Self::PromptsOff { role } => {
                vec![("role", role.as_str().into())]
            }
            Self::Unavailable { why } => vec![("why", why.as_str().into())],
            Self::TooLarge { what, size, limit } => vec![
                ("what", what.as_str().into()),
                ("size", Arg::Uint(*size)),
                ("limit", Arg::Uint(*limit)),
            ],
            Self::IdUsed { id } => vec![("id", id.as_str().into())],
            Self::HasOpenChildren { worker, children } => vec![
                ("worker", worker.as_str().into()),
                ("children", children.join(", ").into()),
            ],
            Self::Unknown { name, .. } => vec![("name", name.as_str().into())],
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for Refusal {}

impl Diagnostic for Advice {
    fn code(&self) -> &str {
        match self {
            Self::TryLater => code!("advice-try-later"),
            Self::OwnChildrenOnly => code!("advice-own-children-only"),
            Self::NameAnotherWorker => code!("advice-name-another-worker"),
            Self::NameAnotherRole => code!("advice-name-another-role"),
            Self::SameVersion => code!("advice-same-version"),
            Self::NothingToDo => code!("advice-nothing-to-do"),
            Self::PutInAFile => code!("advice-put-in-a-file"),
            Self::NewId => code!("advice-new-id"),
            Self::CloseWithChildren => code!("advice-close-with-children"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        Vec::new()
    }
}

impl fmt::Display for Advice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Advice {
    /// One value of each, for the catalog test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn samples() -> Vec<Advice> {
        vec![
            Self::TryLater,
            Self::OwnChildrenOnly,
            Self::NameAnotherWorker,
            Self::NameAnotherRole,
            Self::SameVersion,
            Self::NothingToDo,
            Self::PutInAFile,
            Self::NewId,
            Self::CloseWithChildren,
        ]
    }
}
