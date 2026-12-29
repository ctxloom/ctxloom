//! What a role brings besides its fragments (commands, skills, servers and hooks), as the plain lists that the program's adapter answers
//! for (`Engine::carry`): made from the library's files by whoever starts the agent, never sent over the bus or written into an event. The
//! daemon makes them to judge the start (which item is given, which is not, and why); the runner makes them again to launch.
//!
//! A server's entry and a hook's command can hold a secret: nothing here prints one, and the lists' `Debug` names items and shows no value.

use engine_ports::{AuthoredHook, Brings, Carried, Engine, ItemKind, Named, Reason as Gap};
use library::catalog::{Catalog, Entry};
use library_application::Materials;
use loadout::{Item, Kind, Loadout, Reason, State};
use surface_ports::{Command, Hook, McpServer, Skill, SkillFile};

/// The kind of an item as the program's adapter names it; none for what is not a command, a skill, a server or a hook.
fn kind_of(kind: Kind) -> Option<ItemKind> {
    match kind {
        Kind::Command => Some(ItemKind::Command),
        Kind::Skill => Some(ItemKind::Skill),
        Kind::Server => Some(ItemKind::Server),
        Kind::Hook => Some(ItemKind::Hook),
        _ => None,
    }
}

/// The items of `loadout` that act on the machine: servers and hooks. In a project that is not trusted they are held back, and named.
/// A companion's are not: registering a companion is the person's own consent.
pub(crate) fn hold_back(loadout: &mut Loadout) {
    for item in &mut loadout.items {
        let acts = matches!(item.kind, Kind::Server | Kind::Hook);
        if acts && item.state == State::Given && !item.source.starts_with("companion ") {
            item.state = State::HeldBack;
        }
    }
}

/// The bundle that an item's bundle reference names.
fn entry_of<'a>(catalog: &'a Catalog, item: &Item) -> Option<&'a Entry> {
    catalog.lookup(&item.bundle).ok()
}

/// A command is named `<owner>/<name>`: the owner is the companion's own name for a companion's bundle, else the bundle's.
fn command_of(catalog: &Catalog, entry: &Entry, name: &str) -> Option<Command> {
    let command = entry.bundle.commands.get(name)?;
    let owner = catalog.companion_of(&entry.name).unwrap_or(&entry.name);
    Some(Command {
        name: format!("{owner}/{name}"),
        description: command.description.clone(),
        body: command.body.content.clone(),
    })
}

/// A skill package as its files say it: the name and the description are those of its `SKILL.md`'s front matter, the name its own where
/// that says none.
fn skill_of(entry: &Entry, name: &str) -> Option<Skill> {
    let skill = entry.bundle.skills.get(name)?;
    let (declared, description) = skill
        .files
        .iter()
        .find(|f| f.path == "SKILL.md")
        .and_then(|f| std::str::from_utf8(&f.bytes).ok())
        .map(library::frontmatter::skill_declared)
        .unwrap_or_default();
    Some(Skill {
        name: if declared.is_empty() {
            name.to_owned()
        } else {
            declared
        },
        description,
        files: skill
            .files
            .iter()
            .map(|f| SkillFile {
                path: f.path.clone(),
                bytes: f.bytes.clone(),
                executable: f.executable,
            })
            .collect(),
    })
}

/// A server as its file says it. One that the running session serves itself has nothing to register.
fn server_of(entry: &Entry, name: &str) -> Option<McpServer> {
    let server = entry.bundle.mcp.get(name)?;
    server.served_by.is_empty().then(|| McpServer {
        name: name.to_owned(),
        command: server.command.clone(),
        args: server.args.clone(),
        env: server.env.clone(),
        url: server.url.clone(),
        headers: server.headers.clone(),
    })
}

/// A hook of a bundle, named `<moment>/<name>`. Whether its failure forbids is the author's to say, and a bundle has no key for it yet:
/// it is left unset, which is allow.
fn hook_of(entry: &Entry, name: &str) -> Option<AuthoredHook> {
    let hook = entry
        .bundle
        .hooks
        .iter()
        .find(|h| format!("{}/{}", h.event, h.name) == name)?;
    Some(AuthoredHook {
        moment: hook.event.clone(),
        hook: Hook {
            kind: hook.kind.clone(),
            command: hook.command.clone(),
            args: hook.args.clone(),
            prompt: hook.prompt.clone(),
            timeout: hook.timeout,
            is_async: hook.is_async,
            tool: hook.tool.clone(),
            matcher: String::new(),
            on_failure: None,
        },
    })
}

/// The lists for the items of `loadout` that are given, in the order they are given. An item that the library no longer has (the files
/// changed since the loadout was made) is left out of the lists, and so not given.
pub(crate) fn brings_of(materials: &Materials, loadout: &Loadout) -> Brings {
    let catalog = &materials.catalog;
    let mut brings = Brings::default();
    for item in loadout.given() {
        let Some(entry) = entry_of(catalog, item) else {
            continue;
        };
        let id = item.reference();
        match item.kind {
            Kind::Command => {
                if let Some(command) = command_of(catalog, entry, &item.name) {
                    brings.commands.push(Named::new(&id, command));
                }
            }
            Kind::Skill => {
                if let Some(skill) = skill_of(entry, &item.name) {
                    brings.skills.push(Named::new(&id, skill));
                }
            }
            Kind::Server => {
                if let Some(server) = server_of(entry, &item.name) {
                    brings.servers.push(Named::new(&id, server));
                }
            }
            Kind::Hook => {
                if let Some(hook) = hook_of(entry, &item.name) {
                    brings.hooks.push(Named::new(&id, hook));
                }
            }
            _ => {}
        }
    }
    brings
}

/// Marks the items that `carried` says the program is not given: not carried, with the reason.
fn mark_gaps(loadout: &mut Loadout, carried: &Carried) {
    for gap in carried.not_given() {
        let Some(item) = loadout
            .items
            .iter_mut()
            .find(|i| kind_of(i.kind) == Some(gap.kind) && i.reference() == gap.id)
        else {
            continue;
        };
        item.state = State::NotCarried;
        item.reason = match &gap.reason {
            Gap::NoSuchMoment { moment } => Reason::NoSuchMoment {
                moment: moment.clone(),
            },
            Gap::NoSuchTool { tool } => Reason::NoSuchTool { tool: tool.clone() },
            Gap::ServerWithoutCommandOrUrl => Reason::ServerWithoutCommandOrUrl,
            Gap::ReplacedByOwn { name } => Reason::ReplacedByOwn { name: name.clone() },
        };
    }
}

/// What `program` is given of what the role brings: servers and hooks held back unless `trusted`, the lists made, the program asked
/// (`carry`), and each item that is not given marked with the reason. The answer holds what rides the launch.
pub(crate) fn carried(
    program: &dyn Engine,
    materials: &Materials,
    loadout: &mut Loadout,
    trusted: bool,
) -> Carried {
    if !trusted {
        hold_back(loadout);
    }
    let carried = program.carry(&brings_of(materials, loadout));
    mark_gaps(loadout, &carried);
    carried
}

#[cfg(test)]
#[path = "brings.test.rs"]
mod tests;
