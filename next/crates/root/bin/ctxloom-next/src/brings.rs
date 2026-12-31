//! What a role brings besides its fragments (commands, skills, servers and hooks), as the plain lists that the program's adapter answers
//! for (`Engine::carry`): made from the library's files by whoever starts the agent, never sent over the bus or written into an event. The
//! daemon makes them to judge the start (which item is given, which is not, and why); the runner makes them again to launch.
//!
//! A server's entry and a hook's command can hold a secret: nothing here prints one, and the lists' `Debug` names items and shows no value.

use engine_ports::{AuthoredHook, Brings, Carried, Engine, ItemKind, Named, Reason as Gap};
use library::catalog::{Catalog, Entry};
use library_application::{Library, Materials};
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

/// The items of `loadout` that can act on the machine, or make the agent act: servers, hooks, commands and skills (a skill's head can
/// carry hooks and tools, and a command or a skill can hold a line that is run as a shell command). In a project that is not trusted
/// they are held back, and named: only guidance text is given without the yes. A companion's are not: registering a companion is the
/// person's own consent.
pub(crate) fn hold_back(loadout: &mut Loadout) {
    for item in &mut loadout.items {
        let acts = matches!(
            item.kind,
            Kind::Server | Kind::Hook | Kind::Command | Kind::Skill
        );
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
/// that says none. The one function that the launch and a start's pieces both use.
pub(crate) fn skill_from_files(name: &str, files: Vec<SkillFile>) -> Skill {
    let (declared, description) = files
        .iter()
        .find(|f| f.path == "SKILL.md")
        .and_then(|f| std::str::from_utf8(&f.bytes).ok())
        .map(library::frontmatter::skill_declared)
        .unwrap_or_default();
    Skill {
        name: if declared.is_empty() {
            name.to_owned()
        } else {
            declared
        },
        description,
        files,
    }
}

fn skill_of(entry: &Entry, name: &str) -> Option<Skill> {
    let skill = entry.bundle.skills.get(name)?;
    Some(skill_from_files(
        name,
        skill
            .files
            .iter()
            .map(|f| SkillFile {
                path: f.path.clone(),
                bytes: f.bytes.clone(),
                executable: f.executable,
            })
            .collect(),
    ))
}

/// A server as its file says it. One that the running session serves itself has nothing to register. With `secrets` (the runner that
/// launches), the values that its secrets file holds are put where its entry has their references; without, the references stay.
fn server_of(entry: &Entry, name: &str, secrets: Option<&Library>) -> Option<McpServer> {
    let server = entry.bundle.mcp.get(name)?;
    let overlay = secrets
        .and_then(|library| library.server_secrets(&entry.name, name).ok().flatten())
        .unwrap_or_default();
    let valued = |map: &std::collections::BTreeMap<String, String>, kind: &str| {
        map.iter()
            .map(|(key, value)| {
                // The reference names `<map>.<name>`; what stands for it is the file's value, if the file has it.
                let value = match secrets {
                    Some(_) => library::mcp_secrets::resolve_value(value, &overlay),
                    None => value.clone(),
                };
                let _ = kind;
                (key.clone(), value)
            })
            .collect()
    };
    server.served_by.is_empty().then(|| McpServer {
        name: name.to_owned(),
        command: server.command.clone(),
        args: server.args.clone(),
        env: valued(&server.env, "env"),
        url: server.url.clone(),
        headers: valued(&server.headers, "headers"),
    })
}

/// The names (`env.TOKEN`) that a server's entry takes from its secrets file, in the order they stand.
fn references_of(server: &library::model::McpServer) -> Vec<String> {
    let names = |map: &std::collections::BTreeMap<String, String>| -> Vec<String> {
        map.values()
            .filter_map(|value| {
                value
                    .strip_prefix(library::mcp_secrets::REFERENCE)
                    .and_then(|rest| rest.strip_suffix('}'))
                    .map(str::to_owned)
            })
            .collect()
    };
    [names(&server.env), names(&server.headers)].concat()
}

/// A server whose entry names a secret that its secrets file does not hold cannot work: it is not given, and says which name is missing.
/// Only names are read here, never a value that leaves this function.
pub(crate) fn mark_missing_secrets(
    library: &Library,
    materials: &Materials,
    loadout: &mut Loadout,
) {
    for item in &mut loadout.items {
        if item.kind != Kind::Server || item.state != State::Given {
            continue;
        }
        let Some(entry) = entry_of(&materials.catalog, item) else {
            continue;
        };
        let Some(server) = entry.bundle.mcp.get(&item.name) else {
            continue;
        };
        let held = library
            .server_secrets(&entry.name, &item.name)
            .ok()
            .flatten()
            .unwrap_or_default();
        if let Some(name) = references_of(server)
            .into_iter()
            .find(|name| !held.contains_key(name))
        {
            item.state = State::Missing;
            item.reason = Reason::SecretMissing { name };
        }
    }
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

/// A hook that a profile brings by itself (`profile:<name>`, `<moment>/<place>`), as the profile's file says it.
fn profile_hook_of(materials: &Materials, item: &Item) -> Option<AuthoredHook> {
    let profile = item.bundle.strip_prefix("profile:")?;
    let (moment, at) = item.name.split_once('/')?;
    let resolved = materials.profiles.iter().find(|p| p.name == profile)?;
    let hooks = resolved.hooks.read().unified;
    let hook = hooks
        .get(moment)?
        .get(at.parse::<usize>().ok()?.checked_sub(1)?)?;
    Some(AuthoredHook {
        moment: moment.to_owned(),
        hook: surface_hook(hook),
    })
}

/// A hook of a profile as the program is handed it: the one function that the launch and an import's yes both use.
pub(crate) fn surface_hook(hook: &library::model::Hook) -> Hook {
    Hook {
        kind: hook.kind.clone(),
        command: hook.command.clone(),
        args: hook.args.clone(),
        prompt: hook.prompt.clone(),
        timeout: hook.timeout,
        is_async: hook.is_async,
        tool: hook.tool.clone(),
        matcher: String::new(),
        on_failure: None,
    }
}

/// The lists for the items of `loadout` that are given, in the order they are given. An item that the library no longer has (the files
/// changed since the loadout was made) is left out of the lists, and so not given.
pub(crate) fn brings_of(
    materials: &Materials,
    loadout: &Loadout,
    secrets: Option<&Library>,
) -> Brings {
    let catalog = &materials.catalog;
    let mut brings = Brings {
        deny_tools: crate::gives::deny_tools_of(materials),
        ..Brings::default()
    };
    for item in loadout.given() {
        let id = item.reference();
        // A hook that a profile brings by itself stands in no bundle.
        if item.kind == Kind::Hook {
            if let Some(hook) = profile_hook_of(materials, item) {
                brings.hooks.push(Named::new(&id, hook));
                continue;
            }
        }
        let Some(entry) = entry_of(catalog, item) else {
            continue;
        };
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
                if let Some(server) = server_of(entry, &item.name, secrets) {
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

/// What the given commands, skills and hooks of `loadout` are, whole: for each, the content that its id was made of, as a start carries
/// it. An item that the library no longer has is left out, and so not given.
pub(crate) fn wholes_of(
    materials: &Materials,
    loadout: &Loadout,
) -> Vec<worker_ports::outside::Whole> {
    use crate::start_pieces::{command_whole, hook_whole, skill_whole};
    let catalog = &materials.catalog;
    let mut wholes = Vec::new();
    for item in loadout.given() {
        if item.kind == Kind::Hook {
            if let Some(hook) = profile_hook_of(materials, item) {
                wholes.push(hook_whole(&item.name, true, &hook));
                continue;
            }
        }
        let Some(entry) = entry_of(catalog, item) else {
            continue;
        };
        let whole = match item.kind {
            Kind::Command => {
                command_of(catalog, entry, &item.name).map(|c| command_whole(&item.name, &c))
            }
            Kind::Skill => skill_of(entry, &item.name).map(|s| skill_whole(&item.name, &s)),
            Kind::Hook => hook_of(entry, &item.name).map(|h| hook_whole(&item.name, false, &h)),
            _ => None,
        };
        wholes.extend(whole);
    }
    wholes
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
/// (`carry`), and each item that is not given marked with the reason. The answer holds what rides the launch. `launching` is the runner
/// that starts the agent: only there the values of a server's secrets file are put into its entry (never in the daemon, which only
/// asks whether the file holds the names).
pub(crate) fn carried(
    program: &dyn Engine,
    library: &Library,
    materials: &Materials,
    loadout: &mut Loadout,
    trusted: bool,
    launching: bool,
) -> Carried {
    if !trusted {
        hold_back(loadout);
    }
    mark_missing_secrets(library, materials, loadout);
    let carried = program.carry(&brings_of(materials, loadout, launching.then_some(library)));
    mark_gaps(loadout, &carried);
    carried
}

#[cfg(test)]
#[path = "brings.test.rs"]
mod tests;
