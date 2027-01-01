//! What a role gives, from the library as `library-application` hands it over: the catalog and the role's profiles are written as the
//! plain data that the pure crate `loadout` collects, leaves out and orders, and what it gives is put into words (fragments) or recorded
//! as items (every kind). Nothing here knows an engine.

use std::collections::BTreeMap;

use library::catalog::{item_tags, Catalog, Entry};
use library::distill::DistilledState;
use library::profile::ResolvedProfile;
use library::refs::ItemKind;
use library_application::Materials;
use loadout::{Ask, Besides, Item, Kind, Loadout, Piece};

/// The content id of some text: its hash, never the text.
fn id_of(parts: &[&str]) -> String {
    let mut bytes = Vec::new();
    for part in parts {
        bytes.extend_from_slice(part.as_bytes());
        bytes.push(0);
    }
    library::sha256::hex(&bytes)
}

/// The id of a command: its body and its description.
pub(crate) fn command_id(body: &str, description: &str) -> String {
    id_of(&[body, description])
}

/// The id of a skill: its files, each by its path and the hash of its bytes, in the order of the paths.
pub(crate) fn skill_id(files: &[(&str, &[u8])]) -> String {
    let mut lines: Vec<String> = files
        .iter()
        .map(|(path, bytes)| format!("{path}:{}", library::sha256::hex(bytes)))
        .collect();
    lines.sort();
    id_of(&[&lines.join("\n")])
}

/// The id of a hook of a bundle: its moment and name, what it runs, and the tool it is narrowed to.
pub(crate) fn hook_id(
    event: &str,
    name: &str,
    command: &str,
    args: &[String],
    prompt: &str,
    tool: &str,
) -> String {
    id_of(&[event, name, command, &args.join("\u{1}"), prompt, tool])
}

/// The id of a hook that a profile brings by itself: it has no name of its own.
pub(crate) fn profile_hook_id(
    event: &str,
    command: &str,
    args: &[String],
    prompt: &str,
    tool: &str,
) -> String {
    id_of(&[event, command, &args.join("\u{1}"), prompt, tool])
}

fn bundle_of(catalog: &Catalog, entry: &Entry) -> loadout::Bundle {
    let fragments = entry
        .bundle
        .fragments
        .iter()
        .map(|(name, fragment)| Piece {
            name: name.clone(),
            id: id_of(&[&fragment.body.content]),
            tags: item_tags(&entry.bundle.tags, &fragment.body.tags),
            distilled: (!fragment.body.distilled.is_empty() && !fragment.body.no_distill).then(
                || loadout::DistilledForm {
                    fresh: fragment.body.distilled_state() == DistilledState::Fresh,
                },
            ),
        })
        .collect();
    let named = |names: Vec<(String, String)>| -> Vec<Piece> {
        names
            .into_iter()
            .map(|(name, id)| Piece {
                name,
                id,
                ..Piece::default()
            })
            .collect()
    };
    let commands = entry
        .bundle
        .commands
        .iter()
        .map(|(name, c)| (name.clone(), command_id(&c.body.content, &c.description)))
        .collect();
    let skills = entry
        .bundle
        .skills
        .iter()
        .map(|(name, skill)| {
            let files: Vec<(&str, &[u8])> = skill
                .files
                .iter()
                .map(|f| (f.path.as_str(), f.bytes.as_slice()))
                .collect();
            (name.clone(), skill_id(&files))
        })
        .collect();
    // A server's id is of what runs and where: the names of its variables and headers, never their values.
    let servers = entry
        .bundle
        .mcp
        .iter()
        .map(|(name, s)| {
            let env: Vec<&str> = s.env.keys().map(String::as_str).collect();
            let headers: Vec<&str> = s.headers.keys().map(String::as_str).collect();
            let args = s.args.join("\u{1}");
            (
                name.clone(),
                id_of(&[
                    &s.command,
                    &args,
                    &s.url,
                    &env.join(","),
                    &headers.join(","),
                ]),
            )
        })
        .collect();
    let hooks = entry
        .bundle
        .hooks
        .iter()
        .map(|h| {
            (
                format!("{}/{}", h.event, h.name),
                hook_id(&h.event, &h.name, &h.command, &h.args, &h.prompt, &h.tool),
            )
        })
        .collect();
    loadout::Bundle {
        reference: catalog.source_of(entry),
        source: match (
            catalog.origin(&entry.name),
            catalog.companion_of(&entry.name),
        ) {
            (Some(origin), _) => origin.reference.clone(),
            (None, Some(companion)) => format!("companion {companion}"),
            (None, None) => "project".to_owned(),
        },
        fragments,
        commands: named(commands),
        skills: named(skills),
        servers: named(servers),
        hooks: named(hooks),
    }
}

