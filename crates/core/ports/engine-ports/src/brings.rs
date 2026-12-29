//! What a program is given for a run of the commands, skills, servers and hooks that a role brings, as plain lists, and the answer for
//! each item: given, or not given and why.
//!
//! The lists are plain: this crate does not know how a role's items are collected, left out or ordered, and takes them in the order
//! it is handed them. The caller names each item (`id`), and the answer repeats the name, so what a person is told and what the run
//! records can say it. [`Engine::carry`](crate::Engine::carry) answers without writing anything, so a listing can ask too; what is
//! given is then written by the engine's `prepare` into the worker's own home and the launch's arguments, never the project's files.
//!
//! A **guard** is a hook that can forbid something ([`hook_entries::Moment::can_forbid`]) and that the program cannot carry: losing it
//! loses a "no". [`judge_guards`] says whether the start goes on.

use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

use crate::LaunchSurfaces;

/// A kind of item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Command,
    Skill,
    Server,
    Hook,
}

impl ItemKind {
    pub fn name(self) -> &'static str {
        match self {
            ItemKind::Command => "command",
            ItemKind::Skill => "skill",
            ItemKind::Server => "server",
            ItemKind::Hook => "hook",
        }
    }
}

/// An item and the name the caller knows it by.
#[derive(Clone, PartialEq, Eq)]
pub struct Named<T> {
    pub id: String,
    pub item: T,
}

impl<T> Named<T> {
    pub fn new(id: &str, item: T) -> Named<T> {
        Named {
            id: id.to_owned(),
            item,
        }
    }
}

/// An author's hook: the moment's name (`pre_tool`, ...) and the hook, whose `on_failure` the caller has filled.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthoredHook {
    pub moment: String,
    pub hook: surface_ports::Hook,
}

/// What a role brings, as plain lists in the order the caller wants them kept. A server's `env` and `headers` can hold a secret: the
/// `Debug` of every list names its items and shows no value.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Brings {
    pub commands: Vec<Named<surface_ports::Command>>,
    pub skills: Vec<Named<surface_ports::Skill>>,
    pub servers: Vec<Named<surface_ports::McpServer>>,
    pub hooks: Vec<Named<AuthoredHook>>,
    /// The tools that the role's profiles deny the agent, each once, in the order the profiles name them. Not an item (it is neither
    /// given nor left out one by one): the program carries them into its own settings (`Engine::carries_deny_tools`), or does not.
    pub deny_tools: Vec<String>,
}

impl fmt::Debug for Brings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids = |ids: Vec<&str>| ids.join(",");
        f.debug_struct("Brings")
            .field(
                "commands",
                &ids(self.commands.iter().map(|n| n.id.as_str()).collect()),
            )
            .field(
                "skills",
                &ids(self.skills.iter().map(|n| n.id.as_str()).collect()),
            )
            .field(
                "servers",
                &ids(self.servers.iter().map(|n| n.id.as_str()).collect()),
            )
            .field(
                "hooks",
                &ids(self.hooks.iter().map(|n| n.id.as_str()).collect()),
            )
            .finish()
    }
}

impl Brings {
    /// The surfaces of the items of `self` that `given` lets through (by kind and id), in the order handed over; the hooks of one moment
    /// stay in that order, side by side, and none replaces another.
    pub fn surfaces_of(&self, given: impl Fn(ItemKind, &str) -> bool) -> LaunchSurfaces {
        let mut inputs = surface_ports::Inputs {
            commands: self
                .commands
                .iter()
                .filter(|n| given(ItemKind::Command, &n.id))
                .map(|n| n.item.clone())
                .collect(),
            skills: self
                .skills
                .iter()
                .filter(|n| given(ItemKind::Skill, &n.id))
                .map(|n| n.item.clone())
                .collect(),
            mcp: self
                .servers
                .iter()
                .filter(|n| given(ItemKind::Server, &n.id))
                .map(|n| n.item.clone())
                .collect(),
            deny_tools: self.deny_tools.clone(),
            ..surface_ports::Inputs::default()
        };
        for named in self.hooks.iter().filter(|n| given(ItemKind::Hook, &n.id)) {
            inputs
                .hooks
                .entry(named.item.moment.clone())
                .or_default()
                .push(named.item.hook.clone());
        }
        LaunchSurfaces(inputs)
    }
}

/// Why an item is not given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The program has no such moment for a hook.
    NoSuchMoment { moment: String },
    /// The program has no tool of that class to narrow a hook to.
    NoSuchTool { tool: String },
    /// A server with neither a command to start nor a URL to reach.
    ServerWithoutCommandOrUrl,
    /// A server named like the program's own (ctxloom's), which that one replaces.
    ReplacedByOwn { name: String },
}

/// An item that the program is not given, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotGiven {
    /// The program, by its engine's name.
    pub engine: String,
    pub kind: ItemKind,
    pub id: String,
    pub reason: Reason,
    /// The item is a hook whose place can forbid something: a guard.
    pub guard: bool,
}

