//! The bundle, the skill and the server: what has more in it than a file. A bundle is a folder, a skill is a folder with its script, and
//! a server may have a secret, which is never an argument and never in a file that is committed.

use std::collections::BTreeMap;
use std::path::Path;

use ctxloom_ports::{Base, Put};
use library::mcp_secrets::{overlay_text, read_overlay, REFERENCE};
use library::write::mcp::{parse_edited, McpPatch};
use library_application::write::views::{Preview, Removal};
use serde::Serialize;
use serde_json::json;
use worker_cli::plain;

use super::{
    json_of, removal, removal_of, report, Ask, BundleChange, ChangeError, Report, ServerChange,
    SkillChange,
};
use crate::change::shape::{bundle_path, content_id, Lands, Shaped, Step};
use crate::change::work::{Beside, Made, Planned, Writing};

/// The prefix of the bundles that the companions own.
pub const KEPT: &str = "bin-companion-";

pub(super) fn refused(why: impl Into<String>) -> ChangeError {
    ChangeError::Refused { why: why.into() }
}

/// A bundle name that may be made: an id, and not one that is kept for the companions.
pub(super) fn may_be_made(name: &str) -> Result<(), ChangeError> {
    if name.starts_with(KEPT) {
        return Err(ChangeError::KeptName {
            name: name.to_string(),
        });
    }
    if !library::write::item::valid_id(name) {
        return Err(refused(format!(
            "{name}: a name is lower-case words and digits with dashes"
        )));
    }
    Ok(())
}

/// Every file below `dir`, by path below it, with whether it runs; links are not followed. Whatever cannot be carried (a link, a
/// socket, a name that is not text, a folder or file that cannot be read) is an error that names it: nothing is carried in part.
pub(super) fn tree_of(
    writing: &Writing<'_>,
    dir: &Path,
    below: &str,
    into: &mut Vec<Put>,
) -> Result<(), ChangeError> {
    let here = if below.is_empty() {
        dir.to_path_buf()
    } else {
        dir.join(below)
    };
    let uncarried = |path: &str, why: &str| {
        refused(format!(
            "{}: {why}, so it cannot be carried; nothing was done",
            plain::line(path)
        ))
    };
    let entries = match writing.fs.read_dir(&here) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(uncarried(&here.display().to_string(), &e.to_string())),
    };
    for entry in entries {
        let Some(name) = entry.name.to_str() else {
            return Err(uncarried(
                &entry.name.to_string_lossy(),
                "a name that is not text",
            ));
        };
        let path = match below.is_empty() {
            true => name.to_owned(),
            false => format!("{below}/{name}"),
        };
        match entry.kind {
            file_system::Kind::Dir => tree_of(writing, dir, &path, into)?,
            file_system::Kind::File => {
                let at = dir.join(&path);
                let executable = writing
                    .fs
                    .metadata(&at)
                    .map(|m| m.executable)
                    .map_err(|e| uncarried(&path, &e.to_string()))?;
                let bytes = writing
                    .fs
                    .read(&at)
                    .map_err(|e| uncarried(&path, &e.to_string()))?;
                into.push(Put {
                    path,
                    bytes,
                    executable,
                });
            }
            _ => {
                return Err(uncarried(
                    &path,
                    "neither a file nor a folder (a link, for one)",
                ))
            }
        }
    }
    into.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(())
}

/// A bundle that only ctxloom brings: the project has none of the name, and what ships has one.
fn only_built_in(writing: &Writing<'_>, name: &str) -> Result<(), ChangeError> {
    let app = writing.here()?;
    let in_project = writing
        .fs
        .exists(&app.join(bundle_path(name)).join("bundle.yaml"))
        .unwrap_or(false);
    match !in_project && library::builtin::files(name).is_some() {
        true => Err(ChangeError::BuiltIn {
            name: name.to_string(),
        }),
        false => Ok(()),
    }
}

/// `bundle remove`: what the project keeps for the name goes with the bundle, said before by name and never a value.
fn remove_bundle(
    writing: &Writing<'_>,
    (name, yes): (&str, bool),
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    let mut done = removal_of(
        writing,
        ("bundle", name, yes),
        ask,
        |writing, go| {
            let mut planned =
                writing.planned(|library, flags| library.bundle_remove(flags, name, go))?;
            if let Removal::Preview(preview) = &mut planned.value {
                let held = super::secrets::held(writing, &writing.here()?, name)?;
                preview.detail.extend(super::secrets::going(&held));
            }
            Ok(planned)
        },
        |gone| format!("removed bundle {}", plain::line(&gone.name)),
    )?;
    if done.done_flag() {
        super::secrets::take_away(writing, &writing.here()?, name)?;
        done.text.push_str("; its secrets went with it");
    }
    Ok(done)
}

