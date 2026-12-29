//! A bundle that travels: `export`, `import` and `move`. What is written, recorded and said before something is lost is the change's own
//! ([`Writing`], [`removal_with`]); this module only decides what a bundle is that comes from outside, and what is whole.
//!
//! An archive is somebody else's data. [`vet`] is the one door that its bytes pass: nothing is written before it has said yes to every
//! file, and what it refuses it names.
//!
//! The rights of a bundle's files are the skills' metadata's: an archive says which of its files are executable, and one that says so of a
//! file that the metadata does not declare is refused by name, as is any mode bit but that one (the library drops them; here they never
//! get so far). A secret never travels: a server's file holds only the name of its secret, and the secrets file stands outside the bundle.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ctxloom_ports::{Base, Put};
use library::write::archive::{self, Entry, Limits};
use library_application::write::views::{Preview, Removal};
use serde::Serialize;
use serde_json::{json, Value};
use surface_ports::{Command as SurfaceCommand, Hook, Inputs, McpServer, Skill, SkillFile};
use worker_cli::plain;

use super::super::shape::{bundle_path, content_id, Lands, Shaped, Step};
use super::super::work::{Made, Planned, Writing};
use super::more::{may_be_made, refused, tree_of};
use super::{json_of, removal_with, report, Ask, Report, Words};
use crate::change::error::ChangeError;

/// The most files an archive of a bundle may hold. A bundle is some fragments, commands, skills and servers: a thousand files is far
/// more than any is, and a tree of tens of thousands is an attack on the disk or on the memory of whoever takes it in.
pub const MAX_ENTRIES: usize = 1000;

/// The most bytes an archive may hold once unpacked, counted as they are unpacked (what the archive says of its sizes is not believed). Texts
/// that agents read are small, and a skill's script is not a data set; thirty mebibytes is the limit that skills have had.
pub const MAX_BYTES: u64 = 30 * 1024 * 1024;

/// The longest archive file that is read at all: a zip of a bundle that holds [`MAX_BYTES`] of text deflates to less, and one of stored
/// entries is as large as what it holds; the double leaves room for the archive's own headers.
pub const MAX_ARCHIVE: u64 = 2 * MAX_BYTES;

/// The longest path of a file in a bundle, in bytes: paths of more than this are made to be a problem for a file system or for a reader.
pub const MAX_PATH: usize = 255;

/// A bundle that came out of an archive that was vetted.
pub struct Vetted {
    pub name: String,
    pub files: Vec<Put>,
    pub bundle: library::model::Bundle,
}

fn refused_archive(why: String) -> ChangeError {
    ChangeError::ArchiveRefused { why }
}

/// The paths of `files` and of every folder above them, as `lower case -> the spellings`: two spellings of one lower-case path are two
/// names that differ only by case, which a case-folding file system makes one.
fn case_clash(paths: &[&str]) -> Option<(String, String)> {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for path in paths {
        let mut at = String::new();
        for part in path.split('/') {
            if !at.is_empty() {
                at.push('/');
            }
            at.push_str(part);
            let lower = at.to_lowercase();
            match seen.get(&lower) {
                Some(first) if *first != at => return Some((first.clone(), at)),
                Some(_) => {}
                None => {
                    seen.insert(lower, at.clone());
                }
            }
        }
    }
    None
}

