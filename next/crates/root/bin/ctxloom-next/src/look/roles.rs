//! `role list` and `role show NAME`: the roles of this folder as a start would take them. `role show` calls the very function that a start
//! calls (`Config::admit`, which for a role of the library is `Libraries::admit`), so that what it lists is what a run then records, for the
//! same role and folder, trusted or not; a role that a start would refuse is shown all the same, with why it is refused, from the same
//! function asked to put the refusal about the prompts and the broken profiles aside.

use std::path::PathBuf;

use content_fs::ContentFs;
use daemon_app::ports::{Admitted, Config};
use loadout::Item;
use serde_json::{json, Value};
use worker_cli::plain;
use worker_ports::{Place, Refusal};

use super::index::{dirs_of, Index};
use super::profiles::text_of;
use super::{faults_of, flags, table_or_json, Ctx, Looked, RoleCommand};
use crate::error::Failure;
use crate::library::Libraries;
use crate::real::{libraries_of, FileConfig};

/// A role as a person sees it.
struct Seen {
    name: String,
    from: &'static str,
    file: String,
    program: String,
    model: String,
    effort: String,
    place: &'static str,
    profiles: Vec<String>,
    refused: Option<String>,
    admitted: Option<Admitted>,
    /// What the role's own words say of its prompts: that they are off.
    prompts_off: bool,
}

fn place_word(place: &Place) -> &'static str {
    match place {
        Place::Host => "host",
        Place::Container => "container",
    }
}

fn nothing_if_empty(text: &str) -> Value {
    match text.is_empty() {
        true => Value::Null,
        false => json!(plain::line(text)),
    }
}

/// What this folder's library and the person's data directory say, and how a start would judge a role.
struct Roles<'a> {
    ctx: &'a Ctx<'a>,
    libraries: Libraries,
    config: FileConfig,
    folder: PathBuf,
    data: PathBuf,
    settings: worker_config::Settings,
}

