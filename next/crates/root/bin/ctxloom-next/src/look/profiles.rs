//! `profile list`, `profile show NAME` and `program list`.

use std::collections::BTreeMap;

use content_fs::ContentFs;
use serde_json::{json, Value};
use worker_cli::plain;

use super::index::{dirs_of, Index};
use super::{faults_of, flags, table_or_json, unreadable, Ctx, Looked, ProgramCommand};
use crate::error::{boxed, Failure, NextError};

/// The text of a thing that the library says, harmless for a terminal.
fn text(value: &str) -> Value {
    json!(plain::line(value))
}

fn texts(values: &[String]) -> Value {
    Value::Array(values.iter().map(|v| text(v)).collect())
}

/// `profile list`: each profile, with the bundle that ships it and the file it is written in.
pub fn list(ctx: &Ctx<'_>) -> Result<Looked, Failure> {
    let opened = ctx.open()?;
    let file = opened.app.join("config.yaml").display().to_string();
    let outcome = opened.library.profile_list(&flags());
    let faults = faults_of(&opened.library, &outcome.notices);
    let list = outcome
        .result
        .map_err(|e| unreadable(&opened.library, &e, &file))?;
    let mut cells = Vec::new();
    let mut json = Vec::new();
    for row in &list.rows {
        let reference = format!("{}#profiles/{}", row.bundle, row.display_name);
        cells.push(vec![
            plain::line(&row.name),
            plain::line(&row.bundle),
            if row.path.is_empty() {
                "-".to_owned()
            } else {
                plain::line(&row.path)
            },
            plain::line(&row.description),
        ]);
        json.push(json!({
            "name": text(&row.name),
            "bundle": text(&row.bundle),
            "reference": text(&reference),
            "file": (!row.path.is_empty()).then(|| text(&row.path)),
            "description": text(&row.description),
        }));
    }
    Ok(Looked {
        out: table_or_json(
            ctx,
            &["NAME", "BUNDLE", "FILE", "DESCRIPTION"],
            &cells,
            json,
            "no profiles",
        )
        .into_bytes(),
        faults,
    })
}

/// `profile show NAME`: the profile as it is written, and as it works out (the items it gives, and what they are worth in tokens).
pub fn show(ctx: &Ctx<'_>, name: &str) -> Result<Looked, Failure> {
    let opened = ctx.open()?;
    let file = opened.app.join("config.yaml").display().to_string();
    let library = &opened.library;
    let listed = library.profile_list(&flags());
    let mut faults = faults_of(library, &listed.notices);
    let known: Vec<String> = listed
        .result
        .map_err(|e| unreadable(library, &e, &file))?
        .rows
        .into_iter()
        .map(|r| r.name)
        .collect();
    let shown = library.profile_show(&flags(), name);
    faults.extend(faults_of(library, &shown.notices));
    let shown = shown.result.map_err(|_| {
        boxed(NextError::NoSuchProfile {
            name: plain::line(name),
            profiles: plain::line(&known.join(", ")),
        })
    })?;
    let list_row = library
        .profile_list(&flags())
        .result
        .ok()
        .and_then(|l| l.rows.into_iter().find(|r| r.name == shown.name));
    let (bundle, display) = list_row
        .as_ref()
        .map_or((String::new(), shown.name.clone()), |r| {
            (r.bundle.clone(), r.display_name.clone())
        });
    // As it works out: the library as a role that names this profile alone would be given it.
    let materials = library.materials_of_profiles(&flags(), std::slice::from_ref(&shown.name));
    faults.extend(faults_of(library, &materials.notices));
    let (items, tokens) = match materials.result {
        Ok(materials) => {
            let content = ContentFs::new(
                std::sync::Arc::clone(opened.libraries.fs_arc()),
                &opened.app,
            );
            let dirs = dirs_of(&content);
            let index = Index::of(&materials, &dirs, opened.libraries.fs());
            let gives = crate::gives::gives(&materials, &BTreeMap::new(), &[]);
            let items: Vec<Value> = gives
                .loadout
                .items
                .iter()
                .map(|item| index.of_item(item).json())
                .collect();
            (items, index.tokens(&gives.blocks))
        }
        Err(e) => {
            faults.push(format!(
                "{file}: the profile {name} does not work out: {}",
                library.say(&e)
            ));
            (Vec::new(), 0)
        }
    };
    let mut takes: Vec<String> = shown.bundles.clone();
    takes.extend(shown.fragments.iter().map(|f| f.name.clone()));
    takes.extend(shown.select_tags.iter().map(|t| format!("tag:{t}")));
    let leaves_out: Vec<String> = shown
        .exclude_fragments
        .iter()
        .chain(&shown.exclude_mcp)
        .cloned()
        .collect();
    let variables: serde_json::Map<String, Value> = shown
        .variables
        .iter()
        .map(|(k, v)| (plain::line(k), text(v)))
        .collect();
    let value = json!({
        "name": text(&shown.name),
        "bundle": text(&bundle),
        "reference": text(&format!("{bundle}#profiles/{display}")),
        "file": (!shown.path.is_empty()).then(|| text(&shown.path)),
        "description": text(&shown.description),
        "parents": texts(&shown.parents),
        "takes": texts(&takes),
        "tags": texts(&shown.tags),
        "leaves_out": texts(&leaves_out),
        "variables": Value::Object(variables),
        "items": items,
        "tokens": tokens,
    });
    let out = match ctx.json {
        true => worker_cli::pretty(&value),
        false => text_of(&value),
    };
    Ok(Looked {
        out: out.into_bytes(),
        faults,
    })
}

