//! `role list` and `role show NAME`: the roles of this folder as a start would take them. `role show` calls the very function that a start
//! calls (`Config::admit`, which for a role of the library is `Libraries::admit`), so that what it lists is what a run then records, for the
//! same role and folder, trusted or not; a role that a start would refuse is shown all the same, with why it is refused, from the same
//! function asked to put the refusal about the prompts and the broken profiles aside.

use std::path::PathBuf;

use content_fs::ContentFs;
use loadout::Item;
use serde_json::{json, Value};
use worker_cli::plain;
use worker_ports::outside::{Admitted, Config};
use worker_ports::{Place, Refusal};

use super::index::{dirs_of, Index};
use super::profiles::text_of;
use super::{faults_of, flags, table_or_json, Ctx, Looked, RoleCommand};
use crate::companions::{self, Asked};
use crate::error::Failure;
use crate::library::flags_for;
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
            config: FileConfig::new(std::sync::Arc::clone(ctx.fs), data)
                .with_libraries(libraries_of(ctx.fs, ctx.env, "")),
            folder,
            settings,
        })
    }

    fn home(&self) -> PathBuf {
        self.libraries.home_for(&self.settings.library_dir)
    }

    /// Every role there is: the library's `agents:`.
    fn names(&self) -> (Vec<(String, &'static str)>, Vec<String>) {
        let mut out: Vec<(String, &'static str)> = Vec::new();
        let mut faults = Vec::new();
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

    fn file_of(&self, from: &str) -> String {
        let home = self.home();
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
            file: self.file_of(from),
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
        } else if let Some(row) = self.row_of(name) {
            // A role that no start can admit says what its own entry says: the program its engine stands for, and where it is to run.
            seen.program = match crate::programs::named(&row.engine) {
                Some(program) => program.command().to_owned(),
                None => row.engine.clone(),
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
    let (items, tokens, notes) = match &seen.admitted {
        Some(admitted) => {
            let mut notes = admitted.notes.clone();
            let (mut items, tokens) = items_of(&roles, name, admitted, (&mut faults, &mut notes));
            items.extend(roles.left_out_companions(name, admitted));
            (items, tokens, notes)
        }
        None => (Vec::new(), 0, Vec::new()),
    };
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

/// What `role show` has of a role beside its text: the items, each with where it comes from, and an estimate of the tokens of its
/// guidance. The registered companions are asked here, as a run's runner asks them (`runner::asked`: the same function, the person's own
/// time limit), because what a run is given is not true without them; a project's own registrations only once she trusts it. Lists never
/// ask.
fn items_of(
    roles: &Roles<'_>,
    name: &str,
    admitted: &Admitted,
    (faults, notes): (&mut Vec<String>, &mut Vec<String>),
) -> (Vec<Value>, usize) {
    let home = roles.home();
    let tokens = library::tokens::estimate(&admitted.guidance);
    let Some((library, app)) = roles.libraries.open(&roles.folder, &home) else {
        return (shape_all(&admitted.items, None), tokens);
    };
    let outcome = library.materials(&flags(), name);
    faults.extend(faults_of(&library, &outcome.notices));
    let Ok(mut materials) = outcome.result else {
        return (shape_all(&admitted.items, None), tokens);
    };
    let mut items = admitted.items.clone();
    let mut tokens = tokens;
    if let Some((asked, leave_out)) = roles.ask_companions(name, admitted, notes) {
        let flags = flags_for(admitted.trusted, true);
        if let Some(joined) = roles.libraries.materials_of(&library, &flags, name, &asked) {
            materials = joined;
        }
        let guards = &roles.settings.allow_lost_guards_for;
        match roles.libraries.run_gives(
            name,
            &roles.folder,
            admitted.trusted,
            (&asked, &leave_out, guards),
        ) {
            Ok(Some(given)) => {
                items = given.items;
                tokens = library::tokens::estimate(&given.guidance);
            }
            Ok(None) => {}
            Err(why) => notes.push(why),
        }
    }
    let content = ContentFs::new(std::sync::Arc::clone(roles.ctx.fs), &app);
    let dirs = dirs_of(&content);
    let index = Index::of(&materials, &dirs, roles.ctx.fs.as_ref());
    (shape_all(&items, Some(&index)), tokens)
}

impl Roles<'_> {
    /// The companions that she registered and that her own settings leave out of `role`, each as an item that is left out, and why: a run
    /// asks none of them, so no run records them, and the person is told here.
    fn left_out_companions(&self, role: &str, admitted: &Admitted) -> Vec<Value> {
        let home = self.home();
        let left_out = self.settings.companions_left_out_for(role);
        if left_out.is_empty() {
            return Vec::new();
        }
        let (all, _) =
            self.libraries
                .registered_companions(&self.folder, &home, admitted.trusted, &[]);
        all.into_iter()
            .filter(|r| left_out.contains(&r.name))
            .map(|r| {
                let bundle = companions::bundle_name(&r.name);
                json!({
                    "kind": "companion",
                    "name": plain::line(&r.name),
                    "bundle": plain::line(&bundle),
                    "reference": plain::line(&bundle),
                    "source": "companion",
                    "file": Value::Null,
                    "id": Value::Null,
                    "tags": Vec::<String>::new(),
                    "runs": Value::Null,
                    "state": "left_out",
                    "why": plain::line(&format!(
                        "the companion {} is left out of the role {role} by your settings (companions.left-out)",
                        r.name
                    )),
                })
            })
            .collect()
    }

    /// The companions that a run of `role` would ask, asked now: none where none is registered for it, none of a project's own
    /// registrations in a project that is not trusted, and none by the lists. What could not be had is said in `notes`.
    fn ask_companions(
        &self,
        role: &str,
        admitted: &Admitted,
        notes: &mut Vec<String>,
    ) -> Option<(Asked, Vec<String>)> {
        let home = self.home();
        let left_out = self.settings.companions_left_out_for(role);
        let (registered, said) =
            self.libraries
                .registered_companions(&self.folder, &home, admitted.trusted, left_out);
        if registered.is_empty() && said.is_empty() {
            return None;
        }
        let path = self.ctx.env.utf8("PATH").unwrap_or_default().to_owned();
        let at = self.folder.display().to_string();
        let probe = companions::probe(
            self.settings.companions_within,
            std::sync::Arc::clone(self.ctx.fs),
        );
        let mut asked = companions::ask(&probe, &registered, &path, &at, &[]);
        asked.said.extend(said);
        notes.extend(asked.notes());
        Some((asked, self.settings.leave_out_for(role).to_vec()))
    }
}

fn shape_all(items: &[Item], index: Option<&Index<'_>>) -> Vec<Value> {
    items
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

pub fn run(ctx: &Ctx<'_>, command: RoleCommand) -> Result<Looked, Failure> {
    match command {
        RoleCommand::List => list(ctx),
        RoleCommand::Show { name } => show(ctx, &name),
    }
}

#[cfg(test)]
#[path = "roles.test.rs"]
mod tests;