/// The bundle that `bytes` hold, if it is one that may be taken in: or why not, naming what. Nothing is written.
pub fn vet(bytes: &[u8]) -> Result<Vetted, ChangeError> {
    let limits = Limits {
        max_entries: MAX_ENTRIES,
        max_total_bytes: MAX_BYTES,
    };
    let unpacked =
        archive::unpack(bytes, &limits).map_err(|e| refused_archive(crate::messages::say(&e)))?;
    let name = unpacked.top.clone();
    may_be_made(&name)?;
    // A bundle of ctxloom's own name would hide it, with no word: a copy of it in the project (`bundle copy`) is the way.
    if library::builtin::files(&name).is_some() {
        return Err(ChangeError::BuiltIn { name });
    }
    if let Some(long) = unpacked.entries.iter().find(|e| e.path.len() > MAX_PATH) {
        return Err(ChangeError::ArchiveBadPath {
            path: plain::line(&long.path),
            why: format!("longer than {MAX_PATH} bytes"),
        });
    }
    // What `content-fs` asks of a path when it writes, asked here, before the old bundle is taken away to make room.
    if let Some(bad) = unpacked
        .entries
        .iter()
        .find(|e| !ctxloom_ports::is_plain_relative(&e.path) || e.path.contains('\0'))
    {
        return Err(ChangeError::ArchiveBadPath {
            path: plain::line(&bad.path),
            why: "a name that cannot be written on every file system (a device name, a trailing dot or space, a colon, an empty part)"
                .to_string(),
        });
    }
    let paths: Vec<&str> = unpacked.entries.iter().map(|e| e.path.as_str()).collect();
    if let Some((first, second)) = case_clash(&paths) {
        return Err(ChangeError::ArchiveCase {
            first: plain::line(&first),
            second: plain::line(&second),
        });
    }
    if let Some(stray) = unpacked
        .entries
        .iter()
        .find(|e| !belongs_to_a_bundle(&e.path))
    {
        return Err(ChangeError::ArchiveBadPath {
            path: plain::line(&stray.path),
            why: "a bundle holds bundle.yaml and the folders of its items, and no hidden name but a skill's .meta.yaml".to_string(),
        });
    }
    let held: library::tree::Files = unpacked
        .entries
        .iter()
        .map(|e| (e.path.clone(), e.bytes.clone()))
        .collect();
    if !held.contains_key("bundle.yaml") {
        return Err(refused_archive(format!(
            "{name}: it holds no bundle.yaml, so it is no bundle"
        )));
    }
    let declared = library::write::skill::declared_executables(&held);
    if let Some(undeclared) = unpacked
        .entries
        .iter()
        .find(|e| e.executable && !declared.contains(&e.path))
    {
        return Err(ChangeError::ArchiveRights {
            file: plain::line(&undeclared.path),
        });
    }
    let bundle = library::tree::read_tree(&name, &held)
        .map_err(|e| refused_archive(format!("{name}: it does not read as a bundle ({e})")))?;
    let files = unpacked
        .entries
        .into_iter()
        .map(|Entry { path, bytes, .. }| Put {
            executable: declared.contains(&path),
            path,
            bytes,
        })
        .collect();
    Ok(Vetted {
        name,
        files,
        bundle,
    })
}

/// The folders of a bundle that hold its items.
const BUNDLE_FOLDERS: [&str; 6] = [
    "fragments",
    "commands",
    "mcp",
    "profiles",
    "skills",
    "hooks",
];

/// Whether an archive's path is a file of a bundle: `bundle.yaml`, or below one of its folders; no part of it begins with a dot, but a
/// skill's `.meta.yaml` at the end.
fn belongs_to_a_bundle(path: &str) -> bool {
    if path == library::tree::MANIFEST {
        return true;
    }
    let parts: Vec<&str> = path.split('/').collect();
    let Some((last, folders)) = parts.split_last() else {
        return false;
    };
    let hidden = |part: &&str| part.starts_with('.');
    parts.len() > 1
        && BUNDLE_FOLDERS.contains(&parts[0])
        && !folders.iter().any(hidden)
        && (!hidden(last) || *last == library::tree::SKILL_META)
}

/// What a server's file names as its secrets, by server: the names, never a value.
pub fn secrets_needed(bundle: &library::model::Bundle) -> BTreeMap<String, Vec<String>> {
    let names = |map: &BTreeMap<String, String>| -> Vec<String> {
        map.values()
            .filter_map(|v| {
                v.strip_prefix(library::mcp_secrets::REFERENCE)
                    .and_then(|r| r.strip_suffix('}'))
                    .map(str::to_owned)
            })
            .collect()
    };
    bundle
        .mcp
        .iter()
        .map(|(name, server)| {
            (
                name.clone(),
                [names(&server.env), names(&server.headers)].concat(),
            )
        })
        .filter(|(_, needed)| !needed.is_empty())
        .collect()
}