/// The bundle a reference names, in the catalog's own spelling; as written where there is none.
fn bundle_ref(catalog: &Catalog, reference: &str) -> String {
    catalog
        .lookup(reference)
        .map_or_else(|_| reference.to_owned(), |entry| catalog.source_of(entry))
}

/// An item that a profile names singly: `bundle#kind/name`, or a bare name.
fn ask_of(catalog: &Catalog, written: &str) -> Ask {
    // A version pin (`@commit`) selects nothing here: it is the library's to resolve. It stands in the bundle's part, before the
    // selector (`bundle@commit#fragments/name`): only it is dropped, never the selector that follows.
    let unpinned;
    let written = match written.split_once('#') {
        Some((bundle, selector)) => {
            unpinned = format!("{}#{selector}", bundle.split('@').next().unwrap_or(bundle));
            unpinned.as_str()
        }
        None => written.split('@').next().unwrap_or(written),
    };
    match catalog.lookup_item(written) {
        Ok((entry, _, item)) => Ask::of(&catalog.source_of(entry), &item),
        Err(_) => match written.split_once('#') {
            Some((bundle, selector)) => Ask::of(
                &bundle_ref(catalog, bundle),
                selector.split_once('/').map_or(selector, |(_, name)| name),
            ),
            None => Ask::bare(written),
        },
    }
}

fn profile_of(
    catalog: &Catalog,
    resolved: &ResolvedProfile,
    missing_parents: &[String],
) -> loadout::Profile {
    let mut profile = loadout::Profile {
        name: resolved.name.clone(),
        missing_parents: missing_parents.to_vec(),
        tags: resolved.select_tags.clone(),
        ..loadout::Profile::default()
    };
    // `bundles` holds whole bundles, and item-scoped references that bring their item alone; `bundle_items` those too.
    for written in resolved.bundles.iter().chain(&resolved.bundle_items) {
        match library::refs::item_selector(written) {
            None => profile.bundles.push(bundle_ref(catalog, written)),
            Some(selector) => {
                let ask = ask_of(catalog, written);
                match library::refs::parse_selector(selector).map(|(kind, _)| kind) {
                    Ok(ItemKind::Fragment) => profile.fragments.push(ask),
                    Ok(ItemKind::Prompt) => profile.commands.push(ask),
                    Ok(ItemKind::Skill) => profile.skills.push(ask),
                    _ => {}
                }
            }
        }
    }
    profile
        .fragments
        .extend(resolved.fragments.iter().map(|f| ask_of(catalog, &f.name)));
    profile
        .commands
        .extend(resolved.commands.iter().map(|c| ask_of(catalog, c)));
    profile
        .skills
        .extend(resolved.skills.iter().map(|s| ask_of(catalog, s)));
    profile.leave_out_fragments = resolved
        .exclude_fragments
        .iter()
        .map(|e| ask_of(catalog, e))
        .collect();
    profile.leave_out_servers = resolved
        .exclude_mcp
        .iter()
        .map(|mask| match mask.split_once("#mcp/") {
            Some((bundle, name)) => Ask::of(&bundle_ref(catalog, bundle), name),
            None => Ask::bare(mask),
        })
        .collect();
    profile
}