impl<'a> Roles<'a> {
    fn new(ctx: &'a Ctx<'a>) -> Result<Roles<'a>, Failure> {
        let settings = ctx.settings()?;
        let folder = ctx.folder()?;
        let data = ctx.places.root().to_owned();
        Ok(Roles {
            ctx,
            libraries: libraries_of(ctx.fs, ctx.env, ""),
            config: FileConfig::new(std::sync::Arc::clone(ctx.fs), data.clone())
                .with_libraries(libraries_of(ctx.fs, ctx.env, "")),
            folder,
            data,
            settings,
        })
    }

    fn home(&self) -> PathBuf {
        self.libraries.home_for(&self.settings.library_dir)
    }

    /// Every role there is: the files of `roles/` of the data directory first (they count before a role of the library), then
    /// the library's `agents:`.
    fn names(&self) -> (Vec<(String, &'static str)>, Vec<String>) {
        let mut out: Vec<(String, &'static str)> = Vec::new();
        let mut faults = Vec::new();
        for name in worker_config::role_names(self.ctx.fs.as_ref(), &self.data) {
            out.push((name, "user"));
        }
        let home = self.home();
        match self.libraries.rows(&self.folder, &home) {
            Ok(rows) => {
                for row in rows {
                    if out.iter().any(|(n, _)| *n == row.name) {
                        continue;
                    }
                    // A role that the project's own layer says is the project's, whatever the person's layer says too.
                    let from = match self.libraries.project_says(&self.folder, &home, &row.name) {
                        true => "project",
                        false => "user",
                    };
                    out.push((row.name, from));
                }
            }
            Err(refusal) => faults.push(super::refusal_said(refusal)),
        }
        (out, faults)
    }

    fn file_of(&self, name: &str, from: &str) -> String {
        let home = self.home();
        let json = self.data.join("roles").join(format!("{name}.json"));
        if self.ctx.fs.exists(&json).unwrap_or(false) {
            return json.display().to_string();
        }
        match (from, self.libraries.open(&self.folder, &home)) {
            ("project", Some((_, app))) => app.join("config.yaml").display().to_string(),
            _ => config_files::home_library(&home)
                .join("config.yaml")
                .display()
                .to_string(),
        }
    }

    /// What the library's `agents:` say of the role, as written.
    fn row_of(&self, name: &str) -> Option<library_application::AgentRow> {
        let home = self.home();
        self.libraries
            .rows(&self.folder, &home)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| r.name == name))
    }

    /// The role as a start would judge it now, or why it would not start; the role's own words in either case where the library can say them.
    fn see(&self, name: &str, from: &'static str) -> Seen {
        let mut seen = Seen {
            name: name.to_owned(),
            from,
            file: self.file_of(name, from),
            program: String::new(),
            model: String::new(),
            effort: String::new(),
            place: "host",
            profiles: self.row_of(name).map(|r| r.profiles).unwrap_or_default(),
            refused: None,
            admitted: None,
            prompts_off: false,
        };
        match self.config.admit(name, &self.folder) {
            Ok(admitted) => seen.admitted = Some(admitted),
            Err(refusal) => {
                seen.refused = Some(super::refusal_said(refusal));
                // The role as it is, with the refusal about the prompts and about a broken profile put aside, from the one function.
                seen.admitted = self.config.admit_lenient(name, &self.folder);
            }
        }
        if let Some(admitted) = &seen.admitted {
            seen.program.clone_from(&admitted.role.program);
            seen.model.clone_from(&admitted.role.model);
            seen.effort.clone_from(&admitted.role.effort);
            seen.place = place_word(&admitted.role.place);
            seen.prompts_off = admitted.prompts_off;
        } else if let Ok(Some(file)) = worker_config::read_role(
            self.ctx.fs.as_ref(),
            &self.data,
            name,
            crate::claude_mode::claude_mode,
        ) {
            // A role of a file of its own that a start refuses is still the role its file says.
            seen.program = file.role.program;
            seen.model = file.role.model;
            seen.effort = file.role.effort;
            seen.place = place_word(&file.role.place);
            seen.prompts_off = file.mode == worker_ports::Mode::NoPrompts;
        } else if let Some(row) = self.row_of(name) {
            // A role that no start can admit says what its own entry says: the program its engine stands for, and where it is to run.
            seen.program = match row.engine.as_str() {
                crate::library::ENGINE => crate::library::PROGRAM.to_owned(),
                other => other.to_owned(),
            };
            seen.place = place_word(&match row.runtime.starts_with("container") {
                true => Place::Container,
                false => Place::Host,
            });
        }
        seen
    }

    fn list_json(seen: &Seen) -> Value {
        json!({
            "name": plain::line(&seen.name),
            "from": seen.from,
            "file": plain::line(&seen.file),
            "program": nothing_if_empty(&seen.program),
            "model": nothing_if_empty(&seen.model),
            "effort": nothing_if_empty(&seen.effort),
            "place": seen.place,
            "profiles": seen.profiles.iter().map(|p| plain::line(p)).collect::<Vec<_>>(),
            "refused": seen.refused.as_deref().map(plain::line),
        })
    }
}

/// `role list`.
pub fn list(ctx: &Ctx<'_>) -> Result<Looked, Failure> {
    let roles = Roles::new(ctx)?;
    let (names, faults) = roles.names();
    let seen: Vec<Seen> = names
        .iter()
        .map(|(name, from)| roles.see(name, from))
        .collect();
    let cells: Vec<Vec<String>> = seen
        .iter()
        .map(|s| {
            vec![
                plain::line(&s.name),
                s.from.to_owned(),
                plain::line(&s.program),
                plain::line(&s.model),
                s.place.to_owned(),
                plain::line(&s.profiles.join(",")),
                s.refused
                    .as_deref()
                    .map_or_else(|| "-".to_owned(), plain::line),
            ]
        })
        .collect();
    let json = seen.iter().map(Roles::list_json).collect();
    let out = table_or_json(
        ctx,
        &[
            "NAME", "FROM", "PROGRAM", "MODEL", "PLACE", "PROFILES", "REFUSED",
        ],
        &cells,
        json,
        "no roles",
    );
    Ok(Looked {
        out: out.into_bytes(),
        faults,
    })
}