/// What the bundle would have an agent run, as the lists that a launch hands the program: by the same lines as `project trust` shows.
pub fn runs_of(
    bundle: &library::model::Bundle,
    name: &str,
    program: &dyn engine_ports::Engine,
) -> Vec<String> {
    let mut inputs = Inputs::default();
    for (command, body) in &bundle.commands {
        inputs.commands.push(SurfaceCommand {
            name: format!("{name}/{command}"),
            description: body.description.clone(),
            body: body.body.content.clone(),
        });
    }
    for (skill, package) in &bundle.skills {
        inputs.skills.push(Skill {
            name: skill.clone(),
            description: String::new(),
            files: package
                .files
                .iter()
                .map(|f| SkillFile {
                    path: f.path.clone(),
                    bytes: f.bytes.clone(),
                    executable: f.executable,
                })
                .collect(),
        });
    }
    for (server, entry) in &bundle.mcp {
        if entry.served_by.is_empty() {
            inputs.mcp.push(McpServer {
                name: server.clone(),
                command: entry.command.clone(),
                args: entry.args.clone(),
                env: entry.env.clone(),
                url: entry.url.clone(),
                headers: entry.headers.clone(),
            });
        }
    }
    for hook in &bundle.hooks {
        inputs
            .hooks
            .entry(hook.event.clone())
            .or_default()
            .push(crate::brings::surface_hook(hook));
    }
    // A hook that a profile brings by itself stands in no bundle, and a role whose profile names it is given it at the launch.
    for profile in bundle.profiles.values() {
        for (moment, hooks) in profile.hooks.read().unified {
            inputs
                .hooks
                .entry(moment)
                .or_default()
                .extend(hooks.iter().map(crate::brings::surface_hook));
        }
    }
    crate::trust::brought(&inputs, program)
}

/// The secrets that a bundle needs, as lines for a person: which server, which name, and where it is given.
fn secret_lines(needed: &BTreeMap<String, Vec<String>>, bundle: &str) -> Vec<String> {
    needed
        .iter()
        .flat_map(|(server, names)| {
            names.iter().map(move |n| {
                format!(
                    "the server {} needs the secret {}, which does not travel: give it with ctxloom-next server set {bundle}#mcp/{} --secret-{}",
                    plain::line(server),
                    plain::line(n),
                    plain::line(server),
                    n.split_once('.').map_or("env", |(map, _)| if map == "headers" { "header" } else { "env" })
                )
            })
        })
        .collect()
}

/// `bundle export NAME --to DIR`: the bundle, whole, as `DIR/NAME.zip`; never over a file that is there. A secret is no part of it.
pub(super) fn export(writing: &Writing<'_>, name: &str, to: &str) -> Result<Report, ChangeError> {
    if to.is_empty() {
        return Err(refused(
            "say where it goes: ctxloom-next bundle export NAME --to DIRECTORY",
        ));
    }
    let app = writing.here()?;
    let source = app.join(bundle_path(name));
    let mut files = Vec::new();
    tree_of(writing, &source, "", &mut files)?;
    if files.is_empty() {
        return Err(refused(format!(
            "{name}: there is no such bundle in the project to export"
        )));
    }
    let entries: Vec<Entry> = files
        .iter()
        .map(|f| Entry {
            path: f.path.clone(),
            bytes: f.bytes.clone(),
            executable: f.executable,
        })
        .collect();
    let packed =
        archive::pack(name, &entries).map_err(|e| refused_archive(crate::messages::say(&e)))?;
    // What goes out is what comes in: the archive is read by the same door before it is let go.
    vet(&packed)?;
    let dest = Path::new(to).join(format!("{name}.zip"));
    if writing.fs.exists(&dest).unwrap_or(false) {
        return Err(ChangeError::Exists {
            path: dest.display().to_string(),
        });
    }
    writing
        .fs
        .create_dir_all(Path::new(to), os::Mode::DIR)
        .map_err(|e| ChangeError::Failed {
            path: to.to_string(),
            why: e.to_string(),
        })?;
    let held: library::tree::Files = files
        .iter()
        .map(|f| (f.path.clone(), f.bytes.clone()))
        .collect();
    let needed = library::tree::read_tree(name, &held)
        .map(|b| secrets_needed(&b))
        .unwrap_or_default();
    let part = Path::new(to).join(format!(".{name}.zip.part"));
    writing
        .fs
        .write_atomic(&part, &packed, file_system::Perms::Exact(os::Mode::FILE))
        .and_then(|()| writing.fs.rename_noreplace(&part, &dest))
        .map_err(|e| ChangeError::Failed {
            path: dest.display().to_string(),
            why: e.to_string(),
        })?;
    let lines = secret_lines(&needed, name);
    let made = Made {
        value: (),
        notices: lines.clone(),
        changed: Vec::new(),
        tree: app,
    };
    let text = format!(
        "exported bundle {} to {} ({} files)",
        plain::line(name),
        plain::line(&dest.display().to_string()),
        files.len()
    );
    let result = json!({
        "name": name,
        "archive": dest.display().to_string(),
        "files": files.len(),
        "secrets_missing": needed,
    });
    Ok(report(made, true, result, text))
}