/// What the person's own settings leave out of a role, as `loadout` takes it: the fragments and the servers that her entries
/// (`BUNDLE#fragments/NAME`, `BUNDLE#mcp/NAME`) name, in the spelling that the catalog gives the bundle. An entry of another shape, or of
/// a bundle that is not there, names nothing and is no error.
fn leaving(catalog: &Catalog, entries: &[String]) -> (Vec<Ask>, Vec<Ask>) {
    let (mut fragments, mut servers) = (Vec::new(), Vec::new());
    for entry in entries {
        let Some((bundle, item)) = entry.split_once('#') else {
            continue;
        };
        let bundle = bundle_ref(catalog, bundle);
        if let Some(name) = item.strip_prefix("fragments/") {
            fragments.push(Ask::of(&bundle, name));
        } else if let Some(name) = item.strip_prefix("mcp/") {
            servers.push(Ask::of(&bundle, name));
        }
    }
    (fragments, servers)
}

/// The library as `loadout` takes it: every bundle, and the role's profiles. The bundles of the registered companions are one more
/// source of bundles, `bin-companion-NAME`, which every profile reaches and any profile or the person's own entries leave out of as of any
/// bundle; a bundle of any other source whose name is kept for companions is given to nobody, and a profile that names it is told so.
/// `leave_out` is what the person's own settings leave out of this role.
pub(crate) fn input_of(
    materials: &Materials,
    leave_out: &[String],
) -> (loadout::Catalog, Vec<loadout::Profile>, Besides) {
    let catalog = &materials.catalog;
    let mut bundles = Vec::new();
    let mut reserved = Vec::new();
    for entry in catalog.entries() {
        match catalog.companion_of(&entry.name).is_none() && crate::companions::is_kept(&entry.name)
        {
            true => reserved.push(catalog.source_of(entry)),
            false => bundles.push(bundle_of(catalog, entry)),
        }
    }
    let registered: Vec<String> = catalog
        .companion_entries()
        .into_iter()
        .map(|(_, entry)| catalog.source_of(entry))
        .collect();
    let (leave_out_fragments, leave_out_servers) = leaving(catalog, leave_out);
    let besides = Besides {
        registered,
        leave_out_fragments,
        leave_out_servers,
    };
    let mut profiles = Vec::new();
    let mut own: Vec<loadout::Bundle> = Vec::new();
    for (i, resolved) in materials.profiles.iter().enumerate() {
        let missing = materials
            .missing_parents
            .get(i)
            .map_or(&[][..], Vec::as_slice);
        let mut profile = profile_of(catalog, resolved, missing);
        // The hooks that a profile itself brings are given with it, as a bundle of its own (`profile:<name>`).
        if let Some(bundle) = hooks_of_profile(resolved) {
            profile.bundles.push(bundle.reference.clone());
            own.push(bundle);
        }
        profiles.push(profile);
    }
    bundles.extend(own);
    (
        loadout::Catalog {
            bundles,
            prefer_distilled: materials.prefer_distilled,
            reserved,
        },
        profiles,
        besides,
    )
}

/// The name of the pseudo bundle that holds the hooks of the profile `name`.
pub(crate) fn profile_bundle(name: &str) -> String {
    format!("profile:{name}")
}

/// The hooks that a profile brings by itself, by moment and place within it (`pre_shell/1`), as a bundle that holds nothing else; none
/// where it brings none.
fn hooks_of_profile(resolved: &ResolvedProfile) -> Option<loadout::Bundle> {
    let hooks: Vec<Piece> = resolved
        .hooks
        .read()
        .unified
        .iter()
        .flat_map(|(event, hooks)| {
            hooks.iter().enumerate().map(move |(at, h)| Piece {
                name: format!("{event}/{}", at + 1),
                id: profile_hook_id(event, &h.command, &h.args, &h.prompt, &h.tool),
                ..Piece::default()
            })
        })
        .collect();
    (!hooks.is_empty()).then(|| loadout::Bundle {
        reference: profile_bundle(&resolved.name),
        source: "profile".to_owned(),
        hooks,
        ..loadout::Bundle::default()
    })
}