/// `role show NAME`.
pub fn show(ctx: &Ctx<'_>, name: &str) -> Result<Looked, Failure> {
    let roles = Roles::new(ctx)?;
    let (names, mut faults) = roles.names();
    let Some((_, from)) = names.iter().find(|(n, _)| n == name) else {
        // The refusal of a start for a role that is not there, with the names that are.
        return Err(match roles.config.admit(name, &roles.folder) {
            Err(refusal) => super::refusal_failure(refusal),
            Ok(_) => super::refusal_failure(Refusal::NoSuchRole {
                role: name.to_owned(),
                roles: names.into_iter().map(|(n, _)| n).collect(),
            }),
        });
    };
    let seen = roles.see(name, from);
    let prompts_off = seen.prompts_off;
    let (items, tokens, mut notes) = match &seen.admitted {
        Some(admitted) => {
            let (items, tokens) = items_of(&roles, name, admitted, &mut faults);
            (items, tokens, admitted.notes.clone())
        }
        None => (Vec::new(), 0, Vec::new()),
    };
    notes.extend(companion_note(&roles));
    let mut value = Roles::list_json(&seen);
    let object = value.as_object_mut().expect("an object");
    object.insert("prompts_off".into(), json!(prompts_off));
    object.insert("items".into(), Value::Array(items));
    object.insert("tokens".into(), json!(tokens));
    object.insert(
        "notes".into(),
        Value::Array(notes.iter().map(|n| json!(plain::line(n))).collect()),
    );
    let out = match ctx.json {
        true => worker_cli::pretty(&value),
        false => text_of(&value),
    };
    Ok(Looked {
        out: out.into_bytes(),
        faults,
    })
}

/// The items of an admitted role, each with where it comes from, and an estimate of the tokens of its guidance.
fn items_of(
    roles: &Roles<'_>,
    name: &str,
    admitted: &Admitted,
    faults: &mut Vec<String>,
) -> (Vec<Value>, usize) {
    let home = roles.home();
    let tokens = library::tokens::estimate(&admitted.guidance);
    // An item of the library gets its file, its tags and what it runs from the catalog; a role of a file has no items.
    let Some((library, app)) = roles.libraries.open(&roles.folder, &home) else {
        return (shape_all(admitted, None), tokens);
    };
    let outcome = library.materials(&flags(), name);
    faults.extend(faults_of(&library, &outcome.notices));
    let Ok(materials) = outcome.result else {
        return (shape_all(admitted, None), tokens);
    };
    let content = ContentFs::new(std::sync::Arc::clone(roles.ctx.fs), &app);
    let dirs = dirs_of(&content);
    let index = Index::of(&materials, &dirs, roles.ctx.fs.as_ref());
    (shape_all(admitted, Some(&index)), tokens)
}

fn shape_all(admitted: &Admitted, index: Option<&Index<'_>>) -> Vec<Value> {
    admitted
        .items
        .iter()
        .map(|item: &Item| match index {
            Some(index) => index.of_item(item).json(),
            None => bare(item),
        })
        .collect()
}

/// An item without a catalog to ask: only what the record holds of it.
fn bare(item: &Item) -> Value {
    json!({
        "kind": item.kind.word(),
        "name": plain::line(&item.name),
        "bundle": plain::line(&item.bundle),
        "reference": plain::line(&item.reference()),
        "source": super::shape::source_of_record(&item.source),
        "file": Value::Null,
        "id": (!item.id.is_empty()).then_some(&item.id),
        "tags": Vec::<String>::new(),
        "runs": Value::Null,
        "state": item.state.word(),
        "why": item.is_said().then(|| plain::line(&item.say())),
    })
}

/// A registered companion is asked at the start of each run, by the runner, not here: what it brings is not in this list, and the answer
/// says so.
fn companion_note(roles: &Roles<'_>) -> Option<String> {
    let home = roles.home();
    let (library, _) = roles.libraries.open(&roles.folder, &home)?;
    let registered = library.companion_list(&flags()).result.ok()?;
    if registered.is_empty() {
        return None;
    }
    let names: Vec<String> = registered.iter().map(|c| c.name.clone()).collect();
    Some(format!(
        "the companions {} are asked at the start of each run for what they bring; this command does not run them, so what they bring is not listed here",
        names.join(", ")
    ))
}

pub fn run(ctx: &Ctx<'_>, command: RoleCommand) -> Result<Looked, Failure> {
    match command {
        RoleCommand::List => list(ctx),
        RoleCommand::Show { name } => show(ctx, &name),
    }
}

#[cfg(test)]
#[path = "roles.test.rs"]
mod tests;
