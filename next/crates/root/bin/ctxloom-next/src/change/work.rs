//! A command that changes the library: the use case is planned over recording ports, what it planned is shaped, and the change is made
//! under the tree's write lock, whole or not at all.
//!
//! Reading happens before the lock and may take as long as an editor is open; the lock is taken for the change alone, and the files are
//! compared with what the plan read under it. Whatever a kill left from an earlier command is settled first ([`Writing::settle`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use client_args::Flags;
use config_files::{home_library, ScaffoldFs};
use content_fs::{TreeOperations, UserFilesFs};
use ctxloom_ports::{Editor, Operations, Scope};
use file_system::Fs;
use library_application::write::WritePorts;
use library_application::{Library, Outcome};

use super::apply::{Making, Moment, Moments};
use super::error::ChangeError;
use super::history::Versioned;
use super::intent::{lands_word, settle, Intent};
use super::models::Models;
use super::shape::{shape, Lands, Shaped, Touch};
use super::tell::{listing, Told};
use crate::library::Libraries;

/// Where a change is made and by what it is read.
pub struct Writing<'a> {
    pub fs: &'a Arc<dyn Fs>,
    pub libraries: &'a Libraries,
    /// The folder the command was run in, and the home directory of today's program.
    pub folder: &'a Path,
    pub home: &'a Path,
    /// `VISUAL` and `EDITOR` as the person has them: where the editor of a change is looked for.
    pub environ: Vec<(String, String)>,
    pub editor: Arc<dyn Editor>,
    pub moments: &'a dyn Moments,
    /// Where what is done is told: the daemon records it.
    pub told: &'a dyn Told,
    /// The history of the home library, which ctxloom keeps only where it made the library itself.
    pub versioned: &'a dyn Versioned,
    /// The models that may be asked, by the one command that asks them.
    pub models: &'a dyn Models,
}

/// What a use case planned, and nothing of it made.
pub struct Planned<T> {
    pub value: T,
    pub notices: Vec<String>,
    /// The change it would make; none where it would change nothing.
    pub shaped: Option<Shaped>,
    pub app: PathBuf,
}

/// What a change came to.
pub struct Made<T> {
    /// What the use case answered.
    pub value: T,
    /// What it said on the way.
    pub notices: Vec<String>,
    /// The files it changed, each below `tree`, with the id before and after. Empty where nothing was changed.
    pub changed: Vec<Touch>,
    pub tree: PathBuf,
}