/// What the role's profiles give of `materials`: every kind of item, collected, left out and ordered; no text is put together.
pub(crate) fn loadout_of(materials: &Materials, leave_out: &[String]) -> Loadout {
    let (catalog, profiles, besides) = input_of(materials, leave_out);
    let mut loadout =
        loadout::collect_with(&catalog, &profiles, &besides, loadout::by_tag_single_bundle);
    // What the profiles deny is one item, whose id is of the names of the tools: the daemon records it with the others, so that the launch
    // can tell that it is the one that was judged.
    let denied = deny_tools_of(materials);
    if !denied.is_empty() {
        loadout.items.push(Item {
            kind: Kind::Denial,
            name: "deny_tools".to_owned(),
            bundle: String::new(),
            source: "profile".to_owned(),
            id: id_of(&denied.iter().map(String::as_str).collect::<Vec<_>>()),
            state: loadout::State::Given,
            reason: loadout::Reason::None,
        });
    }
    loadout
}

/// What a role gives: the loadout whole, and the fragments in blocks, in the order given.
pub(crate) struct Gives {
    pub loadout: Loadout,
    pub blocks: Vec<loadout::Block>,
}

/// What the role's profiles give of `materials`: collected, left out and ordered, every kind of item; its fragments put into words.
/// `kept` is what a running agent was given before (the names its blocks have).
pub(crate) fn gives(
    materials: &Materials,
    kept: &BTreeMap<String, String>,
    leave_out: &[String],
) -> Gives {
    gives_named(materials, leave_out, |_| kept.clone())
}

/// As [`gives`], the names that a running agent was given being found from the references of the fragments that the role gives now.
pub(crate) fn gives_named(
    materials: &Materials,
    leave_out: &[String],
    kept: impl FnOnce(&[String]) -> BTreeMap<String, String>,
) -> Gives {
    let loadout = loadout_of(materials, leave_out);
    let references: Vec<String> = loadout
        .given()
        .filter(|item| item.kind == Kind::Fragment)
        .map(Item::reference)
        .collect();
    let fragments = materials
        .render(&references)
        .into_iter()
        .map(|r| loadout::Fragment {
            reference: r.reference,
            text: r.text,
        })
        .collect();
    Gives {
        blocks: loadout::blocks(fragments, &kept(&references)),
        loadout,
    }
}

/// The tools that the role's profiles deny the agent, each once, in the order the profiles name them.
pub(crate) fn deny_tools_of(materials: &Materials) -> Vec<String> {
    let mut denied: Vec<String> = Vec::new();
    for tool in materials.profiles.iter().flat_map(|p| &p.deny_tools) {
        if !tool.is_empty() && !denied.contains(tool) {
            denied.push(tool.clone());
        }
    }
    denied
}

/// What the role's profiles say of their hooks that is not given, one thing to a line, as the start says it: an entry that cannot be
/// read at all, a key of an entry that nothing reads (the entry is given without it), and what stands under `ext` for the program
/// named `engine`, which this version of ctxloom-next does not give (the neutral hooks are the ones it gives).
pub(crate) fn profile_hook_notes(materials: &Materials, engine: &str) -> Vec<String> {
    let mut notes = Vec::new();
    for profile in &materials.profiles {
        let name = &profile.name;
        for unread in profile.hooks.unread() {
            notes.push(format!(
                "the profile {name} has a hook that cannot be read, so it is not given: {}: {}",
                unread.at, unread.detail
            ));
        }
        for (at, key) in profile.hooks.unread_keys() {
            notes.push(format!(
                "the profile {name} has a key that nothing reads in its hook {at}: {key}; the hook is given without it"
            ));
        }
        if let Some(events) = profile.hooks.ext.get(engine) {
            let given: Vec<String> = events
                .iter()
                .filter(|(_, hooks)| !hooks.is_empty())
                .map(|(event, hooks)| format!("{event} ({})", hooks.len()))
                .collect();
            if !given.is_empty() {
                notes.push(format!(
                    "the profile {name} has hooks for {engine} under ext: {}; they are not given, because this version of ctxloom-next gives only the neutral hooks",
                    given.join(", ")
                ));
            }
        }
    }
    notes
}