pub(super) fn bundle(
    writing: &Writing<'_>,
    command: BundleChange,
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    if let BundleChange::Edit { name, .. }
    | BundleChange::Remove { name, .. }
    | BundleChange::Move { name, .. } = &command
    {
        only_built_in(writing, name)?;
    }
    match command {
        BundleChange::Create { name, description } => {
            may_be_made(&name)?;
            let made = writing
                .change(|library, flags| library.bundle_create(flags, &name, &description))?;
            let text = format!("created bundle {}", plain::line(&name));
            let result = json_of(&made.value);
            Ok(report(made, true, result, text))
        }
        BundleChange::Edit {
            name,
            description,
            version,
        } => {
            let request = library_application::write::requests::BundleEditRequest {
                name: name.clone(),
                description,
                version,
                ..Default::default()
            };
            let made = writing.change(|library, flags| library.bundle_edit(flags, &request))?;
            let text = match made.changed.is_empty() {
                true => format!("{}: nothing was changed", plain::line(&name)),
                false => format!("changed bundle {}", plain::line(&name)),
            };
            Ok(report(made, true, json!({ "name": name }), text))
        }
        BundleChange::Remove { name, yes } => remove_bundle(writing, (&name, yes), ask),
        BundleChange::Export { name, to } => super::travel::export(writing, &name, &to),
        BundleChange::Import {
            archive,
            force,
            yes,
        } => super::travel::import(writing, (&archive, force, yes), ask),
        BundleChange::Move { name, to, yes } => {
            super::travel::move_to(writing, (&name, &to, yes), ask)
        }
        BundleChange::Copy { from, to } => {
            let to = to.unwrap_or_else(|| from.clone());
            may_be_made(&to)?;
            let app = writing.here()?;
            let source = app.join(bundle_path(&from));
            let mut files = Vec::new();
            tree_of(writing, &source, "", &mut files)?;
            if files.is_empty() {
                // ctxloom's own bundle is not in the project's files: it is what ctxloom ships, and a copy of it hides it.
                files = library::builtin::files(&from)
                    .map(|files| {
                        files
                            .into_iter()
                            .map(|(path, bytes)| Put {
                                path,
                                bytes,
                                executable: false,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            if files.is_empty() {
                return Err(refused(format!("{from}: there is no such bundle")));
            }
            let shaped = Shaped {
                lands: Lands::Content,
                steps: vec![Step::Create {
                    path: bundle_path(&to),
                    files,
                }],
            };
            let made = writing.make(&app, &shaped, (), Vec::new())?;
            let text = format!(
                "copied bundle {} to {}",
                plain::line(&from),
                plain::line(&to)
            );
            Ok(report(made, true, json!({ "from": from, "to": to }), text))
        }
    }
}

pub(super) fn skill(
    writing: &Writing<'_>,
    command: SkillChange,
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    match command {
        SkillChange::Create {
            bundle,
            name,
            description,
        } => {
            let made = writing.change(|library, flags| {
                library.skill_create(flags, &bundle, &name, &description)
            })?;
            let text = format!("created skill {}", plain::line(&name));
            let result = json_of(&made.value);
            Ok(report(made, true, result, text))
        }
        SkillChange::Remove { reference, yes } => removal(
            writing,
            ("skill", &reference, yes),
            ask,
            |library, flags, yes| library.skill_remove(flags, &reference, yes),
            |gone| format!("removed skill {}", plain::line(&gone.name)),
        ),
        SkillChange::Copy { from, to } => {
            let app = writing.here()?;
            let ((from_bundle, from_name), (to_bundle, to_name)) =
                (reference(&from, "skills")?, reference(&to, "skills")?);
            let mut files = Vec::new();
            tree_of(
                writing,
                &app.join(bundle_path(from_bundle))
                    .join("skills")
                    .join(from_name),
                "",
                &mut files,
            )?;
            if files.is_empty() {
                return Err(refused(format!("{from}: there is no such skill")));
            }
            let shaped = Shaped {
                lands: Lands::Content,
                steps: vec![Step::Create {
                    path: format!("{}/skills/{to_name}", bundle_path(to_bundle)),
                    files,
                }],
            };
            let made = writing.make(&app, &shaped, (), Vec::new())?;
            let text = format!(
                "copied skill {} to {}",
                plain::line(&from),
                plain::line(&to)
            );
            Ok(report(made, true, json!({ "from": from, "to": to }), text))
        }
    }
}

/// `bundle#kind/name` as its parts.
fn reference<'a>(text: &'a str, kind: &str) -> Result<(&'a str, &'a str), ChangeError> {
    text.split_once('#')
        .and_then(|(bundle, rest)| Some((bundle, rest.strip_prefix(&format!("{kind}/"))?)))
        .filter(|(bundle, name)| {
            library::write::item::valid_id(bundle) && library::write::item::valid_id(name)
        })
        .ok_or_else(|| refused(format!("{text}: name it as bundle#{kind}/name")))
}

/// A server that was taken away.
#[derive(Serialize)]
struct ServerGone {
    status: String,
    bundle: String,
    name: String,
}

/// The values of the secrets that a `server set` was given, in the order of [`ServerChange::secrets`].
pub(super) fn server(
    writing: &Writing<'_>,
    command: ServerChange,
    values: &[String],
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    match command {
        ServerChange::Set {
            reference,
            command,
            args,
            env,
            secret_env,
            secret_header,
            url,
        } => server_set(
            writing,
            Setting {
                reference: &reference,
                command,
                args,
                url,
                env: &env,
                secret_env: &secret_env,
                secret_header: &secret_header,
            },
            values,
        ),
        ServerChange::Edit {
            reference: reference_text,
        } => {
            let made = writing.change(|library, flags| library.mcp_edit(flags, &reference_text))?;
            let text = format!("{}: edited", plain::line(&reference_text));
            Ok(report(made, true, json!({ "name": reference_text }), text))
        }
        ServerChange::Copy { from, to } => {
            let made = writing.copy_file(("mcp", "mcp", ".yaml"), &from, &to)?;
            let text = format!(
                "copied server {} to {}; its secrets are to be given again",
                plain::line(&from),
                plain::line(&to)
            );
            Ok(report(made, true, json!({ "from": from, "to": to }), text))
        }
        ServerChange::Remove {
            reference: reference_text,
            yes,
        } => {
            let (bundle, name) = reference(&reference_text, "mcp")?;
            let done = removal_of(
                writing,
                ("server", &reference_text, yes),
                ask,
                |writing, yes| server_removal(writing, (bundle, name), yes),
                |gone: &ServerGone| format!("removed server {}", plain::line(&gone.name)),
            )?;
            if done.done {
                let _ = writing
                    .fs
                    .remove_file(&overlay_path(&writing.here()?, bundle, name));
            }
            Ok(done)
        }
    }
}

/// What a `server set` was told.
struct Setting<'a> {
    reference: &'a str,
    command: Option<String>,
    args: Option<Vec<String>>,
    url: Option<String>,
    env: &'a [String],
    secret_env: &'a [String],
    secret_header: &'a [String],
}

/// A server made, or the fields that are named changed: each name is joined into what the server has, and its secrets are written under the
/// tree's write lock like the change that names them.
fn server_set(
    writing: &Writing<'_>,
    set: Setting<'_>,
    values: &[String],
) -> Result<Report, ChangeError> {
    let Setting {
        reference: reference_text,
        command,
        args,
        url,
        env,
        secret_env,
        secret_header,
    } = set;
    let (bundle, name) = reference(reference_text, "mcp")?;
    let mut patch = McpPatch {
        command,
        args,
        url,
        ..McpPatch::default()
    };
    // A named field changes that field alone: what the server has is kept, and the names given are joined into it.
    let app = writing.here()?;
    let stored = match writing
        .fs
        .read(&app.join(format!("{}/mcp/{name}.yaml", bundle_path(bundle))))
    {
        Ok(bytes) => Some(
            parse_edited(&String::from_utf8_lossy(&bytes)).map_err(|why| {
                refused(format!("{reference_text}: its file cannot be read ({why})"))
            })?,
        ),
        Err(_) => None,
    };
    let mut plain_env: BTreeMap<String, String> =
        stored.as_ref().map(|s| s.env.clone()).unwrap_or_default();
    for pair in env {
        match pair.split_once('=') {
            Some((key, value)) if !key.is_empty() => {
                plain_env.insert(key.to_string(), value.to_string());
            }
            _ => {
                return Err(refused(format!(
                    "--env {}: say NAME=VALUE (a secret is given with --secret-env)",
                    plain::line(pair)
                )))
            }
        }
    }
    for name in secret_env {
        plain_env.insert(name.clone(), format!("{REFERENCE}env.{name}}}"));
    }
    if !env.is_empty() || !secret_env.is_empty() {
        patch.env = Some(plain_env);
    }
    if !secret_header.is_empty() {
        let mut headers = stored.map(|s| s.headers).unwrap_or_default();
        headers.extend(
            secret_header
                .iter()
                .map(|n| (n.clone(), format!("{REFERENCE}headers.{n}}}"))),
        );
        patch.headers = Some(headers);
    }
    let planned =
        writing.planned(|library, flags| library.mcp_set(flags, reference_text, &patch))?;
    // The secrets go first, into the file that only the person can read, under the tree's write lock like the change that names them;
    // if that is refused the file is as it was.
    let overlay = overlay_path(&planned.app, bundle, name);
    let given: Vec<(String, String)> = [("env", &secret_env), ("headers", &secret_header)]
        .into_iter()
        .flat_map(|(map, names)| names.iter().map(move |n| format!("{map}.{n}")))
        .zip(values.iter().cloned())
        .collect();
    let put = || -> Result<Box<dyn FnOnce() + '_>, ChangeError> {
        let held = secrets_held(writing, (&planned.app, bundle), &overlay)?;
        keep_secrets(writing, &overlay, held.as_deref(), &given)?;
        writing.moments.at(crate::change::apply::Moment::Secrets);
        let overlay = overlay.clone();
        Ok(Box::new(move || {
            restore(writing, &overlay, held.as_deref());
        }))
    };
    let beside = Beside { put: &put };
    let beside = (!given.is_empty()).then_some(&beside);
    let made = match (planned.shaped, beside) {
        (Some(shaped), beside) => writing.make_beside(
            &planned.app,
            &shaped,
            planned.value,
            planned.notices,
            beside,
        ),
        (None, Some(beside)) => {
            writing.alone_beside(&planned.app, planned.value, planned.notices, beside)
        }
        (None, None) => Ok(Made {
            value: planned.value,
            notices: planned.notices,
            changed: Vec::new(),
            tree: planned.app.clone(),
        }),
    }?;
    let text = format!("set server {}", plain::line(name));
    let result = json_of(&made.value);
    Ok(report(made, true, result, text))
}

/// The plan of a server's removal: its file taken away; made only if it is told to go.
fn server_removal(
    writing: &Writing<'_>,
    (bundle, name): (&str, &str),
    yes: bool,
) -> Result<Planned<Removal<ServerGone>>, ChangeError> {
    let app = writing.here()?;
    // The file of its secrets is taken away with it: not through a link that a project brought.
    super::secrets::clear(writing, &app, bundle)?;
    let path = format!("{}/mcp/{name}.yaml", bundle_path(bundle));
    let bytes = writing
        .fs
        .read(&app.join(&path))
        .map_err(|_| refused(format!("{bundle}#mcp/{name}: there is no such server")))?;
    let shaped = Shaped {
        lands: Lands::Content,
        steps: vec![Step::Trash {
            path: path.clone(),
            bases: vec![Base {
                path,
                oid: content_id(&bytes),
            }],
        }],
    };
    let value = match yes {
        true => Removal::Done(ServerGone {
            status: "deleted".to_string(),
            bundle: bundle.to_string(),
            name: name.to_string(),
        }),
        false => Removal::Preview(Preview::of(
            format!("server \"{name}\" of bundle \"{bundle}\" and its secrets file"),
            Vec::new(),
            format!("ctxloom-next server remove {bundle}#mcp/{name} --yes"),
        )),
    };
    Ok(Planned {
        value,
        notices: Vec::new(),
        shaped: Some(shaped),
        app,
    })
}

/// Where a server's secrets are kept: `secrets/<bundle>/<server>.yaml` of the library's folder, untracked.
fn overlay_path(app: &Path, bundle: &str, server: &str) -> std::path::PathBuf {
    app.join("secrets")
        .join(bundle)
        .join(format!("{server}.yaml"))
}

/// The values given, merged into the file of the server's secrets, which only the person can read.
fn keep_secrets(
    writing: &Writing<'_>,
    path: &Path,
    held: Option<&[u8]>,
    given: &[(String, String)],
) -> Result<(), ChangeError> {
    let failed = |why: std::io::Error| ChangeError::Failed {
        path: path.display().to_string(),
        why: why.to_string(),
    };
    // A file that is not empty and does not read is left as it is: writing the new value over it would lose all the others.
    let mut overlay = match held {
        None => BTreeMap::new(),
        Some(bytes) => read_overlay(&String::from_utf8_lossy(bytes)).ok_or_else(|| {
            refused(format!(
                "{}: the secrets file does not read, so no secret is written to it; mend or remove it",
                path.display()
            ))
        })?,
    };
    overlay.extend(given.iter().cloned());
    if let Some(dir) = path.parent() {
        writing
            .fs
            .create_dir_all(dir, os::Mode::from_bits(0o700))
            .map_err(failed)?;
    }
    writing
        .fs
        .write_atomic(
            path,
            overlay_text(&overlay).as_bytes(),
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        )
        .map_err(failed)
}

/// The secrets file as it is now, read under the lock: none where there is none. A link on the way to it, or at it, is refused: what
/// is written there would go where the link leads, which may be a folder that is committed and exported, and is not hers to say.
fn secrets_held(
    writing: &Writing<'_>,
    (app, bundle): (&Path, &str),
    overlay: &Path,
) -> Result<Option<Vec<u8>>, ChangeError> {
    // The folders on the way: the one function that every command of secrets asks.
    super::secrets::clear(writing, app, bundle)?;
    if writing
        .fs
        .symlink_metadata(overlay)
        .is_ok_and(|meta| meta.kind == file_system::Kind::Symlink)
    {
        return Err(refused(format!(
            "{}: a link, so no secret is written there; make it a file of its own",
            plain::line(&overlay.display().to_string())
        )));
    }
    match writing.fs.read(overlay) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ChangeError::Failed {
            path: overlay.display().to_string(),
            why: e.to_string(),
        }),
    }
}

