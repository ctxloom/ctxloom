//! Hooks in, one engine's entries out, and the gaps by name.
//!
//! Pure: no file, no clock, no process, and no dependency at all, so that nothing of ctxloom can be named here (the architecture
//! check holds `core/wire` crates to the workspace's own wire crates, and a test holds this one to none). A caller hands over
//! hooks as plain values in one list, in the order it wants, and the engine; it gets back one entry for each hook that the engine can
//! carry, in the order handed over, and a gap for each that it cannot, each with the hook's name and why.
//!
//! **Any number of hooks for one moment are all given**: none replaces another, and the entries stay in the order handed over. An
//! engine that runs hooks side by side (Claude Code does) runs them side by side, so no order of running is promised.
//! **Authors' hooks are placed, not translated**: the entry says where the engine reads the hook, never what the hook reads or answers.
//! `on_failure` is a field the caller fills; this crate works nothing out from it except what the engine writes.

/// An engine this crate writes entries for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Engine {
    ClaudeCode,
}

/// What a hook does when it fails (is missing, crashes, runs out of time). Not set is `Allow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnFailure {
    Allow,
    Deny,
}

/// A moment at which a hook runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    SessionStart,
    SessionEnd,
    TurnStart,
    TurnEnd,
    BeforeTool,
    BeforeShell,
    AfterTool,
    AfterFileEdit,
    /// Before the person is asked to allow something.
    Ask,
}

impl Moment {
    /// Every moment.
    pub const ALL: [Moment; 9] = [
        Moment::SessionStart,
        Moment::SessionEnd,
        Moment::TurnStart,
        Moment::TurnEnd,
        Moment::BeforeTool,
        Moment::BeforeShell,
        Moment::AfterTool,
        Moment::AfterFileEdit,
        Moment::Ask,
    ];

    /// The moment's name as bundles and callers spell it.
    pub fn name(self) -> &'static str {
        match self {
            Moment::SessionStart => "session_start",
            Moment::SessionEnd => "session_end",
            Moment::TurnStart => "turn_start",
            Moment::TurnEnd => "turn_end",
            Moment::BeforeTool => "pre_tool",
            Moment::BeforeShell => "pre_shell",
            Moment::AfterTool => "post_tool",
            Moment::AfterFileEdit => "post_file_edit",
            Moment::Ask => "permission_ask",
        }
    }

    /// The moment a name spells.
    pub fn parse(name: &str) -> Option<Moment> {
        Moment::ALL.into_iter().find(|m| m.name() == name)
    }

    /// Whether a hook at this moment can forbid something: before a tool, before a shell command, at an ask. By place alone; what the
    /// hook's program will answer is not known here.
    pub fn can_forbid(self) -> bool {
        matches!(self, Moment::BeforeTool | Moment::BeforeShell | Moment::Ask)
    }
}

/// One hook, as far as placing it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    /// The hook's name, for the gap that names it.
    pub name: String,
    /// The moment's name (`pre_tool`, ...). One that is not a [`Moment`] is a gap.
    pub moment: String,
    /// The class of tool the hook is narrowed to (`shell`, `file_edit`, `skill`); none: every tool.
    pub tool: Option<String>,
    /// The engine's own matcher, which wins over a class.
    pub matcher: Option<String>,
    /// Filled by the caller; not set is allow.
    pub on_failure: Option<OnFailure>,
}

/// Where an engine reads a hook, and how it is told to treat its failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The hook's place in the list handed over.
    pub hook: usize,
    /// The engine's own event.
    pub event: &'static str,
    /// The matcher of the group the entry stands in; none: the event's own group.
    pub matcher: Option<String>,
    /// The engine is told that a failure of the hook is a no (Claude Code: `onFailure: "block"`).
    pub block_on_failure: bool,
}

/// Why a hook is not carried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GapKind {
    /// The engine has no such moment, or there is no such moment.
    NoSuchMoment { moment: String },
    /// The engine has no tool of that class to narrow the hook to.
    NoSuchTool { tool: String },
}

/// A hook that the engine cannot carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub hook: usize,
    pub name: String,
    pub kind: GapKind,
    /// The hook's place is one where a hook can forbid something ([`Moment::can_forbid`]): losing it loses a "no".
    pub can_forbid: bool,
}

/// What [`place`] answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    pub entries: Vec<Entry>,
    pub gaps: Vec<Gap>,
}

/// Where an engine reads the hooks of a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub event: &'static str,
    /// The matcher of the moment itself (before a shell command: the shell tools).
    pub matcher: Option<&'static str>,
    /// Whether the event has a matcher at all (a turn's end has no tool).
    pub takes_matcher: bool,
}

const CLAUDE_SHELL: &str = "Bash|PowerShell";
const CLAUDE_FILE_EDIT: &str = "Edit|Write|MultiEdit|NotebookEdit";
const CLAUDE_SKILL: &str = "Skill";

/// The engine's route for `moment`.
pub fn route(engine: Engine, moment: Moment) -> Route {
    let Engine::ClaudeCode = engine;
    let (event, matcher, takes_matcher) = match moment {
        Moment::BeforeTool => ("PreToolUse", None, true),
        Moment::AfterTool => ("PostToolUse", None, true),
        Moment::SessionStart => ("SessionStart", None, true),
        Moment::SessionEnd => ("SessionEnd", None, true),
        Moment::TurnEnd => ("Stop", None, false),
        Moment::TurnStart => ("UserPromptSubmit", None, false),
        Moment::BeforeShell => ("PreToolUse", Some(CLAUDE_SHELL), true),
        Moment::AfterFileEdit => ("PostToolUse", Some(CLAUDE_FILE_EDIT), true),
        Moment::Ask => ("PermissionRequest", None, true),
    };
    Route {
        event,
        matcher,
        takes_matcher,
    }
}

/// The engine's matcher for a class of tool; none: it has no tool of that class.
pub fn tool_matcher(engine: Engine, class: &str) -> Option<&'static str> {
    let Engine::ClaudeCode = engine;
    match class {
        "shell" => Some(CLAUDE_SHELL),
        "file_edit" => Some(CLAUDE_FILE_EDIT),
        "skill" => Some(CLAUDE_SKILL),
        _ => None,
    }
}

/// `hooks` placed for `engine`: an entry for each that it can carry, a gap for each that it cannot, both in the order handed over.
pub fn place(engine: Engine, hooks: &[Hook]) -> Placed {
    let mut placed = Placed::default();
    for (index, hook) in hooks.iter().enumerate() {
        let gap = |kind: GapKind, can_forbid: bool| Gap {
            hook: index,
            name: hook.name.clone(),
            kind,
            can_forbid,
        };
        let Some(moment) = Moment::parse(&hook.moment) else {
            placed.gaps.push(gap(
                GapKind::NoSuchMoment {
                    moment: hook.moment.clone(),
                },
                false,
            ));
            continue;
        };
        let route = route(engine, moment);
        let matcher = match (&hook.matcher, &hook.tool) {
            (Some(matcher), _) => Some(matcher.clone()),
            (None, Some(class)) => match tool_matcher(engine, class) {
                Some(matcher) => Some(matcher.to_owned()),
                None => {
                    placed.gaps.push(gap(
                        GapKind::NoSuchTool {
                            tool: class.clone(),
                        },
                        moment.can_forbid(),
                    ));
                    continue;
                }
            },
            (None, None) => route.matcher.map(str::to_owned),
        };
        placed.entries.push(Entry {
            hook: index,
            event: route.event,
            matcher: matcher.filter(|_| route.takes_matcher),
            block_on_failure: hook.on_failure == Some(OnFailure::Deny),
        });
    }
    placed
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