impl Writing<'_> {
    fn operations(&self) -> TreeOperations {
        TreeOperations::new(Arc::clone(self.fs))
    }

    /// The tree a change lands in: the project's `.ctxloom`, or the home library.
    pub fn tree_of(&self, lands: Lands, app: &Path) -> PathBuf {
        match lands {
            Lands::Layer(Scope::Home) => home_library(self.home),
            Lands::Content | Lands::Layer(Scope::Project) => app.to_path_buf(),
        }
    }

    /// What earlier commands left cut short, made good, in the trees that this one may change; and told, where the change had been made
    /// and the daemon not told. What cannot be told yet is said, and stays for the next use.
    pub fn settle(&self, app: &Path) -> Result<Vec<String>, ChangeError> {
        let ops = self.operations();
        let mut said = Vec::new();
        for tree in [app.to_path_buf(), home_library(self.home)] {
            let first = Intent::pending(self.fs.as_ref(), &tree)?;
            for name in &first.left {
                said.push(format!(
                    "{}: not an intent of ctxloom's, left where it is",
                    tree.join("state/intents").join(name).display()
                ));
            }
            if first.found.is_empty() {
                continue;
            }
            // Made good under the tree's lock; told after it is let go, so that a daemon that is slow to answer holds nobody's writes.
            let mut made = Vec::new();
            {
                let _hold = hold(&ops, &tree)?;
                for intent in Intent::pending(self.fs.as_ref(), &tree)?.found {
                    let through = self.through(&tree);
                    let making = Making {
                        ops: &ops,
                        fs: self.fs.as_ref(),
                        tree: &tree,
                        request_id: &intent.id,
                        moments: self.moments,
                        through: through.as_deref(),
                    };
                    if !settle(&making, &intent)?.made {
                        intent.drop_it(self.fs.as_ref());
                        continue;
                    }
                    // A change that was cut off before its history was kept has it kept now, under the lock; one that was kept is no
                    // new commit.
                    said.extend(self.history_of_settled(&tree, &intent));
                    made.push(intent);
                }
            }
            let library = tree.display().to_string();
            for intent in made {
                // The first that cannot be told ends the telling: a daemon that does not answer is asked once, and what is left is told at
                // the next use.
                if let Err(why) = self.told.made(&library, &intent.id, &intent.touches) {
                    said.push(not_told(&why));
                    return Ok(said);
                }
                intent.drop_it(self.fs.as_ref());
            }
        }
        Ok(said)
    }

    /// The history of a change that was found made and is settled, where it lands in the home library: what could not be kept, said.
    fn history_of_settled(&self, tree: &Path, intent: &Intent) -> Option<String> {
        if intent.lands != lands_word(Lands::Layer(Scope::Home)) {
            return None;
        }
        let files: Vec<&str> = intent.touches.iter().map(|t| t.file.as_str()).collect();
        self.versioned
            .made(
                tree,
                false,
                &intent.touches,
                &format!("ctxloom: {}", files.join(", ")),
            )
            .err()
            .map(|why| format!("the history of the home library could not be kept ({why})"))
    }

    /// The libraries that this command may change, as they are now: whatever differs from what the daemon holds was changed by somebody
    /// else. Said, not failed, when the daemon cannot be told.
    fn looked(&self, app: &Path) -> Vec<String> {
        let mut said = Vec::new();
        for tree in [app.to_path_buf(), home_library(self.home)] {
            let files = listing(self.fs.as_ref(), &tree);
            if files.is_empty() {
                continue;
            }
            if let Err(why) = self.told.looked(&tree.display().to_string(), &files) {
                said.push(not_told(&why));
            }
        }
        said
    }

    /// The `.ctxloom` of the folder's library, after what earlier commands left cut short is made good.
    pub fn here(&self) -> Result<PathBuf, ChangeError> {
        let (_, app) = self
            .libraries
            .open_changing(self.folder, self.home, self.environ.clone())
            .ok_or_else(|| ChangeError::NoLibrary {
                folder: self.folder.display().to_string(),
            })?;
        self.settle(&app)?;
        self.looked(&app);
        Ok(app)
    }

    /// Runs the use case over recording ports, and says what it planned, without making any of it.
    pub fn planned<T>(
        &self,
        use_case: impl FnOnce(&Library, &Flags) -> Outcome<T>,
    ) -> Result<Planned<T>, ChangeError> {
        let (library, app) = self
            .libraries
            .open_changing(self.folder, self.home, self.environ.clone())
            .ok_or_else(|| ChangeError::NoLibrary {
                folder: self.folder.display().to_string(),
            })?;
        let mut said = self.settle(&app)?;
        said.extend(self.looked(&app));
        let ports = WritePorts {
            user: Arc::new(UserFilesFs::new(Arc::clone(self.fs))),
            scaffold: Arc::new(ScaffoldFs::new(
                Arc::clone(self.fs),
                app.parent().unwrap_or(&app),
            )),
            editor: Arc::clone(&self.editor),
        };
        let (library, recorder) = library
            .with_builtins()
            .keeping_format()
            .with_words(Arc::new(|d| crate::messages::say(d)))
            .with_write_ports(ports)
            .recording();
        let Outcome { result, notices } = use_case(&library, &Flags::default());
        let mut notices: Vec<String> = notices
            .iter()
            .map(|notice| worker_cli::plain::line(&library.say(notice)))
            .collect();
        notices.extend(said);
        let value = result.map_err(|error| ChangeError::Refused {
            why: worker_cli::plain::line(&library.say(&error)),
        })?;
        Ok(Planned {
            value,
            notices,
            shaped: shape(recorder.take())?,
            app,
        })
    }

    /// Runs the use case, and makes what it planned.
    pub fn change<T>(
        &self,
        use_case: impl FnOnce(&Library, &Flags) -> Outcome<T>,
    ) -> Result<Made<T>, ChangeError> {
        let Planned {
            value,
            notices,
            shaped,
            app,
        } = self.planned(use_case)?;
        match shaped {
            Some(shaped) => self.make(&app, &shaped, value, notices),
            None => Ok(Made {
                value,
                notices,
                changed: Vec::new(),
                tree: app,
            }),
        }
    }

    /// A shaped change made in the tree it lands in, under that tree's lock, with its intent kept beside the files until it is made.
    pub fn make<T>(
        &self,
        app: &Path,
        shaped: &Shaped,
        value: T,
        notices: Vec<String>,
    ) -> Result<Made<T>, ChangeError> {
        self.make_beside(app, shaped, value, notices, None)
    }

    /// As [`Writing::make`], with a write that goes with the change made first, under the same lock: it reads what it changes only once
    /// the lock is held, and what it returns puts that back if the change is not made.
    pub fn make_beside<T>(
        &self,
        app: &Path,
        shaped: &Shaped,
        value: T,
        notices: Vec<String>,
        beside: Option<&Beside<'_>>,
    ) -> Result<Made<T>, ChangeError> {
        let tree = self.tree_of(shaped.lands, app);
        let ops = self.operations();
        let id = uuid::Uuid::now_v7().to_string();
        let created = matches!(shaped.lands, Lands::Layer(Scope::Home))
            && !self.fs.exists(&tree).unwrap_or(false);
        let hold = hold(&ops, &tree)?;
        let undo = beside.map(|b| (b.put)()).transpose()?;
        let changed = match self.made_under(&ops, &tree, &id, shaped) {
            Ok(changed) => changed,
            Err(why) => {
                if let Some(undo) = undo {
                    undo();
                }
                return Err(why);
            }
        };
        // The history is kept under the lock too: two changes at the same time do not race for the branch, and the commit is of the files as
        // this change left them.
        let mut notices = notices;
        if matches!(shaped.lands, Lands::Layer(Scope::Home)) {
            let message = format!(
                "ctxloom: {}",
                changed
                    .iter()
                    .map(|t| t.file.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if let Err(why) = self.versioned.made(&tree, created, &changed, &message) {
                notices.push(format!(
                    "the history of the home library could not be kept ({why})"
                ));
            }
        }
        drop(hold);
        match self.told.made(&tree.display().to_string(), &id, &changed) {
            Ok(()) => {
                self.moments.at(Moment::Told);
                Intent::of(&id, &tree, shaped.lands, shaped).drop_it(self.fs.as_ref());
            }
            // The change is made, and its intent stays: the next use tells it again.
            Err(why) => notices.push(not_told(&why)),
        }
        Ok(Made {
            value,
            notices,
            changed,
            tree,
        })
    }
}

impl Writing<'_> {
    /// Where a link in `tree` may lead and be written through: below the person's own folders (her home), and only in the home library.
    fn through(&self, tree: &Path) -> Option<PathBuf> {
        let own = self.libraries.user_home()?;
        (tree == home_library(self.home))
            .then(|| self.fs.canonicalize(own).ok())
            .flatten()
    }

    /// The intent kept, the steps made, with the lock held by the caller.
    fn made_under(
        &self,
        ops: &TreeOperations,
        tree: &Path,
        id: &str,
        shaped: &Shaped,
    ) -> Result<Vec<Touch>, ChangeError> {
        let intent = Intent::of(id, tree, shaped.lands, shaped);
        intent.keep(self.fs.as_ref())?;
        let through = self.through(tree);
        let making = Making {
            ops,
            fs: self.fs.as_ref(),
            tree,
            request_id: id,
            moments: self.moments,
            through: through.as_deref(),
        };
        let outcome = making.make(shaped);
        if outcome.is_err() {
            // Refused before anything moved is nothing to settle; a failure in the middle is settled at the next use.
            let nothing_moved = shaped
                .touches()
                .iter()
                .all(|t| t.before == measure_now(self.fs.as_ref(), tree, &t.file));
            if nothing_moved {
                intent.drop_it(self.fs.as_ref());
            }
        }
        outcome
    }

    /// `put`, alone, under the write lock of the tree `app`: a change that has no file to make but the write that goes with it.
    pub fn alone_beside<T>(
        &self,
        app: &Path,
        value: T,
        notices: Vec<String>,
        beside: &Beside<'_>,
    ) -> Result<Made<T>, ChangeError> {
        let ops = self.operations();
        let _hold = hold(&ops, app)?;
        // Nothing is made after it, so there is nothing to put back.
        let _undo = (beside.put)()?;
        Ok(Made {
            value,
            notices,
            changed: Vec::new(),
            tree: app.to_path_buf(),
        })
    }
}

/// A write that goes with a change and is made under its lock: the file of a server's secrets.
pub struct Beside<'a> {
    /// Made once the lock is held; answers what puts back what it changed.
    pub put: &'a dyn Fn() -> Result<Box<dyn FnOnce() + 'a>, ChangeError>,
}

#[cfg(test)]
#[path = "work.test.rs"]
pub(in crate::change) mod tests;

/// What is said when the daemon could not be told of a change that was made.
fn not_told(why: &str) -> String {
    format!("the daemon was not told of a change to the library ({why}); it is made, and is told at the next use")
}

/// The id of the file now (empty: none).
fn measure_now(fs: &dyn Fs, tree: &Path, file: &str) -> String {
    fs.read(&tree.join(file))
        .map(|bytes| super::shape::content_id(&bytes))
        .unwrap_or_default()
}

/// The tree's write lock, taken for as long as the guard lives.
fn hold(ops: &TreeOperations, tree: &Path) -> Result<ctxloom_ports::WriteHold, ChangeError> {
    ops.hold(&tree.display().to_string())
        .map_err(|why| ChangeError::Failed {
            path: "state/locks/write.lock".to_string(),
            why: worker_cli::plain::line(&crate::messages::say(why.as_ref())),
        })
}
