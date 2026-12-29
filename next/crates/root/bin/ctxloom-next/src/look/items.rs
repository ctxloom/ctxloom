//! `fragment`, `command`, `skill` and `server`, each with `list`, `search` and `show`: the listing, the search and the show of
//! `library-application`, over the library of this folder, with each item given the one shape (`shape::Shown`).

use content_fs::ContentFs;
use library_application::{ItemKind as AppKind, SearchRequest};
use loadout::Kind;
use worker_cli::plain;

use super::index::{dirs_of, Index};
use super::shape::{Shown, HEADER};
use super::{faults_of, flags, table_or_json, unreadable, Ctx, ItemCommand, Looked, Opened};
use crate::error::{boxed, Failure, NextError};

/// The kinds of item that have these three commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Fragment,
    Command,
    Skill,
    Server,
}

impl Which {
    fn kind(self) -> Kind {
        match self {
            Which::Fragment => Kind::Fragment,
            Which::Command => Kind::Command,
            Which::Skill => Kind::Skill,
            Which::Server => Kind::Server,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Which::Fragment => "fragment",
            Which::Command => "command",
            Which::Skill => "skill",
            Which::Server => "server",
        }
    }
}

/// The library of this folder as its items are read: the materials and what the index makes of them.
struct Read {
    opened: Opened,
    materials: library_application::Materials,
    faults: Vec<String>,
}

fn read(ctx: &Ctx<'_>) -> Result<Read, Failure> {
    let opened = ctx.open()?;
    let file = opened.app.join("config.yaml").display().to_string();
    // No role named: the library alone, which is what a list is made of.
    let outcome = opened.library.materials(&flags(), "");
    let faults = faults_of(&opened.library, &outcome.notices);
    let materials = outcome
        .result
        .map_err(|e| unreadable(&opened.library, &e, &file))?;
    Ok(Read {
        opened,
        materials,
        faults,
    })
}

/// Every item of the kind, in the order the library lists them: fragments and commands by `item_list`, skills by `skill_list`, servers
/// by what each bundle shows.
fn all(
    read: &mut Read,
    which: Which,
    bundle: Option<&str>,
) -> Result<Vec<(String, String)>, Failure> {
    let library = &read.opened.library;
    let file = read.opened.app.join("config.yaml").display().to_string();
    let named = bundle.unwrap_or("");
    let mut found = Vec::new();
    match which {
        Which::Fragment | Which::Command => {
            let kind = match which {
                Which::Fragment => AppKind::Fragment,
                _ => AppKind::Command,
            };
            let outcome = library.item_list(&flags(), kind, named);
            read.faults.extend(faults_of(library, &outcome.notices));
            let list = outcome.result.map_err(|e| unreadable(library, &e, &file))?;
            found.extend(list.rows.into_iter().map(|row| (row.bundle, row.name)));
        }
        Which::Skill => {
            let outcome = library.skill_list(&flags(), named);
            read.faults.extend(faults_of(library, &outcome.notices));
            let list = outcome.result.map_err(|e| unreadable(library, &e, &file))?;
            for row in list.rows {
                let item = row
                    .name
                    .strip_prefix(&format!("{}/", row.source))
                    .unwrap_or(&row.name)
                    .to_owned();
                found.push((row.source, item));
            }
        }
        Which::Server => {
            let outcome = library.bundle_list(&flags());
            read.faults.extend(faults_of(library, &outcome.notices));
            let list = outcome.result.map_err(|e| unreadable(library, &e, &file))?;
            for row in list.rows.into_iter().filter(|r| r.mcp_count > 0) {
                if !named.is_empty() && row.name != named {
                    continue;
                }
                let shown = library.bundle_show(&flags(), &row.name);
                read.faults.extend(faults_of(library, &shown.notices));
                let shown = shown.result.map_err(|e| unreadable(library, &e, &file))?;
                found.extend(
                    shown
                        .mcp
                        .keys()
                        .map(|name| (row.name.clone(), name.clone())),
                );
            }
        }
    }
    Ok(found)
}

/// The items as the shape has them, from `(bundle name, item name)`.
fn shown_of(read: &Read, which: Which, items: &[(String, String)]) -> Vec<Shown> {
    let content = ContentFs::new(
        std::sync::Arc::clone(read.opened.libraries.fs_arc()),
        &read.opened.app,
    );
    let dirs = dirs_of(&content);
    let index = Index::of(&read.materials, &dirs, read.opened.libraries.fs());
    items
        .iter()
        .map(|(bundle, name)| {
            let reference = read
                .materials
                .catalog
                .lookup(bundle)
                .map_or_else(|_| bundle.clone(), |e| read.materials.catalog.source_of(e));
            index.shown(which.kind(), &reference, name, "")
        })
        .collect()
}

fn answer(ctx: &Ctx<'_>, read: Read, items: &[Shown], nothing: &str) -> Looked {
    let cells: Vec<Vec<String>> = items.iter().map(Shown::cells).collect();
    let json = items.iter().map(Shown::json).collect();
    Looked {
        out: table_or_json(ctx, &HEADER, &cells, json, nothing).into_bytes(),
        faults: read.faults,
    }
}

pub fn run(ctx: &Ctx<'_>, which: Which, command: ItemCommand) -> Result<Looked, Failure> {
    match command {
        ItemCommand::List { bundle } => list(ctx, which, bundle.as_deref()),
        ItemCommand::Search { query, tag } => {
            search(ctx, which, query.as_deref().unwrap_or(""), &tag)
        }
        ItemCommand::Show { reference } => show(ctx, which, &reference),
    }
}

