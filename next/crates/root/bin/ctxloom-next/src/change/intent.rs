//! What a change means to do, kept beside the files before it is done: `state/intents/<id>.json` of the tree.
//!
//! The intent holds ids and paths and never a text: the files it names, the id each had before and the id each will have after, and,
//! for a change of several steps, the steps that can be made again. It is written under the tree's write lock before the first
//! step, and removed when the change is made and told. A kill leaves it, and the next use settles it ([`settle`]): it measures what is
//! there now against the ids of the intent, makes good what the kill cut short in a sequence, and says whether the change was made.
//! A change that was not made leaves no trace; one that was made is told once, whoever finds the intent.

use std::path::{Path, PathBuf};

use ctxloom_ports::{Base, Operated, Operation};
use file_system::Fs;
use serde_json::{json, Value};

use super::apply::Making;
use super::error::ChangeError;
use super::shape::{content_id, Lands, Shaped, Step, Touch};

/// Where the intents of a tree are kept, below it.
const DIR: &str = "state/intents";

/// A change that is meant, as it is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intent {
    /// One for the change: what the daemon knows it by, so that it is told once however many tell it.
    pub id: String,
    /// The tree it is in: its `.ctxloom`.
    pub tree: String,
    pub lands: String,
    pub steps: Vec<Step>,
    pub touches: Vec<Touch>,
}

/// The word that names where a change lands.
pub fn lands_word(lands: Lands) -> &'static str {
    match lands {
        Lands::Content => "content",
        Lands::Layer(ctxloom_ports::Scope::Project) => "project",
        Lands::Layer(ctxloom_ports::Scope::Home) => "home",
    }
}

impl Intent {
    pub fn of(id: &str, tree: &Path, lands: Lands, shaped: &Shaped) -> Intent {
        Intent {
            id: id.to_string(),
            tree: tree.display().to_string(),
            lands: lands_word(lands).to_string(),
            steps: shaped.steps.clone(),
            touches: shaped.touches(),
        }
    }

    fn path(tree: &Path, id: &str) -> PathBuf {
        tree.join(DIR).join(format!("{id}.json"))
    }

    fn to_json(&self) -> Value {
        let base = |b: &Base| json!({ "path": b.path, "oid": b.oid });
        let steps: Vec<Value> = self
            .steps
            .iter()
            .map(|step| match step {
                // The bytes of a write are not the intent's: its ids are, and the staged file holds the bytes.
                Step::Replace {
                    path,
                    bytes,
                    base_oid,
                    ..
                } => json!({ "step": "replace", "path": path, "base": base_oid, "new": content_id(bytes) }),
                Step::Create { path, files } => json!({
                    "step": "create", "path": path,
                    "files": files.iter().map(|p| json!({ "path": p.path, "oid": content_id(&p.bytes) })).collect::<Vec<_>>(),
                }),
                Step::Trash { path, bases } => json!({
                    "step": "trash", "path": path, "bases": bases.iter().map(base).collect::<Vec<_>>(),
                }),
            })
            .collect();
        let touches: Vec<Value> = self
            .touches
            .iter()
            .map(|t| json!({ "file": t.file, "before": t.before, "after": t.after }))
            .collect();
        json!({ "version": 1, "id": self.id, "tree": self.tree, "lands": self.lands, "steps": steps, "touches": touches })
    }

    /// Writes the intent, whole and atomically.
    pub fn keep(&self, fs: &dyn Fs) -> Result<(), ChangeError> {
        let path = Self::path(Path::new(&self.tree), &self.id);
        let failed = |why: std::io::Error| ChangeError::Failed {
            path: path.display().to_string(),
            why: why.to_string(),
        };
        if let Some(dir) = path.parent() {
            fs.create_dir_all(dir, os::Mode::DIR).map_err(failed)?;
        }
        let bytes = serde_json::to_vec(&self.to_json()).unwrap_or_default();
        fs.write_atomic(&path, &bytes, file_system::Perms::Exact(os::Mode::FILE))
            .map_err(failed)
    }

    /// Takes the intent away: the change is told, or it was not made.
    pub fn drop_it(&self, fs: &dyn Fs) {
        let _ = fs.remove_file(&Self::path(Path::new(&self.tree), &self.id));
    }