/// A show for a person: each field on a line of its own, the items below as a table.
pub(crate) fn text_of(value: &Value) -> String {
    let mut out = String::new();
    let Some(object) = value.as_object() else {
        return out;
    };
    // The fields in the order a person reads them; the items, which are a table, last.
    const FIRST: [&str; 18] = [
        "name",
        "from",
        "bundle",
        "reference",
        "file",
        "description",
        "program",
        "model",
        "effort",
        "place",
        "profiles",
        "parents",
        "takes",
        "tags",
        "leaves_out",
        "variables",
        "refused",
        "prompts_off",
    ];
    let mut keys: Vec<&String> = object.keys().collect();
    keys.sort_by_key(|k| {
        FIRST
            .iter()
            .position(|first| first == k)
            .unwrap_or(match k.as_str() {
                "items" => usize::MAX,
                _ => FIRST.len(),
            })
    });
    for key in keys {
        let field = &object[key];
        match (key.as_str(), field) {
            ("items", Value::Array(items)) => {
                out.push_str(&format!("items ({}):\n", items.len()));
                let cells: Vec<Vec<String>> = items.iter().map(item_cells).collect();
                if !cells.is_empty() {
                    for line in
                        worker_cli::table(&["KIND", "NAME", "BUNDLE", "STATE", "WHY"], &cells)
                            .lines()
                    {
                        out.push_str(&format!("  {line}\n"));
                    }
                }
            }
            (_, Value::Null) => out.push_str(&format!("{key}: -\n")),
            (_, Value::Array(list)) => {
                let words: Vec<String> = list.iter().map(plain_word).collect();
                let said = if words.is_empty() {
                    "-".to_owned()
                } else {
                    words.join(", ")
                };
                out.push_str(&format!("{key}: {said}\n"));
            }
            (_, Value::Object(map)) => {
                let words: Vec<String> = map
                    .iter()
                    .map(|(k, v)| format!("{k}={}", plain_word(v)))
                    .collect();
                out.push_str(&format!("{key}: {}\n", words.join(", ")));
            }
            (_, other) => out.push_str(&format!("{key}: {}\n", plain_word(other))),
        }
    }
    out
}

fn plain_word(value: &Value) -> String {
    match value {
        Value::String(s) => plain::line(s),
        other => other.to_string(),
    }
}

/// An item of the one shape as the cells of the table of a role or a profile.
pub(crate) fn item_cells(item: &Value) -> Vec<String> {
    let word = |key: &str| match &item[key] {
        Value::String(s) => plain::line(s),
        _ => "-".to_owned(),
    };
    vec![
        word("kind"),
        word("name"),
        word("bundle"),
        word("state"),
        word("why"),
    ]
}

/// The programs that a role can name here, and whether each is found on this machine.
pub fn programs(ctx: &Ctx<'_>, command: ProgramCommand) -> Result<Looked, Failure> {
    let ProgramCommand::List = command;
    let found = ctx.env.var("PATH").is_some_and(|path| {
        std::env::split_paths(path)
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| dir.join(crate::library::program()))
            .any(|candidate| {
                ctx.fs
                    .metadata(&candidate)
                    .is_ok_and(|m| m.kind == file_system::Kind::File && m.executable)
            })
    });
    let cells = vec![vec![
        crate::library::program().to_owned(),
        if found { "found" } else { "not found" }.to_owned(),
    ]];
    let json = vec![json!({ "name": crate::library::program(), "found": found })];
    Ok(Looked::said(table_or_json(
        ctx,
        &["NAME", "ON THIS MACHINE"],
        &cells,
        json,
        "no programs",
    )))
}