/// The secrets' file as it was before: a change that was refused leaves no secret that nothing names.
fn restore(writing: &Writing<'_>, path: &Path, held: Option<&[u8]>) {
    let _ = match held {
        Some(bytes) => writing.fs.write_atomic(
            path,
            bytes,
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        ),
        None => writing.fs.remove_file(path),
    };
}

/// The program and the model of a role: what a distilling asks, as the role says it.
fn program_of(writing: &Writing<'_>, role: &str) -> Result<(String, String), ChangeError> {
    let rows = writing
        .libraries
        .rows(writing.folder, writing.home)
        .map_err(|e| refused(format!("{e:?}")))?;
    let row = rows.iter().find(|row| row.name == role).ok_or_else(|| {
        refused(format!(
            "{role}: there is no such role to ask; say which one distils with --role"
        ))
    })?;
    let model = row
        .engines
        .get(&row.engine)
        .and_then(|block| block.get("model"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    Ok((row.engine.clone(), model.to_string()))
}

/// `distill`: the shorter form of an item, made again by a model that is asked once. By hand only: this is the one place a model is
/// asked. The form is written only if the text is still what the model was shown, and only as the item's own `.distilled.md`.
pub(super) fn distill(
    writing: &Writing<'_>,
    kind: library_application::ItemKind,
    (reference, force, role): (&str, bool, &str),
) -> Result<Report, ChangeError> {
    use library_application::DistillAsk;
    let first = writing
        .planned(|library, flags| library.item_distill_ask(flags, kind, reference, force))?;
    let ask = match first.value {
        DistillAsk::Done(done) => {
            let text = format!(
                "{}: {}; no model was asked",
                plain::line(reference),
                done.status
            );
            let made = Made {
                value: (),
                notices: first.notices,
                changed: Vec::new(),
                tree: first.app,
            };
            return Ok(report(made, true, json!({ "status": done.status }), text));
        }
        DistillAsk::Model(ask) => ask,
    };
    let (program, model) = program_of(writing, role)?;
    let answer = writing
        .models
        .ask(&program, &model, &ask.request)
        .map_err(|why| {
            refused(format!(
                "the model could not be asked ({why}); nothing was written"
            ))
        })?;
    let made = writing.change(|library, flags| {
        library.item_distilled(flags, kind, reference, (&ask.digest, &answer))
    })?;
    let text = format!("{}: {}", plain::line(reference), made.value.status);
    let result = json!({ "status": made.value.status, "path": made.value.path });
    Ok(report(made, true, result, text))
}