#[derive(Serialize)]
struct Taken {
    status: String,
    name: String,
    files: usize,
}

/// The dependents and the files of a bundle that is there, as a preview of what going away costs: by the library's own question.
fn preview_of(writing: &Writing<'_>, name: &str) -> Result<Planned<Removal<Value>>, ChangeError> {
    let first = writing.planned(|library, flags| library.bundle_remove(flags, name, false))?;
    let value = match first.value {
        Removal::Preview(preview) => Removal::Preview(preview),
        Removal::Done(done) => Removal::Done(json_of(&done)),
    };
    Ok(Planned {
        value,
        notices: first.notices,
        shaped: None,
        app: first.app,
    })
}

/// The files of a bundle of the project as bases to be taken away: each path below the tree.
fn bases_of(name: &str, files: &[Put]) -> Vec<Base> {
    files
        .iter()
        .map(|f| Base {
            path: format!("{}/{}", bundle_path(name), f.path),
            oid: content_id(&f.bytes),
        })
        .collect()
}

/// What an import says before the word: what the bundle would have an agent run, and the secrets that it needs and does not bring.
fn shown_of(name: &str, runs: &[String], needed: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut shown: Vec<String> = Vec::new();
    if !runs.is_empty() {
        shown.push(format!(
            "bundle {} would bring, for an agent to run:",
            plain::line(name)
        ));
        shown.extend(runs.iter().map(|l| plain::line(l)));
    }
    shown.extend(secret_lines(needed, name));
    shown
}

/// The archive at `path`, read within the bound, and vetted.
fn read_vetted(writing: &Writing<'_>, archive_path: &str) -> Result<Vetted, ChangeError> {
    let size = writing
        .fs
        .metadata(Path::new(archive_path))
        .map(|m| m.len)
        .map_err(|e| ChangeError::Failed {
            path: archive_path.to_string(),
            why: e.to_string(),
        })?;
    if size > MAX_ARCHIVE {
        return Err(refused_archive(format!(
            "{} is {size} bytes, and no archive of a bundle is more than {MAX_ARCHIVE}",
            plain::line(archive_path)
        )));
    }
    let bytes = writing
        .fs
        .read(Path::new(archive_path))
        .map_err(|e| ChangeError::Failed {
            path: archive_path.to_string(),
            why: e.to_string(),
        })?;
    vet(&bytes)
}