fn list(ctx: &Ctx<'_>, which: Which, bundle: Option<&str>) -> Result<Looked, Failure> {
    let mut read = read(ctx)?;
    let names = all(&mut read, which, bundle)?;
    let items = shown_of(&read, which, &names);
    let nothing = format!("no {}s", which.word());
    Ok(answer(ctx, read, &items, &nothing))
}

fn search(ctx: &Ctx<'_>, which: Which, query: &str, tags: &[String]) -> Result<Looked, Failure> {
    if query.is_empty() && tags.is_empty() {
        return Err(boxed(NextError::SearchNothing));
    }
    let mut read = read(ctx)?;
    let names: Vec<(String, String)> = match which {
        // The library's own search knows no server that no profile of the default role brings: a server is looked for here, in the list.
        Which::Server => {
            let needle = query.to_lowercase();
            let names = all(&mut read, which, None)?;
            let items = shown_of(&read, which, &names);
            names
                .into_iter()
                .zip(items)
                .filter(|(_, shown)| {
                    tags.iter().all(|t| shown.tags.contains(t))
                        && (shown.name.to_lowercase().contains(&needle)
                            || shown
                                .runs
                                .as_deref()
                                .is_some_and(|r| r.to_lowercase().contains(&needle)))
                })
                .map(|(name, _)| name)
                .collect()
        }
        _ => {
            let library = &read.opened.library;
            let file = read.opened.app.join("config.yaml").display().to_string();
            let request = SearchRequest {
                query: query.to_owned(),
                tags: tags.to_vec(),
                kind: which.word().to_owned(),
                local: true,
                remote: false,
            };
            let outcome = library.search(&flags(), &request);
            let hits = outcome.result.map_err(|e| unreadable(library, &e, &file))?;
            let faults = faults_of(library, &outcome.notices);
            read.faults.extend(faults);
            hits.local
                .into_iter()
                .filter_map(|hit| hit.located.map(|at| (at.bundle, at.item)))
                .collect()
        }
    };
    let items = shown_of(&read, which, &names);
    let nothing = format!("nothing found: no {} matches", which.word());
    Ok(answer(ctx, read, &items, &nothing))
}

/// The item that `ask` names among `items`: its reference, as the library spells it or as the person wrote it short, or its name where
/// that names one.
fn pick<'a>(which: Which, ask: &str, items: &'a [Shown]) -> Result<&'a Shown, Failure> {
    let by_reference: Vec<&Shown> = items
        .iter()
        .filter(|i| i.reference == ask || short_reference(i) == ask)
        .collect();
    let candidates = match by_reference.is_empty() {
        false => by_reference,
        true => items.iter().filter(|i| i.name == ask).collect(),
    };
    match candidates.as_slice() {
        [one] => Ok(one),
        [] => Err(boxed(NextError::NoSuchItem {
            kind: which.word().to_owned(),
            ask: plain::line(ask),
        })),
        many => Err(boxed(NextError::ItemAmbiguous {
            kind: which.word().to_owned(),
            ask: plain::line(ask),
            found: plain::line(
                &many
                    .iter()
                    .map(|i| i.reference.clone())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        })),
    }
}

/// `house#fragments/plum`: the bundle by the name a listing shows, without the library's own prefix.
fn short_reference(item: &Shown) -> String {
    let (bundle, rest) = item
        .reference
        .split_once('#')
        .unwrap_or((&item.reference, ""));
    let bundle = bundle.strip_prefix("ctxloom+local:").unwrap_or(bundle);
    format!("{bundle}#{rest}")
}

fn show(ctx: &Ctx<'_>, which: Which, ask: &str) -> Result<Looked, Failure> {
    let mut read = read(ctx)?;
    let names = all(&mut read, which, None)?;
    let items = shown_of(&read, which, &names);
    let item = pick(which, ask, &items)?;
    if ctx.json {
        let mut out = worker_cli::pretty(&item.json());
        out.shrink_to_fit();
        return Ok(Looked {
            out: out.into_bytes(),
            faults: read.faults,
        });
    }
    // The file as it is, byte for byte; to a terminal, with what could steer it made harmless.
    let bytes = match &item.file {
        Some(file) => read
            .opened
            .libraries
            .fs()
            .read(std::path::Path::new(file))
            .map_err(|e| {
                boxed(NextError::ProjectUnreadable {
                    why: plain::line(&format!("{file}: {e}")),
                })
            })?,
        None => {
            return Err(boxed(NextError::ItemHasNoFile {
                kind: which.word().to_owned(),
                name: plain::line(&item.name),
            }))
        }
    };
    Ok(Looked {
        out: for_output(bytes, ctx.terminal),
        faults: read.faults,
    })
}

/// A file as it is shown: byte for byte where nothing reads it as a terminal would (a pipe, a file); to a terminal, with every sign that
/// could steer it (an escape, a bell, a control character but the newline and the tab) made a space.
pub(crate) fn for_output(bytes: Vec<u8>, terminal: bool) -> Vec<u8> {
    match terminal {
        true => plain::block(&String::from_utf8_lossy(&bytes)).into_bytes(),
        false => bytes,
    }
}

#[cfg(test)]
#[path = "items.test.rs"]
mod tests;