impl fmt::Display for NotGiven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for NotGiven {
    fn code(&self) -> &str {
        match self.reason {
            Reason::NoSuchMoment { .. } => run_ports_code!("not-given-no-such-moment"),
            Reason::NoSuchTool { .. } => run_ports_code!("not-given-no-such-tool"),
            Reason::ServerWithoutCommandOrUrl => run_ports_code!("not-given-server-empty"),
            Reason::ReplacedByOwn { .. } => run_ports_code!("not-given-replaced-by-own"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        let mut args = vec![
            ("engine", self.engine.as_str().into()),
            ("kind", self.kind.name().into()),
            ("item", self.id.as_str().into()),
        ];
        match &self.reason {
            Reason::NoSuchMoment { moment } => args.push(("moment", moment.as_str().into())),
            Reason::NoSuchTool { tool } => args.push(("tool", tool.as_str().into())),
            Reason::ServerWithoutCommandOrUrl => {}
            Reason::ReplacedByOwn { name } => args.push(("name", name.as_str().into())),
        }
        args
    }
}

/// The answer for one item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Given,
    NotGiven(NotGiven),
}

/// One item's answer, by kind and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub kind: ItemKind,
    pub id: String,
    pub verdict: Verdict,
}

/// What [`Engine::carry`](crate::Engine::carry) answers: what rides the launch, and the answer for each item, in the order of the lists
/// (commands, skills, servers, hooks).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    pub surfaces: LaunchSurfaces,
    pub answers: Vec<Answer>,
}

impl Carried {
    /// Everything that `brings` holds, given: what an engine that has no gap says.
    pub fn all(brings: &Brings) -> Carried {
        Carried::except(brings, Vec::new())
    }

    /// Everything that `brings` holds but `gaps`, given, and each of `gaps` not given.
    pub fn except(brings: &Brings, gaps: Vec<NotGiven>) -> Carried {
        let lost = |kind: ItemKind, id: &str| gaps.iter().any(|g| g.kind == kind && g.id == id);
        let surfaces = brings.surfaces_of(|kind, id| !lost(kind, id));
        let mut answers = Vec::new();
        let mut say = |kind: ItemKind, id: &str| {
            let verdict = match gaps.iter().find(|g| g.kind == kind && g.id == id) {
                Some(gap) => Verdict::NotGiven(gap.clone()),
                None => Verdict::Given,
            };
            answers.push(Answer {
                kind,
                id: id.to_owned(),
                verdict,
            });
        };
        brings
            .commands
            .iter()
            .for_each(|n| say(ItemKind::Command, &n.id));
        brings
            .skills
            .iter()
            .for_each(|n| say(ItemKind::Skill, &n.id));
        brings
            .servers
            .iter()
            .for_each(|n| say(ItemKind::Server, &n.id));
        brings.hooks.iter().for_each(|n| say(ItemKind::Hook, &n.id));
        Carried { surfaces, answers }
    }

    /// The items not given.
    pub fn not_given(&self) -> Vec<&NotGiven> {
        self.answers
            .iter()
            .filter_map(|a| match &a.verdict {
                Verdict::NotGiven(n) => Some(n),
                Verdict::Given => None,
            })
            .collect()
    }
}

/// A guard that the program does not carry, and the start's word about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardLost {
    pub engine: String,
    pub hook: String,
    /// The setting of the person's own that allows it for a role.
    pub setting: String,
    pub role: String,
}

impl fmt::Display for GuardLost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for GuardLost {
    fn code(&self) -> &str {
        run_ports_code!("guard-not-carried")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("engine", self.engine.as_str().into()),
            ("hook", self.hook.as_str().into()),
            ("setting", self.setting.as_str().into()),
            ("role", self.role.as_str().into()),
        ]
    }
}

/// The start's decision about the guards that the program cannot carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardVerdict {
    /// No guard is lost.
    Clear,
    /// The start is refused, naming each hook, the program and the setting.
    Refuse(Vec<GuardLost>),
    /// The person's own settings allow it for this role: the start goes on, and says that each is not given.
    Allowed(Vec<GuardLost>),
}

/// Whether a start with these answers goes on. `allowed_for` is the roles that the person's own settings allow it for, `setting` the
/// setting's name. It judges only hooks that would be LOST at the start; a hook's failure at run time is not a no here.
pub fn judge_guards(
    role: &str,
    answers: &[Answer],
    allowed_for: &[String],
    setting: &str,
) -> GuardVerdict {
    let lost: Vec<GuardLost> = answers
        .iter()
        .filter_map(|a| match &a.verdict {
            Verdict::NotGiven(n) if n.guard => Some(GuardLost {
                engine: n.engine.clone(),
                hook: a.id.clone(),
                setting: setting.to_owned(),
                role: role.to_owned(),
            }),
            _ => None,
        })
        .collect();
    match (lost.is_empty(), allowed_for.iter().any(|r| r == role)) {
        (true, _) => GuardVerdict::Clear,
        (false, true) => GuardVerdict::Allowed(lost),
        (false, false) => GuardVerdict::Refuse(lost),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let not_given = |reason| {
        Box::new(NotGiven {
            engine: "claude-code".to_owned(),
            kind: ItemKind::Hook,
            id: "tidy/no-push".to_owned(),
            reason,
            guard: false,
        }) as Box<dyn Diagnostic>
    };
    vec![
        not_given(Reason::NoSuchMoment {
            moment: "tea_time".to_owned(),
        }),
        not_given(Reason::NoSuchTool {
            tool: "web".to_owned(),
        }),
        not_given(Reason::ServerWithoutCommandOrUrl),
        not_given(Reason::ReplacedByOwn {
            name: "ctxloom".to_owned(),
        }),
        Box::new(GuardLost {
            engine: "claude-code".to_owned(),
            hook: "tidy/no-push".to_owned(),
            setting: "guards.allow-lost-for".to_owned(),
            role: "developer".to_owned(),
        }),
    ]
}

#[cfg(test)]
#[path = "brings.test.rs"]
mod tests;