    fn from_json(value: &Value) -> Option<Intent> {
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let mut steps = Vec::new();
        for step in value.get("steps")?.as_array()? {
            steps.push(match step.get("step")?.as_str()? {
                // A replace or a create cannot be made again from the intent, which holds no bytes: it is measured only.
                "replace" => Step::Replace {
                    path: text(step, "path")?,
                    bytes: Vec::new(),
                    executable: false,
                    base_oid: text(step, "base")?,
                },
                "create" => Step::Create {
                    path: text(step, "path")?,
                    files: Vec::new(),
                },
                "trash" => Step::Trash {
                    path: text(step, "path")?,
                    bases: step
                        .get("bases")?
                        .as_array()?
                        .iter()
                        .map(|b| {
                            Some(Base {
                                path: text(b, "path")?,
                                oid: text(b, "oid")?,
                            })
                        })
                        .collect::<Option<Vec<_>>>()?,
                },
                _ => return None,
            });
        }
        let touches = value
            .get("touches")?
            .as_array()?
            .iter()
            .map(|t| {
                Some(Touch {
                    file: text(t, "file")?,
                    before: text(t, "before")?,
                    after: text(t, "after")?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Intent {
            id: text(value, "id")?,
            tree: text(value, "tree")?,
            lands: text(value, "lands")?,
            steps,
            touches,
        })
    }

    /// The intents a tree holds: those that a kill left. One that cannot be read is dropped: it names nothing that can be made good.
    pub fn pending(fs: &dyn Fs, tree: &Path) -> Vec<Intent> {
        let Ok(entries) = fs.read_dir(&tree.join(DIR)) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for entry in entries {
            let path = tree.join(DIR).join(&entry.name);
            let read = fs
                .read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .and_then(|value| Intent::from_json(&value));
            match read {
                Some(intent) => found.push(intent),
                None => {
                    let _ = fs.remove_file(&path);
                }
            }
        }
        found.sort_by(|a, b| a.id.cmp(&b.id));
        found
    }
}

/// What settling an intent found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    /// Whether the change is in the files as the intent says: each file it touches has the id that the intent gives it for after.
    pub made: bool,
    /// What each file is now, measured.
    pub touches: Vec<Touch>,
}

/// The id of the file at `file` below `tree` now (empty: none).
fn measure(fs: &dyn Fs, tree: &Path, file: &str) -> String {
    fs.read(&tree.join(file))
        .map(|bytes| content_id(&bytes))
        .unwrap_or_default()
}

/// The intent of a change that a kill cut short, settled under the tree's lock: what the kill left of a sequence is made good (the
/// paths still to be taken away are taken, and the trash slot purged), what was staged and not renamed in is dropped, and the files are
/// measured against the intent. The caller removes the intent when what is made is told.
pub fn settle(making: &Making<'_>, intent: &Intent) -> Result<Settled, ChangeError> {
    let tree = making.tree;
    let tree_text = tree.display().to_string();
    let failed = |path: &str, why: &ctxloom_ports::Failure| ChangeError::Failed {
        path: path.to_string(),
        why: worker_cli::plain::line(&crate::messages::say(why.as_ref())),
    };
    // A sequence that was cut after its first trash is gone as far as it went: what is still there, as it was read, goes too.
    let started = intent.touches.iter().any(|t| {
        !t.before.is_empty() && t.after.is_empty() && measure(making.fs, tree, &t.file).is_empty()
    });
    if started {
        for step in &intent.steps {
            let Step::Trash { path, bases } = step else {
                continue;
            };
            let there = bases
                .iter()
                .all(|b| measure(making.fs, tree, &b.path) == b.oid);
            if !there {
                continue;
            }
            let trash = Operation::Trash {
                path: path.clone(),
                bases: Some(bases.clone()),
            };
            let operated = making
                .ops
                .operate(&tree_text, &intent.id, &trash, &|_| {})
                .map_err(|why| failed(path, &why))?;
            if let Operated::Stale { path, .. } = operated {
                return Err(ChangeError::Stale { path });
            }
        }
    }
    making
        .ops
        .purge_slot(&tree_text, &intent.id)
        .map_err(|why| failed("state/trash", &why))?;
    let _ = making.ops.sweep_staging(&tree_text);
    let touches: Vec<Touch> = intent
        .touches
        .iter()
        .map(|t| Touch {
            file: t.file.clone(),
            before: t.before.clone(),
            after: measure(making.fs, tree, &t.file),
        })
        .collect();
    let made = !intent.touches.is_empty()
        && intent
            .touches
            .iter()
            .zip(&touches)
            .all(|(meant, now)| meant.after == now.after);
    Ok(Settled { made, touches })
}

#[cfg(test)]
#[path = "intent.test.rs"]
mod tests;
