//! The words of the commands that change the library (`fragment`, `profile` and `role`: `create`, `edit`, `remove`, `copy`), and what
//! each prints. They are the person's own and need no daemon: the file work is done beside the files by this process.
//!
//! What they print, for a reader of JSON: `done` (the change is in the files), `changed` (each file with its id `before` and `after`, empty
//! where nothing was changed), and `result`, what the command answers of its own. [inferred] The design's table names `changed`,
//! `would_go`, `used_by` and `done`; where `result` stands is not said there.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Subcommand;
use client_args::Flags;
use file_system::Fs;
use library_application::write::requests::{AgentRequest, ProfileCreateRequest};
use library_application::write::views::{AgentWritten, Removal};
use library_application::{ItemKind, Library, Outcome, ProfileEdit};
use process_env::EnvSnapshot;
use serde_json::{json, Value};
use worker_cli::plain;
use worker_host::Places;

use super::apply::Quiet;
use super::error::ChangeError;
use super::history::Git;
use super::models::Programs;
use super::shape::Touch;
use super::tell::Told;
use super::work::{Made, Planned, Writing};
use crate::error::{boxed, Failure, NextError};
use crate::real::libraries_of;

/// What can be done to a fragment.
#[derive(Subcommand)]
pub enum FragmentChange {
    /// Makes a fragment: `create BUNDLE NAME` writes a placeholder, `create BUNDLE#fragments/NAME` opens your editor on one.
    Create {
        bundle: String,
        name: Option<String>,
    },
    /// Opens your editor on the fragment's text. Nothing is written if the file changed while it was open, or the text did not.
    Edit { reference: String },
    /// Says what would go, and goes only with `--yes`.
    Remove {
        reference: String,
        #[arg(long)]
        yes: bool,
    },
    /// Makes a fragment again under a new name: both as `BUNDLE#fragments/NAME`. [inferred]
    Copy { from: String, to: String },
    /// Has a model make the shorter form of the text again, by hand only: nothing of ctxloom's does it by itself. A form that was made
    /// from the text as it is now is left, unless `--force`.
    Distill {
        reference: String,
        #[arg(long, short = 'f')]
        force: bool,
        /// The role whose program and model are asked.
        #[arg(long, default_value = "distiller")]
        role: String,
    },
}

/// What can be done to a profile.
#[derive(Subcommand)]
pub enum ProfileChange {
    /// Makes a profile in a bundle of the project.
    Create {
        name: String,
        #[arg(long, short = 'd', default_value = "")]
        description: String,
        #[arg(long = "parent")]
        parents: Vec<String>,
        #[arg(long = "bundle")]
        bundles: Vec<String>,
        /// The bundle the profile is written into; the project's own when not named.
        #[arg(long, default_value = "")]
        into: String,
    },
    /// Changes the lines that are named; without any, opens your editor on the file.
    Edit {
        name: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        add_parent: Vec<String>,
        #[arg(long)]
        remove_parent: Vec<String>,
        #[arg(long)]
        add_bundle: Vec<String>,
        #[arg(long)]
        remove_bundle: Vec<String>,
    },
    /// Says what would go, and goes only with `--yes`.
    Remove {
        name: String,
        #[arg(long)]
        yes: bool,
    },
    /// Makes a profile again under a new name: both as `BUNDLE#profiles/NAME`. [inferred]
    Copy { from: String, to: String },
}

/// The settings of a role that these commands set; permissions are never among them: they are written by hand.
#[derive(clap::Args, Default)]
pub struct RoleSettings {
    #[arg(long)]
    engine: Option<String>,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    effort: Option<String>,
    #[arg(long = "profile", value_delimiter = ',')]
    profiles: Option<Vec<String>>,
    #[arg(long)]
    runtime: Option<String>,
    #[arg(long)]
    description: Option<String>,
    /// In your own configuration, not the project's.
    #[arg(long)]
    home: bool,
}

/// What can be done to a role.
#[derive(Subcommand)]
pub enum RoleChange {
    /// Makes a role, in the project's configuration or, with `--home`, in yours.
    Create {
        name: String,
        #[command(flatten)]
        settings: RoleSettings,
    },
    /// Changes the settings that are named.
    Edit {
        name: String,
        #[command(flatten)]
        settings: RoleSettings,
        #[arg(long)]
        yes: bool,
    },
    /// Says what would go, and goes only with `--yes`.
    Remove {
        name: String,
        #[arg(long)]
        yes: bool,
    },
    /// Makes a role again under a new name, with everything it says. `--home` for your own configuration. [inferred]
    Copy {
        from: String,
        to: String,
        #[arg(long)]
        home: bool,
    },
}

