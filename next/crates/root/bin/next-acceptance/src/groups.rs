//! The groups of the plan (section 6) against the scenarios of today's text: which scenarios belong to the first slice's goals, G0
//! to G5, which are left out of it, and which are the workers'. The plan was written against older texts: a scenario it does not
//! name is placed where its rule is, and said so in `PLACED_BY_US`.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    G0,
    G1,
    G2,
    G3,
    G4,
    G5,
    /// Out of this slice, as the plan's table of what is left out says.
    Out,
    /// Upgrades and damaged records (RUN-PLACE-005, WORKER-STORE, a stop on a full disk, an old agent that cannot be ended).
    Upgrades,
    /// workers.feature: the worktrees of children and the prompts rule, built apart from the runs.
    Workers,
    /// library.feature and settings.feature: what guidance a worker is given, and what a project may do before it is trusted.
    Library,
    /// isolation.feature: the image that an agent's program runs in, and the wall that is tried from inside a box.
    Containers,
}

impl Group {
    pub const ALL: [Group; 11] = [
        Group::G0,
        Group::G1,
        Group::G2,
        Group::G3,
        Group::G4,
        Group::G5,
        Group::Out,
        Group::Upgrades,
        Group::Workers,
        Group::Library,
        Group::Containers,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::G0 => "G0 tonight",
            Group::G1 => "G1 first use",
            Group::G2 => "G2 order, stop, daemon away",
            Group::G3 => "G3 crash",
            Group::G4 => "G4 asks and the person's list",
            Group::G5 => "G5 limits, bus",
            Group::Out => "out of the slice",
            Group::Upgrades => "upgrades, damaged records, a full disk",
            Group::Workers => "workers.feature",
            Group::Library => "library.feature, settings.feature",
            Group::Containers => "isolation.feature",
        }
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.title())
    }
}

/// Scenarios whose rule the plan names but which today's text has beyond the plan's list, with the group we put them in:
/// `RUN-PLACE-004: An orchestrator stops its own child` (new since the plan, the owner's answer to its question 8) and
/// `WORKER-BUSY: What the refusal names stops the worker...` (the plan lists only the first of the two).
pub const PLACED_BY_US: [(&str, &str, Group); 2] = [
    (
        "RUN-PLACE-004",
        "An orchestrator stops its own child",
        Group::G1,
    ),
    (
        "WORKER-BUSY",
        "What the refusal names stops the worker",
        Group::G2,
    ),
];

/// The group of a scenario: its rule's tag, and the start of its name where the rule is split between groups.
pub fn group_of(rule: &str, scenario: &str) -> Group {
    let by = |name: &str| scenario.starts_with(name);
    match rule {
        "DAEMON-BACK" => Group::G0,
        "RUN-PLACE-004" => match () {
            () if by("The calls that an agent can make") => Group::G0,
            () if by("What an agent holds to report with") => Group::G4,
            _ => Group::G1,
        },
        "RUN-LIFE-006" => Group::G1,
        "RUN-LIFE-001" => match () {
            () if by("What an agent was to be launched with") => Group::G1,
            _ => Group::G3,
        },
        "RUN-FEED-001" => match () {
            () if by("The same words sent twice") => Group::G1,
            _ => Group::G3,
        },
        "RUN-LIFE-002" => match () {
            () if by("The end of a run says how") => Group::G1,
            () if by("When a stop and an exit cross") => Group::G2,
            _ => Group::G3,
        },
        "RUN-STOP-001" => match () {
            () if by("A stop of a run that has ended") => Group::G1,
            () if by("A stop ends the agent") => Group::G2,
            () if by("A stop that cannot be recorded") => Group::Upgrades,
            _ => Group::Out,
        },
        "RUN-LIFE-004" | "RUN-ASK-007" | "SET-TIMES" | "WORKER-ONE-OFF" | "RUN-LIMIT-002"
        | "RUN-ASK-005" => Group::G1,
        "RUN-FEED-010" | "RUN-FEED-005" | "RUN-FEED-002" | "DAEMON-STOP" | "WORKER-ROLE"
        | "WORKER-BUSY" => Group::G2,
        "RUN-FEED-004" => match () {
            () if by("An interrupt does not pass the clear") => Group::Out,
            _ => Group::G2,
        },
        "RUN-PLACE-001" => Group::G2,
        "DAEMON-RESUME" => match () {
            () if by("A daemon that has nothing to do") => Group::G2,
            _ => Group::G3,
        },
        "RUN-LIFE-005" => match () {
            () if by("An old agent that ctxloom cannot end") => Group::Upgrades,
            _ => Group::G3,
        },
        "WORKER-LOST" | "WORKER-STOP" => Group::G3,
        "RUN-PLACE-005" | "WORKER-STORE" => Group::Upgrades,
        "RUN-ASK-001" | "RUN-ASK-002" | "RUN-ASK-006" | "RUN-FEED-003" => Group::G4,
        "RUN-LIMIT-001" | "RUN-LIMIT-004" | "DAEMON-BUS" => Group::G5,
        rule if rule.starts_with("LIB-") || rule == "SET-TRUST-001" => Group::Library,
        "ISO-WALL-003" | "ISO-IMAGE-001" => Group::Containers,
        "WORKER-TREE-001"
        | "WORKER-TREE-002"
        | "WORKER-TREE-003"
        | "WORKER-CHILD-TOLD"
        | "WORKER-CLOSE-CHILDREN"
        | "ISO-PROMPTS" => Group::Workers,
        _ => Group::Out,
    }
}

#[cfg(test)]
#[path = "groups.test.rs"]
mod tests;
