//! What a use case planned, as the steps that make it: each one atomic operation of `content-fs`, with the ids of the files it
//! reads and writes. Pure: no file is touched here.
//!
//! The use cases of `library-application` plan against recording ports ([`library_application::write::recording::Planned`]); what
//! they planned is one change to one tree, or it is refused: a command that changes more than it was told to is a fault, never made.
//! The exceptions are the ones the old program had (T28): the paths of one item taken away together (its text and its distilled
//! form), which are a sequence of trashes that is made whole, or made good at the next use, from the intent.

use ctxloom_ports::{Base, Change, Operation, Put, Scope};
use library_application::write::recording::Planned;

use super::error::ChangeError;

/// Where a bundle's directory is in its tree.
pub const BUNDLES: &str = "content/bundles/v2";

/// The configuration file's path in its tree.
pub const CONFIG: &str = "config.yaml";

/// The content id of `bytes`: what a plan reads, and what a write says it writes.
pub fn content_id(bytes: &[u8]) -> String {
    library::sha256::hex(bytes)
}

/// Which tree a change lands in: the project's content, or the configuration of one scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lands {
    Content,
    Layer(Scope),
}

/// One step: an atomic operation on a tree, each path below the tree's `.ctxloom`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// One file written whole, over the file whose id was read (empty: over none).
    Replace {
        path: String,
        bytes: Vec<u8>,
        executable: bool,
        base_oid: String,
    },
    /// One new directory, with its files below it.
    Create { path: String, files: Vec<Put> },
    /// One path taken away, with every file at or under it as it was read.
    Trash { path: String, bases: Vec<Base> },
}

/// A file a change touches: its path below the tree, its id before (empty: none) and after (empty: none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touch {
    pub file: String,
    pub before: String,
    pub after: String,
}

/// A planned change, shaped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shaped {
    pub lands: Lands,
    pub steps: Vec<Step>,
}

impl Step {
    /// The operation that makes it.
    pub fn operation(&self) -> Operation {
        match self {
            Step::Replace {
                path,
                bytes,
                executable,
                base_oid,
            } => Operation::Replace {
                put: Put {
                    path: path.clone(),
                    bytes: bytes.clone(),
                    executable: *executable,
                },
                base_oid: base_oid.clone(),
                new_oid: content_id(bytes),
            },
            Step::Create { path, files } => Operation::CreateDir {
                path: path.clone(),
                files: files.clone(),
            },
            Step::Trash { path, bases } => Operation::Trash {
                path: path.clone(),
                bases: Some(bases.clone()),
            },
        }
    }

    /// The files it touches, with their ids before and after.
    pub fn touches(&self) -> Vec<Touch> {
        match self {
            Step::Replace {
                path,
                bytes,
                base_oid,
                ..
            } => vec![Touch {
                file: path.clone(),
                before: base_oid.clone(),
                after: content_id(bytes),
            }],
            Step::Create { path, files } => files
                .iter()
                .map(|put| Touch {
                    file: join(path, &put.path),
                    before: String::new(),
                    after: content_id(&put.bytes),
                })
                .collect(),
            Step::Trash { bases, .. } => bases
                .iter()
                .map(|base| Touch {
                    file: base.path.clone(),
                    before: base.oid.clone(),
                    after: String::new(),
                })
                .collect(),
        }
    }
}

impl Shaped {
    /// Every file the change touches, in the order of its steps, one entry for each file: what it was before the first step that
    /// touches it and what it is after the last (a file that is taken away and made again is one entry).
    pub fn touches(&self) -> Vec<Touch> {
        let mut found: Vec<Touch> = Vec::new();
        for touch in self.steps.iter().flat_map(Step::touches) {
            match found.iter_mut().find(|t| t.file == touch.file) {
                Some(there) => there.after = touch.after,
                None => found.push(touch),
            }
        }
        found
    }
}

fn join(dir: &str, path: &str) -> String {
    match dir.is_empty() {
        true => path.to_string(),
        false => format!("{dir}/{path}"),
    }
}

/// A bundle's directory in its tree.
pub fn bundle_path(bundle: &str) -> String {
    format!("{BUNDLES}/{bundle}")
}

/// What `planned` (a use case's recorded writes, in order) is: none when it writes nothing, else the one change that it is.
pub fn shape(mut planned: Vec<Planned>) -> Result<Option<Shaped>, ChangeError> {
    let one = match planned.len() {
        0 => return Ok(None),
        1 => planned.remove(0),
        _ => {
            return Err(ChangeError::MoreThanOne {
                paths: planned.iter().flat_map(paths_of).collect(),
            })
        }
    };
    let shaped = |lands, steps| Ok(Some(Shaped { lands, steps }));
    match &one {
        Planned::Layer {
            scope,
            text,
            base_oid,
        } => shaped(
            Lands::Layer(*scope),
            vec![Step::Replace {
                path: CONFIG.to_string(),
                bytes: text.as_bytes().to_vec(),
                executable: false,
                base_oid: base_oid.clone(),
            }],
        ),
        Planned::NewBundle { bundle, files } => shaped(
            Lands::Content,
            vec![Step::Create {
                path: bundle_path(bundle),
                files: files.clone(),
            }],
        ),
        Planned::BundleGone { bundle, bases } => shaped(
            Lands::Content,
            vec![Step::Trash {
                path: bundle_path(bundle),
                bases: under_bundle(bundle, bases, ""),
            }],
        ),
        Planned::Changed {
            bundle,
            changes,
            bases,
        } => match changed(bundle, changes, bases)? {
            Some(steps) => shaped(Lands::Content, steps),
            None => Ok(None),
        },
        // What the other kinds of plan are (a bundle moved, a scaffold, a tree outside) is no change of these commands.
        Planned::MovedInto { .. }
        | Planned::TreeFiles { .. }
        | Planned::NewTree { .. }
        | Planned::Outside { .. } => Err(ChangeError::MoreThanOne {
            paths: paths_of(&one),
        }),
    }
}