/// What can be done to a bundle.
#[derive(Subcommand)]
pub enum BundleChange {
    /// Makes a bundle in the project. A name that begins `bin-companion-` is kept for the companions, and is refused.
    Create {
        name: String,
        #[arg(long, short = 'd', default_value = "")]
        description: String,
    },
    /// Changes the description or the version of a bundle. Told to change nothing, it says so and writes nothing.
    Edit {
        name: String,
        #[arg(long, short = 'd')]
        description: Option<String>,
        #[arg(long)]
        version: Option<String>,
    },
    /// Says what would go and who uses it, and goes only with `--yes`: off a terminal it is refused, and the answer lists it.
    Remove {
        name: String,
        #[arg(long)]
        yes: bool,
    },
    /// Makes a bundle again under a new name in the project: of one of the project's, or of ctxloom's own, which cannot be changed and
    /// is hidden by a copy of its name. `TO` is `FROM` when it is not given.
    Copy { from: String, to: Option<String> },
    /// Makes the archive `DIR/NAME.zip` of a bundle of the project, whole, without any secret: it says which secrets the one who takes it
    /// in has to give. Never over a file that is there.
    Export {
        name: String,
        #[arg(long)]
        to: String,
    },
    /// Takes the bundle of an archive into the project, after the archive has been checked whole; says what it would run, and goes only with
    /// your yes where it runs anything or replaces a bundle. Over a bundle that is there it is refused unless `--force`.
    Import {
        archive: String,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Moves a bundle of the project into another project (its folder, which has a library): it is there whole before it is gone from here.
    /// Says what it leaves and who uses it, and goes only with `--yes` or your yes.
    Move {
        name: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        yes: bool,
    },
}

/// What can be done to a skill: a folder of a bundle, with its script.
#[derive(Subcommand)]
pub enum SkillChange {
    /// Makes a skill in a bundle of the project.
    Create {
        bundle: String,
        name: String,
        #[arg(long, short = 'd', default_value = "")]
        description: String,
    },
    /// Says what would go, and goes only with `--yes`.
    Remove {
        reference: String,
        #[arg(long)]
        yes: bool,
    },
    /// Makes a skill again under a new name, whole, with everything in its folder: both as `BUNDLE#skills/NAME`. [inferred]
    Copy { from: String, to: String },
}

/// What can be done to a server of a bundle.
#[derive(Subcommand)]
pub enum ServerChange {
    /// Makes a server, or changes the fields that are named: a name given with `--env`, `--secret-env` or `--secret-header` is joined into
    /// the ones the server has, and the others stay. To take a name out, change the file with `server edit`. A secret is never an argument: `--secret-env NAME` and
    /// `--secret-header NAME` take its value from standard input (one line for each, in the order given), never at a terminal, where it would be shown as it is typed,
    /// and keep it in the server's secrets file, which only you can read. The server's own file holds a reference to it.
    Set {
        /// `BUNDLE#mcp/NAME`.
        reference: String,
        #[arg(long)]
        command: Option<String>,
        #[arg(long = "arg")]
        args: Option<Vec<String>>,
        /// `NAME=VALUE`: a value that is no secret.
        #[arg(long = "env")]
        env: Vec<String>,
        #[arg(long = "secret-env")]
        secret_env: Vec<String>,
        #[arg(long = "secret-header")]
        secret_header: Vec<String>,
        #[arg(long)]
        url: Option<String>,
    },
    /// Opens your editor on the server's file.
    Edit { reference: String },
    /// Says what would go, and goes only with `--yes`: its secrets file goes with it.
    Remove {
        reference: String,
        #[arg(long)]
        yes: bool,
    },
    /// Makes a server again under a new name, without its secrets: they are the original's. Both as `BUNDLE#mcp/NAME`. [inferred]
    Copy { from: String, to: String },
}

impl ServerChange {
    /// The names of the secrets that this command is to be given, in the order that their values are read.
    pub fn secrets(&self) -> Vec<(String, String)> {
        match self {
            ServerChange::Set {
                secret_env,
                secret_header,
                ..
            } => secret_env
                .iter()
                .map(|n| ("env".to_string(), n.clone()))
                .chain(
                    secret_header
                        .iter()
                        .map(|n| ("headers".to_string(), n.clone())),
                )
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// One command of any of the kinds.
pub enum Command {
    Fragment(FragmentChange),
    /// The same words, for the commands of a bundle.
    Item(FragmentChange),
    Skill(SkillChange),
    Server(ServerChange, Vec<String>),
    Profile(ProfileChange),
    Role(RoleChange),
    Bundle(BundleChange),
}

/// What a command did, ready to be printed.
pub(super) struct Report {
    done: bool,
    changed: Vec<Touch>,
    tree: std::path::PathBuf,
    notices: Vec<String>,
    result: Value,
    text: String,
    /// What a removal that was asked and not told would take: each file, whole.
    would_go: Vec<String>,
    /// Who uses what would go: `(kind, name)`.
    used_by: Vec<(String, String)>,
    /// A removal that was not told to go ahead is refused, and nothing went.
    refused: Option<ChangeError>,
}

impl Report {
    /// Whether the change was made.
    pub(super) fn done_flag(&self) -> bool {
        self.done
    }

    /// More that was said on the way.
    pub(super) fn add_notices(&mut self, more: Vec<String>) {
        self.notices.extend(more);
    }

    /// The command's own answer, in place of the use case's.
    pub(super) fn with_result(mut self, result: Value) -> Report {
        self.result = result;
        self
    }
}

pub(super) fn report<T>(made: Made<T>, done: bool, result: Value, text: String) -> Report {
    Report {
        done,
        changed: made.changed,
        tree: made.tree,
        notices: made.notices,
        result,
        text,
        would_go: Vec::new(),
        used_by: Vec::new(),
        refused: None,
    }
}

/// The word that says yes to a question put to the person, or none where there is no person to ask: a terminal for both input and output.
pub type Ask<'a> = Option<&'a mut dyn FnMut(&str) -> bool>;

/// A removal: what would go and who uses it is said first, and it goes only when told to, by `--yes` or by the person's yes at a
/// terminal. Off a terminal it is refused, and the answer lists what would have gone.
fn removal<T: serde::Serialize>(
    writing: &Writing<'_>,
    (noun, name, yes): (&str, &str, bool),
    ask: Ask<'_>,
    case: impl Fn(&Library, &Flags, bool) -> Outcome<Removal<T>>,
    said: impl Fn(&T) -> String,
) -> Result<Report, ChangeError> {
    removal_of(
        writing,
        (noun, name, yes),
        ask,
        |writing, yes| writing.planned(|library, flags| case(library, flags, yes)),
        said,
    )
}

/// A removal whose plan is made by `plan` (told whether it is asked to go): by a use case of the library, or by the command itself where
/// the library has none.
pub(super) fn removal_of<T: serde::Serialize>(
    writing: &Writing<'_>,
    (noun, name, yes): (&str, &str, bool),
    ask: Ask<'_>,
    plan: impl Fn(&Writing<'_>, bool) -> Result<Planned<Removal<T>>, ChangeError>,
    said: impl Fn(&T) -> String,
) -> Result<Report, ChangeError> {
    let words = Words {
        verb: "remove",
        done: "removed",
        apply: format!("ctxloom-next {noun} remove {name} --yes"),
    };
    removal_with(
        writing,
        (noun, name, yes),
        &words,
        ask,
        plan,
        &|_| Ok(()),
        said,
    )
}

/// What a command that takes something out of its place says of itself: the verb of the question, the word for what was not done, and the
/// command that goes ahead.
pub(super) struct Words {
    pub verb: &'static str,
    pub done: &'static str,
    pub apply: String,
}

/// [`removal_of`] for a command whose going ahead is more than the removal (a move lands the bundle in its new place first; an import
/// that replaces puts the new one in), told in `words`. `before` is made after the word and before what is taken away, and a failure of it
/// leaves the old place as it was.
pub(super) fn removal_with<T: serde::Serialize>(
    writing: &Writing<'_>,
    (noun, name, yes): (&str, &str, bool),
    words: &Words,
    ask: Ask<'_>,
    plan: impl Fn(&Writing<'_>, bool) -> Result<Planned<Removal<T>>, ChangeError>,
    before: &dyn Fn(&Writing<'_>) -> Result<(), ChangeError>,
    said: impl Fn(&T) -> String,
) -> Result<Report, ChangeError> {
    let first = plan(writing, false)?;
    let (used_by, detail, target) = match &first.value {
        Removal::Preview(preview) => (
            preview
                .dependents
                .iter()
                .map(|d| (d.kind.word().to_string(), d.name.clone()))
                .collect(),
            preview.detail.iter().map(|d| plain::line(d)).collect(),
            plain::line(&preview.target),
        ),
        Removal::Done(_) => (Vec::new(), Vec::new(), format!("{noun} {name}")),
    };
    // What would go, from the plan of the removal itself: made only if it is told to.
    let dry = plan(writing, true)?;
    let would_go: Vec<String> = dry.shaped.as_ref().map_or_else(Vec::new, |shaped| {
        let tree = writing.tree_of(shaped.lands, &dry.app);
        shaped
            .touches()
            .iter()
            .filter(|t| !t.before.is_empty())
            .map(|t| tree.join(&t.file).display().to_string())
            .collect()
    });
    let apply = words.apply.clone();
    let mut listing = format!("this would {} {target}:\n", words.verb);
    for line in detail.iter().chain(&would_go) {
        listing.push_str(&format!("  {line}\n"));
    }
    for (kind, user) in &used_by {
        listing.push_str(&format!("  used by {kind} {}\n", plain::line(user)));
    }
    let told =
        yes || ask.is_some_and(|ask| ask(&plain::block(&format!("{listing}Go ahead? [y/N] "))));
    if !told {
        let mut report = Report {
            done: false,
            changed: Vec::new(),
            tree: dry.app,
            notices: dry.notices,
            result: json_of(&first.value),
            text: format!("{listing}Nothing was {}. To go ahead: {apply}", words.done),
            would_go,
            used_by,
            refused: None,
        };
        report.refused = Some(ChangeError::NotConfirmed {
            what: target,
            apply,
        });
        return Ok(report);
    }
    before(writing)?;
    let made = match dry.shaped {
        Some(shaped) => writing.make(&dry.app, &shaped, dry.value, dry.notices)?,
        None => Made {
            value: dry.value,
            notices: dry.notices,
            changed: Vec::new(),
            tree: dry.app,
        },
    };
    let text = match &made.value {
        Removal::Done(gone) => said(gone),
        Removal::Preview(_) => format!("nothing to remove of {target}"),
    };
    let result = json_of(&made.value);
    let mut done = report(made, true, result, text);
    done.used_by = used_by;
    Ok(done)
}

fn request_of(settings: RoleSettings) -> AgentRequest {
    AgentRequest {
        engine: settings.engine,
        model: settings.model,
        effort: settings.effort,
        profiles: settings.profiles,
        runtime: settings.runtime,
        description: settings.description,
        home: settings.home,
        ..AgentRequest::default()
    }
}

pub(super) fn json_of<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn run(writing: &Writing<'_>, command: Command, ask: Ask<'_>) -> Result<Report, ChangeError> {
    match command {
        Command::Fragment(command) => item(writing, ItemKind::Fragment, command, ask),
        Command::Item(command) => item(writing, ItemKind::Command, command, ask),
        Command::Skill(command) => more::skill(writing, command, ask),
        Command::Server(command, values) => more::server(writing, command, &values, ask),
        Command::Profile(command) => profile(writing, command, ask),
        Command::Role(command) => role(writing, command, ask),
        Command::Bundle(command) => more::bundle(writing, command, ask),
    }
}

/// What can be done to a fragment or a command: they are items of a bundle, each a file.
fn item(
    writing: &Writing<'_>,
    kind: ItemKind,
    command: FragmentChange,
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    let (word, dir) = match kind {
        ItemKind::Fragment => ("fragment", ("fragments", "fragments", ".md")),
        ItemKind::Command => ("command", ("commands", "prompts", ".md")),
    };
    match command {
        FragmentChange::Create { bundle, name } => {
            let made = writing.change(|library, flags| match &name {
                Some(name) => library.item_create(flags, kind, &bundle, name),
                None => library.item_create_at(flags, kind, &bundle),
            })?;
            let text = format!("created {word} {}", plain::line(&made.value.name));
            let result = json_of(&made.value);
            Ok(report(made, true, result, text))
        }
        FragmentChange::Edit { reference } => {
            let made = writing
                .change(|library, flags| library.item_edit(flags, kind, &reference, false))?;
            let text = match made.changed.is_empty() {
                true => format!("{}: nothing was changed", plain::line(&reference)),
                false => format!("changed {}", plain::line(&reference)),
            };
            let result = json_of(&made.value);
            Ok(report(made, true, result, text))
        }
        FragmentChange::Remove { reference, yes } => removal(
            writing,
            (word, &reference, yes),
            ask,
            |library, flags, yes| library.item_remove(flags, kind, &reference, yes),
            |gone| format!("removed {word} {}", plain::line(&gone.name)),
        ),
        FragmentChange::Distill {
            reference,
            force,
            role,
        } => more::distill(writing, kind, (&reference, force, &role)),
        FragmentChange::Copy { from, to } => {
            let made = writing.copy_file(dir, &from, &to)?;
            let text = format!("copied {} to {}", plain::line(&from), plain::line(&to));
            Ok(report(made, true, json!({ "from": from, "to": to }), text))
        }
    }
}

fn profile(
    writing: &Writing<'_>,
    command: ProfileChange,
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    match command {
        ProfileChange::Create {
            name,
            description,
            parents,
            bundles,
            into,
        } => {
            let request = ProfileCreateRequest {
                name,
                description,
                parents,
                bundles,
                target: into,
                ..ProfileCreateRequest::default()
            };
            let made = writing.change(|library, flags| library.profile_create(flags, &request))?;
            let text = format!("created profile {}", plain::line(&made.value.name));
            let result = json!({ "name": made.value.name, "parents": made.value.parents, "bundles": made.value.bundles });
            Ok(report(made, true, result, text))
        }
        ProfileChange::Edit {
            name,
            description,
            add_parent,
            remove_parent,
            add_bundle,
            remove_bundle,
        } => {
            let edit = ProfileEdit {
                description,
                add_parents: add_parent,
                remove_parents: remove_parent,
                add_bundles: add_bundle,
                remove_bundles: remove_bundle,
                ..ProfileEdit::default()
            };
            let by_hand = edit == ProfileEdit::default();
            let made = match by_hand {
                true => {
                    let made =
                        writing.change(|library, flags| library.profile_edit(flags, &name))?;
                    Made {
                        value: (),
                        notices: made.notices,
                        changed: made.changed,
                        tree: made.tree,
                    }
                }
                false => {
                    let made = writing
                        .change(|library, flags| library.profile_modify(flags, &name, &edit))?;
                    Made {
                        value: (),
                        notices: made.notices,
                        changed: made.changed,
                        tree: made.tree,
                    }
                }
            };
            let text = match made.changed.is_empty() {
                true => format!("{}: nothing was changed", plain::line(&name)),
                false => format!("changed profile {}", plain::line(&name)),
            };
            Ok(report(made, true, json!({ "name": name }), text))
        }
        ProfileChange::Remove { name, yes } => removal(
            writing,
            ("profile", &name, yes),
            ask,
            |library, flags, yes| library.profile_remove(flags, &name, yes),
            |gone| format!("removed profile {}", plain::line(&gone.profile)),
        ),
        ProfileChange::Copy { from, to } => {
            let made = writing.copy_file(("profiles", "profiles", ".yaml"), &from, &to)?;
            let text = format!("copied {} to {}", plain::line(&from), plain::line(&to));
            Ok(report(made, true, json!({ "from": from, "to": to }), text))
        }
    }
}

fn role(writing: &Writing<'_>, command: RoleChange, ask: Ask<'_>) -> Result<Report, ChangeError> {
    match command {
        RoleChange::Create { name, settings } => {
            let request = request_of(settings);
            let made = writing
                .change(|library, flags| library.agent_write(flags, &name, &request, false))?;
            let text = format!("created role {}", plain::line(&name));
            let result = json_of(&made.value);
            Ok(report(made, true, result, text))
        }
        RoleChange::Edit {
            name,
            settings,
            yes,
        } => {
            let request = request_of(settings);
            let made =
                writing.change(|library, flags| library.agent_edit(flags, &name, &request, yes))?;
            let (done, text) = match &made.value {
                AgentWritten::Preview(preview) => (
                    false,
                    format!(
                        "this would take from role {} what its new program cannot carry; nothing was changed. To go ahead: {}",
                        plain::line(&name),
                        plain::line(&preview.apply)
                    ),
                ),
                AgentWritten::Done(_) => match made.changed.is_empty() {
                    true => (true, format!("{}: nothing was changed", plain::line(&name))),
                    false => (true, format!("changed role {}", plain::line(&name))),
                },
            };
            let result = json_of(&made.value);
            Ok(report(made, done, result, text))
        }
        RoleChange::Remove { name, yes } => removal(
            writing,
            ("role", &name, yes),
            ask,
            |library, flags, yes| library.agent_remove(flags, &name, yes),
            |gone| format!("removed role {}", plain::line(&gone.name)),
        ),
        RoleChange::Copy { from, to, home } => {
            let made = writing.copy_role(&from, &to, home)?;
            let text = format!("copied role {} to {}", plain::line(&from), plain::line(&to));
            Ok(report(made, true, json!({ "from": from, "to": to }), text))
        }
    }
}

/// The report as the person or the program reads it.
fn print(
    report: &Report,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> std::io::Result<()> {
    for notice in &report.notices {
        writeln!(err, "{}", plain::block(notice))?;
    }
    if json {
        let changed: Vec<Value> = report
            .changed
            .iter()
            .map(|t| {
                json!({
                    "file": report.tree.join(&t.file).display().to_string(),
                    "before": t.before,
                    "after": t.after,
                })
            })
            .collect();
        let mut shown = json!({ "done": report.done, "changed": changed, "result": report.result });
        if report.refused.is_some() || !report.would_go.is_empty() || !report.used_by.is_empty() {
            let used_by: Vec<Value> = report
                .used_by
                .iter()
                .map(|(kind, name)| json!({ "kind": kind, "name": name }))
                .collect();
            shown["would_go"] = json!(report.would_go);
            shown["used_by"] = json!(used_by);
        }
        return writeln!(out, "{shown}");
    }
    writeln!(out, "{}", plain::block(&report.text))?;
    for t in &report.changed {
        writeln!(
            out,
            "  {}",
            plain::line(&report.tree.join(&t.file).display().to_string())
        )?;
    }
    Ok(())
}

/// Where a secret is heard from: a line of standard input. None: there was none.
pub type Hear<'a> = &'a mut dyn FnMut(&str) -> Option<String>;

/// The value of each secret that the command names, in order; one that is not given is a refusal, and nothing is written.
fn hear_secrets(change: &ServerChange, hear: Hear<'_>) -> Result<Vec<String>, ChangeError> {
    change
        .secrets()
        .iter()
        .map(|(_, name)| {
            hear(&format!("the value of {name}: ")).filter(|v| !v.is_empty()).ok_or_else(|| {
                ChangeError::Refused {
                    why: format!("no value was given for the secret {name}: it is read from standard input and never asked for at a terminal, where it would be shown as it is typed, so give it as a line of input (printf '%s\\n' \"$VALUE\" | ctxloom-next server set ...); nothing was written"),
                }
            })
        })
        .collect()
}

/// Runs `command` in `folder`, and prints what it came to.
pub fn execute(
    command: Command,
    json: bool,
    (fs, places, env): (&Arc<dyn Fs>, &Places, &EnvSnapshot),
    (folder, told): (&Path, &dyn Told),
    (ask, hear): (Ask<'_>, Hear<'_>),
) -> Result<ExitCode, Failure> {
    let settings = worker_config::read_settings(fs.as_ref(), places.root()).map_err(boxed)?;
    let libraries = libraries_of(fs, env, "");
    let home = libraries.home_for(&settings.library_dir);
    let editor = Arc::new(editor_process::ProcessEditor::new(
        Arc::clone(fs),
        env.temp_dir(),
    ));
    let environ = ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|name| {
            Some((
                name.to_string(),
                env.var(name)?.to_string_lossy().into_owned(),
            ))
        })
        .collect();
    let writing = Writing {
        fs,
        libraries: &libraries,
        folder,
        home: &home,
        environ,
        editor,
        moments: &Quiet,
        told,
        versioned: &Git::new(Arc::clone(fs), Arc::new(crate::real::copy_of(env))),
        models: &Programs::new(Arc::clone(fs), crate::real::copy_of(env)),
    };
    let command = match command {
        Command::Server(change, _) => {
            let values = hear_secrets(&change, hear).map_err(boxed)?;
            Command::Server(change, values)
        }
        other => other,
    };
    let said = run(&writing, command, ask).map_err(boxed)?;
    print(
        &said,
        json,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    )
    .map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    match said.refused {
        Some(refused) => Err(boxed(refused)),
        None => Ok(ExitCode::SUCCESS),
    }
}

#[cfg(test)]
#[path = "commands/distill.test.rs"]
mod distill_tests;
mod more;
#[cfg(test)]
#[path = "commands/more.test.rs"]
mod more_tests;
mod secrets;
mod travel;

#[cfg(test)]
#[path = "commands.test.rs"]
mod tests;