/// `bundle import ARCHIVE [--force] [--yes]`: the archive is vetted whole, what it would run is shown, and the bundle is put in the project
/// as one change; over a bundle that is there only with `--force`, and then what would be lost is said first and it goes only with the word.
pub(super) fn import(
    writing: &Writing<'_>,
    (archive_path, force, yes): (&str, bool, bool),
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    let vetted = read_vetted(writing, archive_path)?;
    let name = vetted.name.clone();
    let app = writing.here()?;
    let there = writing
        .fs
        .exists(&app.join(bundle_path(&name)))
        .unwrap_or(false);
    if there && !force {
        return Err(ChangeError::ImportExists {
            name: name.clone(),
            apply: format!("ctxloom-next bundle import {archive_path} --force"),
        });
    }
    let runs = runs_of(&vetted.bundle, &name, writing.libraries.program());
    let needed = secrets_needed(&vetted.bundle);
    // What the project already holds for a bundle of this name would go to this one's servers: said, and it goes only with the word.
    let inherited =
        super::secrets::inherited(&super::secrets::held(writing, &app, &name)?, &vetted.bundle);
    let mut shown = shown_of(&name, &runs, &needed);
    shown.extend(inherited.iter().map(|l| plain::line(l)));
    let files = vetted.files.len();
    let create = Step::Create {
        path: bundle_path(&name),
        files: vetted.files.clone(),
    };
    let result =
        json!({ "name": name, "files": files, "would_run": runs, "secrets_missing": needed });
    // The bundle is brought in at the person's word when it would run anything, or replaces what is there.
    let needs_word = there || !runs.is_empty() || !inherited.is_empty();
    if !needs_word {
        let made = writing.make(
            &app,
            &Shaped {
                lands: Lands::Content,
                steps: vec![create],
            },
            (),
            shown.clone(),
        )?;
        let text = format!("imported bundle {} ({files} files)", plain::line(&name));
        return Ok(report(made, true, result, text));
    }
    let coming = Coming {
        name: &name,
        archive: archive_path,
        there,
        yes,
        files,
        shown,
        create,
        app,
    };
    import_with_word(writing, &coming, ask, result)
}

/// An import that goes only with the person's word.
struct Coming<'a> {
    name: &'a str,
    archive: &'a str,
    there: bool,
    yes: bool,
    files: usize,
    shown: Vec<String>,
    create: Step,
    app: std::path::PathBuf,
}

/// The word, asked for: what would be lost and what would run is said, and the bundle comes in only when told to.
fn import_with_word(
    writing: &Writing<'_>,
    coming: &Coming<'_>,
    ask: Ask<'_>,
    result: Value,
) -> Result<Report, ChangeError> {
    let Coming {
        name,
        archive: archive_path,
        there,
        yes,
        files,
        shown,
        create,
        app,
    } = coming;
    let (name, there, yes, files) = (*name, *there, *yes, *files);
    let existing = if there {
        let mut old = Vec::new();
        tree_of(writing, &app.join(bundle_path(name)), "", &mut old)?;
        old
    } else {
        Vec::new()
    };
    let done = Taken {
        status: "imported".to_string(),
        name: name.to_string(),
        files,
    };
    let apply_words = Words {
        apply: if there {
            format!("ctxloom-next bundle import {archive_path} --force --yes")
        } else {
            format!("ctxloom-next bundle import {archive_path} --yes")
        },
        verb: if there { "replace" } else { "bring in" },
        done: "changed",
    };
    let mut report_of = removal_with(
        writing,
        ("bundle", name, yes),
        &apply_words,
        ask,
        |writing, go| {
            let mut planned = match there {
                true => preview_of(writing, name)?,
                false => Planned {
                    value: Removal::Preview(Preview::of(
                        format!(
                            "bundle \"{name}\" brought in from {}",
                            plain::line(archive_path)
                        ),
                        Vec::new(),
                        apply_words.apply.clone(),
                    )),
                    notices: Vec::new(),
                    shaped: None,
                    app: app.clone(),
                },
            };
            if go {
                let mut steps = Vec::new();
                if there {
                    steps.push(Step::Trash {
                        path: bundle_path(name),
                        bases: bases_of(name, &existing),
                    });
                }
                steps.push(create.clone());
                planned.shaped = Some(Shaped {
                    lands: Lands::Content,
                    steps,
                });
                planned.value = Removal::Done(json_of(&done));
            } else if let Removal::Preview(preview) = &mut planned.value {
                preview.detail.extend(shown.iter().cloned());
            }
            Ok(planned)
        },
        &|_| Ok(()),
        |_| format!("imported bundle {} ({files} files)", plain::line(name)),
    )?;
    if report_of.done_flag() {
        report_of.add_notices(shown.clone());
    }
    Ok(report_of.with_result(result))
}

/// Whether the files of two trees are the same, byte for byte, by path.
fn same_files(a: &[Put], b: &[Put]) -> bool {
    let id = |files: &[Put]| -> BTreeSet<(String, String, bool)> {
        files
            .iter()
            .map(|f| (f.path.clone(), content_id(&f.bytes), f.executable))
            .collect()
    };
    id(a) == id(b)
}