/// The steps of changes to an existing bundle: one file written or taken away, several written into one new directory (a skill), or
/// the several paths of one item taken away.
fn changed(
    bundle: &str,
    changes: &[Change],
    bases: &[Base],
) -> Result<Option<Vec<Step>>, ChangeError> {
    let in_bundle = |path: &str| format!("{}/{path}", bundle_path(bundle));
    match changes {
        [] => Ok(None),
        [Change::Write(put)] => Ok(Some(vec![Step::Replace {
            path: in_bundle(&put.path),
            bytes: put.bytes.clone(),
            executable: put.executable,
            base_oid: base_of(bases, &put.path),
        }])),
        several if several.iter().all(is_removal) && one_item(several) => Ok(Some(
            several
                .iter()
                .map(|change| {
                    let path = change_path(change);
                    Step::Trash {
                        bases: under_bundle(bundle, bases, &path),
                        path: in_bundle(&path),
                    }
                })
                .collect(),
        )),
        several => {
            let writes: Option<Vec<&Put>> = several
                .iter()
                .map(|change| match change {
                    Change::Write(put) => Some(put),
                    _ => None,
                })
                .collect();
            let common = writes.as_ref().and_then(|puts| {
                let dir = puts.first()?.path.rsplit_once('/')?.0.to_string();
                let under = format!("{dir}/");
                puts.iter()
                    .all(|put| put.path.starts_with(&under))
                    .then_some(dir)
            });
            match (writes, common) {
                (Some(puts), Some(dir)) if under_bundle(bundle, bases, &dir).is_empty() => {
                    Ok(Some(vec![Step::Create {
                        path: in_bundle(&dir),
                        files: puts
                            .iter()
                            .map(|put| Put {
                                path: put.path[dir.len() + 1..].to_string(),
                                ..(*put).clone()
                            })
                            .collect(),
                    }]))
                }
                _ => Err(ChangeError::MoreThanOne {
                    paths: several.iter().map(change_path).collect(),
                }),
            }
        }
    }
}

fn is_removal(change: &Change) -> bool {
    !matches!(change, Change::Write(_))
}

/// The files at or under `dir` of the bundle (each path below the bundle), each path below the tree; `""` is all of them.
fn under_bundle(bundle: &str, bases: &[Base], dir: &str) -> Vec<Base> {
    let dir = dir.trim_end_matches('/');
    let under = format!("{dir}/");
    bases
        .iter()
        .filter(|base| dir.is_empty() || base.path == dir || base.path.starts_with(&under))
        .map(|base| Base {
            path: format!("{}/{}", bundle_path(bundle), base.path),
            oid: base.oid.clone(),
        })
        .collect()
}

/// The content id the plan read at `path` among `bases`; empty when it read none there.
fn base_of(bases: &[Base], path: &str) -> String {
    bases
        .iter()
        .find(|base| base.path == path)
        .map(|base| base.oid.clone())
        .unwrap_or_default()
}

/// Whether `changes` are one item's paths: its file and its distilled form (`<dir>/<name>.md` beside `<dir>/<name>.distilled.md`).
fn one_item(changes: &[Change]) -> bool {
    let item = |change: &Change| {
        let path = change_path(change);
        match path.strip_suffix(".distilled.md") {
            Some(stem) => format!("{stem}.md"),
            None => path,
        }
    };
    let first = changes.first().map(item);
    changes.iter().all(|change| Some(item(change)) == first)
}

fn change_path(change: &Change) -> String {
    match change {
        Change::Write(put) => put.path.clone(),
        Change::Remove { path } | Change::RemoveDir { path } => path.clone(),
    }
}

/// The files a planned write names, below its bundle (a layer's file, its own name).
fn paths_of(planned: &Planned) -> Vec<String> {
    match planned {
        Planned::Layer { .. } => vec![CONFIG.to_string()],
        Planned::NewBundle { files, .. } => files.iter().map(|put| put.path.clone()).collect(),
        Planned::BundleGone { bundle, .. } | Planned::MovedInto { bundle, .. } => {
            vec![bundle.clone()]
        }
        Planned::Changed { changes, .. } => changes.iter().map(change_path).collect(),
        Planned::Outside { dir, .. } => vec![dir.clone()],
        Planned::TreeFiles { files, .. } | Planned::NewTree { files } => {
            files.iter().map(|put| put.path.clone()).collect()
        }
    }
}

#[cfg(test)]
#[path = "shape.test.rs"]
mod tests;
