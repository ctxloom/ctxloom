//! What Claude Code is given of the commands, skills, servers and hooks that a role brings (`Engine::carry`): the answer for each item,
//! worked out without writing anything. The writing is `prepare`'s, which puts what rides the launch into the worker's own home.

use engine_ports::{Brings, Carried, ItemKind, NotGiven, Reason};
use surface_ports::CTXLOOM_SERVER;

use crate::NAME;

/// What is given of `brings`, and each item that is not, with why. Every authored hook is placed by `hook_entries`, which names the ones
/// it cannot place.
pub(crate) fn carry(brings: &Brings) -> Carried {
    let mut gaps: Vec<NotGiven> = Vec::new();
    let mut gap = |kind: ItemKind, id: &str, reason: Reason, guard: bool| {
        gaps.push(NotGiven {
            engine: NAME.to_owned(),
            kind,
            id: id.to_owned(),
            reason,
            guard,
        });
    };
    for named in &brings.servers {
        let server = &named.item;
        if server.name == CTXLOOM_SERVER {
            gap(
                ItemKind::Server,
                &named.id,
                Reason::ReplacedByOwn {
                    name: CTXLOOM_SERVER.to_owned(),
                },
                false,
            );
        } else if server.command.is_empty() && server.url.is_empty() {
            gap(
                ItemKind::Server,
                &named.id,
                Reason::ServerWithoutCommandOrUrl,
                false,
            );
        }
    }
    let hooks: Vec<hook_entries::Hook> = brings
        .hooks
        .iter()
        .map(|named| hook_entries::Hook {
            name: named.id.clone(),
            moment: named.item.moment.clone(),
            tool: Some(named.item.hook.tool.clone()).filter(|t| !t.is_empty()),
            matcher: Some(named.item.hook.matcher.clone()).filter(|m| !m.is_empty()),
            on_failure: named.item.hook.on_failure,
        })
        .collect();
    for lost in hook_entries::place(hook_entries::Engine::ClaudeCode, &hooks).gaps {
        let reason = match lost.kind {
            hook_entries::GapKind::NoSuchMoment { moment } => Reason::NoSuchMoment { moment },
            hook_entries::GapKind::NoSuchTool { tool } => Reason::NoSuchTool { tool },
        };
        gap(
            ItemKind::Hook,
            &brings.hooks[lost.hook].id,
            reason,
            lost.can_forbid,
        );
    }
    Carried::except(brings, gaps)
}

/// `--setting-sources user`: Claude reads the person's own settings, hooks, servers, skills, plugins and instruction files and leaves the
/// project's own out (tried with the real program: no server, hook, skill, command or permission of the project, and the person's own
/// server, hook, skill, command and plugins all there). `--strict-mcp-config` is not used: it would drop the servers of her plugins too.
pub(crate) fn project_switch() -> engine_ports::ProjectSwitch {
    engine_ports::ProjectSwitch {
        args: vec!["--setting-sources".to_owned(), "user".to_owned()],
        leaves_out: vec![
            ".mcp.json".to_owned(),
            ".claude/settings.json".to_owned(),
            ".claude/settings.local.json".to_owned(),
            ".claude/".to_owned(),
        ],
        // Claude Code keeps whole checkouts of the project, for the agents that it starts in them, here.
        holds_checkouts: vec![".claude/worktrees/".to_owned()],
    }
}

#[cfg(test)]
#[path = "carry.test.rs"]
mod tests;