/// The library that a bundle moves into: the `.ctxloom` of another project that has one and holds no bundle of that name.
fn target_of(
    writing: &Writing<'_>,
    (name, to): (&str, &str),
    app: &Path,
) -> Result<std::path::PathBuf, ChangeError> {
    let there = Path::new(to).join(".ctxloom");
    let canon = |p: &Path| {
        writing
            .fs
            .canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
    };
    if !writing.fs.exists(&there).unwrap_or(false) {
        return Err(refused(format!(
            "{to} has no .ctxloom: a bundle is moved into a project that has a library, and this makes none"
        )));
    }
    if canon(&there) == canon(app) {
        return Err(refused(format!(
            "{name} is in {to} already: a move goes to another project"
        )));
    }
    if writing
        .fs
        .exists(&there.join(bundle_path(name)))
        .unwrap_or(false)
    {
        return Err(ChangeError::Exists {
            path: there.join(bundle_path(name)).display().to_string(),
        });
    }
    Ok(there)
}

/// `bundle move NAME --to FOLDER`: the project's own bundle goes into the library of the project at `FOLDER`, and leaves its old place only
/// when the new one is whole: it is made there first, read back and compared, and only then taken away here. A kill between the two
/// leaves both whole. It goes only with the word, which says who uses it here.
pub(super) fn move_to(
    writing: &Writing<'_>,
    (name, to, yes): (&str, &str, bool),
    ask: Ask<'_>,
) -> Result<Report, ChangeError> {
    if to.is_empty() {
        return Err(refused(
            "say where it goes: ctxloom-next bundle move NAME --to FOLDER, the folder of a project",
        ));
    }
    let app = writing.here()?;
    let mut files = Vec::new();
    tree_of(writing, &app.join(bundle_path(name)), "", &mut files)?;
    if files.is_empty() {
        return Err(refused(format!(
            "{name}: there is no such bundle in the project to move; ctxloom's own cannot be moved"
        )));
    }
    let there = target_of(writing, (name, to), &app)?;
    let words = Words {
        verb: "move out of this project",
        done: "moved",
        apply: format!("ctxloom-next bundle move {name} --to {to} --yes"),
    };
    let done = Taken {
        status: "moved".to_string(),
        name: name.to_string(),
        files: files.len(),
    };
    let lands = Shaped {
        lands: Lands::Content,
        steps: vec![Step::Create {
            path: bundle_path(name),
            files: files.clone(),
        }],
    };
    let arrive = |writing: &Writing<'_>| -> Result<(), ChangeError> {
        writing.make(&there, &lands, (), Vec::new())?;
        // Whole before anything is taken away: what is there is read back and compared with what was read here.
        let mut back = Vec::new();
        tree_of(writing, &there.join(bundle_path(name)), "", &mut back)?;
        match same_files(&files, &back) {
            true => Ok(()),
            false => Err(refused(format!(
                "{name} did not arrive whole in {to}, so it was not taken away from here; both places hold what they hold, and nothing is lost"
            ))),
        }
    };
    let mut moved = removal_with(
        writing,
        ("bundle", name, yes),
        &words,
        ask,
        |writing, go| {
            let mut planned = preview_of(writing, name)?;
            if go {
                planned.shaped = Some(Shaped {
                    lands: Lands::Content,
                    steps: vec![Step::Trash {
                        path: bundle_path(name),
                        bases: bases_of(name, &files),
                    }],
                });
                planned.value = Removal::Done(json_of(&done));
            } else if let Removal::Preview(preview) = &mut planned.value {
                preview
                    .detail
                    .push(format!("it goes to {}", plain::line(to)));
                let held = super::secrets::held(writing, &writing.here()?, name)?;
                preview
                    .detail
                    .extend(super::secrets::missing_there(&held, to));
            }
            Ok(planned)
        },
        &arrive,
        |_| format!("moved bundle {} to {}", plain::line(name), plain::line(to)),
    )?;
    if moved.done_flag() {
        super::secrets::take_away(writing, &writing.here()?, name)?;
    }
    moved = moved.with_result(json!({ "name": name, "to": to, "files": files.len() }));
    Ok(moved)
}

#[cfg(test)]
#[path = "travel.test.rs"]
mod tests;
