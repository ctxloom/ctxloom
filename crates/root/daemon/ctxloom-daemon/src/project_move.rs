//! The move of a split project's directories to its one id (owner rulings
//! 2026-12-08 and 2026-12-09): ONE harp per project, everything of a project
//! in ONE place. A project registered before then is named by a harp other
//! than its id (its marker's), while its entry (`projects/<id>`: session
//! homes, locks, task log) and its checkouts (the legacy `worktrees/<id>`)
//! are keyed by the id. The move makes them the harp's, in that one place:
//!
//! 1. refused, touching nothing, while any of its sessions is live (its lock
//!    held) or taskloom's rename would refuse (its task store open);
//! 2. its legacy checkouts renamed into its entry's `worktrees`;
//! 3. its entry renamed to its harp by ctxloom itself, then taskloom's list
//!    and registry (`ProjectRegistry::rename_project`, which keeps the id as
//!    an alias), checked for in-use before anything moves; taskloom's
//!    directory is its own, and a project taskloom has nothing of
//!    (`rename-unknown`) has only ctxloom's moved;
//! 4. each moved checkout reconnected with its repository
//!    (`git worktree repair`);
//! 5. each session home's engine state (claude's transcripts folders, state
//!    file and plugin records, which name absolute paths) relocated;
//! 6. the checkout's marker, when it still says the id and the move is
//!    whole ([`Mover::moved_whole`]), rewritten to the harp: the marker
//!    follows the directory, never leads it.
//!
//! Every move is a rename(2) on the one filesystem the home is on: nothing
//! is copied. Each step is idempotent, so a move cut short is finished by
//! the next. The caller records the move on the project's stream
//! (`Api::record_project_id_moved`) once it is made.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use coded_diagnostic::{code, Arg, Diagnostic, Report};
use engine_claude::Relocation;
use file_system::{Fs, Kind, Perms};
use os::Mode;
use ports::Renamed;
use session_ports::{Liveness, LockState};

/// The directory of a session that is its engine's config dir (the launch
/// prepares it as `<session dir>/home`).
const SESSION_HOME: &str = "home";

/// The project marker under a checkout's root (`ctxloom_compose::PROJECT_MARKER`).
const MARKER: &str = ".ctxloom/project";

/// A project as its stream registers it: its uid (the id its directories
/// are keyed by until moved), its harp and its checkout's root.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Split {
    pub(crate) uid: String,
    pub(crate) harp: String,
    pub(crate) root: String,
}

/// What a move did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Moved {
    /// The entry was renamed from the uid to the harp.
    pub(crate) renamed: bool,
    /// The checkouts that moved, each reconnected with its repository.
    pub(crate) checkouts: usize,
    /// The session homes whose engine state was relocated.
    pub(crate) homes: usize,
    /// The marker was rewritten to the harp.
    pub(crate) marker: bool,
}

/// Why a project was not moved.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum MoveError {
    /// One of its sessions is live: moved at a later start.
    Live { project: String, lock: String },
    /// taskloom refused or failed the rename (its store open, an id taken).
    Rename { project: String, report: Report },
    /// A directory could not be read, made or renamed.
    Io { path: String, detail: String },
    /// A moved checkout could not be reconnected with its repository.
    Repair { checkout: String, detail: String },
    /// A test build asked to move the account's own home. Only a test
    /// build refuses it: a release's home IS the account's.
    #[cfg(any(test, feature = "test-support"))]
    OwnHome { home: String },
}

impl fmt::Display for MoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for MoveError {
    fn code(&self) -> &str {
        match self {
            MoveError::Live { .. } => code!("project-move-live"),
            MoveError::Rename { .. } => code!("project-move-rename"),
            MoveError::Io { .. } => code!("project-move-io"),
            MoveError::Repair { .. } => code!("project-move-repair"),
            #[cfg(any(test, feature = "test-support"))]
            MoveError::OwnHome { .. } => code!("project-move-own-home"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            MoveError::Live { project, lock } => {
                vec![
                    ("project", project.as_str().into()),
                    ("lock", lock.as_str().into()),
                ]
            }
            MoveError::Rename { project, report } => vec![
                ("project", project.as_str().into()),
                ("cause", report.code().into()),
            ],
            MoveError::Io { path, detail } => {
                vec![
                    ("path", path.as_str().into()),
                    ("detail", detail.as_str().into()),
                ]
            }
            MoveError::Repair { checkout, detail } => vec![
                ("checkout", checkout.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            #[cfg(any(test, feature = "test-support"))]
            MoveError::OwnHome { home } => vec![("home", home.as_str().into())],
        }
    }
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> MoveError + '_ {
    move |error| MoveError::Io {
        path: path.display().to_string(),
        detail: error.to_string(),
    }
}

/// The move, over the filesystem `fs`, the ctxloom home `home` and taskloom's
/// own directory, its git run in `env`.
pub(crate) struct Mover {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    git: worktree_git::Git,
    registry: project_registry::ProjectRegistry<harp_names::HarpNames>,
}

impl Mover {
    /// A mover of the projects under `home`, with taskloom's lists and
    /// registry under `taskloom`. A test build (its unit tests, or a
    /// `test-support` binary the acceptance tests drive) refuses the
    /// account's own homes: its tests move temporary homes only.
    pub(crate) fn new(
        fs: Arc<dyn Fs>,
        home: &Path,
        taskloom: &Path,
        env: Arc<process_env::EnvSnapshot>,
    ) -> Result<Mover, MoveError> {
        #[cfg(any(test, feature = "test-support"))]
        for (place, name) in [(home, ".ctxloom"), (taskloom, ".taskloom")] {
            if let Some(own) = env.home().map(|h| Path::new(h).join(name)) {
                if place.starts_with(&own) {
                    return Err(MoveError::OwnHome {
                        home: place.display().to_string(),
                    });
                }
            }
        }
        let environment = project_registry::Environment {
            home: None,
            data_dir: Some(taskloom.to_path_buf()),
            root: None,
            project_id: None,
        };
        let registry =
            ctxloom_compose::registry(Arc::clone(&fs), environment, harp_names::HarpNames);
        Ok(Mover {
            git: worktree_git::Git::on(Arc::clone(&fs), env),
            fs,
            home: home.to_path_buf(),
            registry,
        })
    }

    /// Move `project` to its harp; nothing when there is nothing to move.
    pub(crate) fn move_project(&self, project: &Split) -> Result<Moved, MoveError> {
        let (uid, harp) = (project.uid.as_str(), project.harp.as_str());
        let entries = self.home.join("projects");
        let (from, to) = (entries.join(uid), entries.join(harp));
        let legacy = isolation_ports::legacy_worktrees_root(&self.home, uid);
        let own_rename = uid != harp && self.is_dir(&from);
        // taskloom's part is open: its list or registry still name the uid.
        // Asked first, so a list in use refuses before anything of ctxloom's
        // moves.
        let list_pending = uid != harp && self.list_pending(uid, harp)?;
        // ctxloom's directory is at the harp, taskloom's part was cut short:
        // the engine state and checkouts are finished with it.
        let finishing = list_pending && !own_rename && self.is_dir(&to);
        let relocate = self.is_dir(&legacy);
        if !own_rename && !relocate && !list_pending {
            return Ok(Moved {
                marker: self.mark(project)?,
                ..Moved::default()
            });
        }
        let now = if self.is_dir(&from) { &from } else { &to };
        self.refuse_if_live(uid, now)?;
        let worktrees = |entry: &Path| entry.join("worktrees");
        let relocated = match relocate {
            true => self.relocate_legacy(&legacy, &worktrees(now))?,
            false => Vec::new(),
        };
        if own_rename {
            self.rename_own(&from, &to)?;
        }
        // taskloom's rename refused now (its list opened since the look) has
        // moved nothing, but ctxloom's directory and its checkouts are
        // reconnected all the same before it is said; the next start renames.
        let listed = match list_pending {
            true => self.rename(uid, harp, true),
            false => Ok(()),
        };
        let at = if own_rename { &to } else { now };
        let mut relocations = Vec::new();
        if relocate {
            relocations.push(Relocation::new(text(&legacy), text(&worktrees(at))));
        }
        let sessions = match own_rename || finishing {
            true => {
                relocations.push(Relocation::new(text(&from), text(&to)));
                self.children(&worktrees(at))?
            }
            false => relocated.iter().map(|s| worktrees(at).join(s)).collect(),
        };
        let checkouts = self.repair(&sessions)?;
        let homes = self.relocate_homes(&at.join("sessions"), &relocations)?;
        listed?;
        Ok(Moved {
            renamed: own_rename || list_pending,
            checkouts,
            homes,
            marker: self.mark(project)?,
        })
    }

    /// Each of `projects` moved, at a daemon's start before it serves: a
    /// move made or refused is said in one line (a refusal by its code and
    /// args, tried again at the next start), one with nothing to move says
    /// nothing. The projects moved whole, to be recorded on their streams
    /// (`Api::record_project_id_moved`; a resend is a DUPLICATE).
    pub(crate) fn move_all(&self, projects: &[Split], say: &mut dyn FnMut(&str)) -> Vec<Split> {
        let mut whole = Vec::new();
        for project in projects.iter().filter(|p| !p.harp.is_empty()) {
            match self.move_project(project) {
                Ok(moved) if moved != Moved::default() => say(&format!(
                    "project {} moved to its one id {}: {} checkouts, {} session homes, marker {}",
                    project.uid,
                    project.harp,
                    moved.checkouts,
                    moved.homes,
                    if moved.marker { "rewritten" } else { "left" }
                )),
                Ok(_) => {}
                Err(refused) => say(&format!("project {} not moved: {refused}", project.uid)),
            }
            if self.moved_whole(project) {
                whole.push(project.clone());
            }
        }
        whole
    }

    /// Whether `project`'s directories are wholly its harp's: its entry
    /// under the harp, none under its id, no legacy checkouts, and nothing of
    /// taskloom's left under its id. Never for a project whose id is its
    /// harp, which moves nothing to.
    pub(crate) fn moved_whole(&self, project: &Split) -> bool {
        let entries = self.home.join("projects");
        let legacy = isolation_ports::legacy_worktrees_root(&self.home, &project.uid);
        project.uid != project.harp
            && !self.is_dir(&entries.join(&project.uid))
            && self.is_dir(&entries.join(&project.harp))
            && !self.is_dir(&legacy)
            && !self
                .list_pending(&project.uid, &project.harp)
                .unwrap_or(true)
    }

    /// Refused while any lock under `entry`'s `locks` is held.
    fn refuse_if_live(&self, project: &str, entry: &Path) -> Result<(), MoveError> {
        let id = entry.file_name().map(|n| n.to_string_lossy().into_owned());
        let mut locks =
            liveness::LockFiles::new(Arc::clone(&self.fs), &self.home, id.unwrap_or_default());
        for lock in self.names(&entry.join("locks"))? {
            let Some(harp) = lock.strip_suffix(".lock") else {
                continue;
            };
            if locks.lock_state(harp) == LockState::Held {
                return Err(MoveError::Live {
                    project: project.to_string(),
                    lock: locks.path(harp).display().to_string(),
                });
            }
        }
        Ok(())
    }

    /// Whether taskloom still has the project's list or registry under
    /// `uid`: its rename asked without making it. A project taskloom has
    /// nothing of (`rename-unknown`) has nothing pending.
    fn list_pending(&self, uid: &str, harp: &str) -> Result<bool, MoveError> {
        match self.registry.rename_project(uid, harp, false) {
            Ok(Renamed::Planned) => Ok(true),
            Ok(_) | Err(project_registry::RegistryError::RenameUnknown { .. }) => Ok(false),
            Err(error) => Err(Self::refused(uid, error)),
        }
    }

    /// taskloom's rename of `uid` to `harp`, its list and registry.
    fn rename(&self, uid: &str, harp: &str, apply: bool) -> Result<(), MoveError> {
        self.registry
            .rename_project(uid, harp, apply)
            .map(drop)
            .map_err(|error| Self::refused(uid, error))
    }

    fn refused(uid: &str, error: project_registry::RegistryError) -> MoveError {
        match error {
            project_registry::RegistryError::RenameHeld { lock, .. } => MoveError::Live {
                project: uid.to_string(),
                lock,
            },
            other => MoveError::Rename {
                project: uid.to_string(),
                report: Report::of(&other),
            },
        }
    }

    /// ctxloom's own directory of the project, renamed and never over
    /// anything: a directory already at the harp is not replaced.
    fn rename_own(&self, from: &Path, to: &Path) -> Result<(), MoveError> {
        self.fs.rename_noreplace(from, to).map_err(io(from))
    }

    /// Each session's checkouts directory under `legacy` renamed into
    /// `worktrees`, then `legacy` removed: the sessions moved.
    fn relocate_legacy(&self, legacy: &Path, worktrees: &Path) -> Result<Vec<String>, MoveError> {
        self.fs
            .create_dir_all(worktrees, Mode::from_bits(0o755))
            .map_err(io(worktrees))?;
        let sessions = self.names(legacy)?;
        for session in &sessions {
            let (from, to) = (legacy.join(session), worktrees.join(session));
            self.fs.rename_noreplace(&from, &to).map_err(io(&from))?;
        }
        self.fs.remove_dir(legacy).map_err(io(legacy))?;
        Ok(sessions)
    }

    /// Each checkout under each of `sessions` reconnected with its
    /// repository: how many.
    fn repair(&self, sessions: &[PathBuf]) -> Result<usize, MoveError> {
        let mut repaired = 0;
        for session in sessions {
            for checkout in self.children(session)? {
                self.git
                    .repair_moved(&checkout)
                    .map_err(|e| MoveError::Repair {
                        checkout: text(&checkout),
                        detail: e.to_string(),
                    })?;
                repaired += 1;
            }
        }
        Ok(repaired)
    }

    /// Each session home under `sessions` with its engine state relocated by
    /// `relocations`: how many changed.
    fn relocate_homes(
        &self,
        sessions: &Path,
        relocations: &[Relocation],
    ) -> Result<usize, MoveError> {
        let mut changed = 0;
        for session in self.children(sessions)? {
            let home = session.join(SESSION_HOME);
            if self.is_dir(&home) && self.relocate_home(&home, relocations)? {
                changed += 1;
            }
        }
        Ok(changed)
    }

    /// The engine state of the session home `home`: its transcripts folders
    /// renamed and its path-naming files rewritten. Whether any changed.
    fn relocate_home(&self, home: &Path, relocations: &[Relocation]) -> Result<bool, MoveError> {
        let mut changed = false;
        let folders = home.join(engine_claude::TRANSCRIPTS_DIR);
        for folder in self.names(&folders)? {
            if let Some(new) = engine_claude::relocated_folder(&folder, relocations) {
                let from = folders.join(&folder);
                self.fs
                    .rename_noreplace(&from, &folders.join(new))
                    .map_err(io(&from))?;
                changed = true;
            }
        }
        for rel in engine_claude::RELOCATED_FILES {
            let path = home.join(rel);
            let Ok(bytes) = self.fs.read(&path) else {
                continue;
            };
            if let Some(new) = engine_claude::relocated_state(&bytes, relocations) {
                self.fs
                    .write_atomic(&path, &new, Perms::Exact(Mode::from_bits(0o600)))
                    .map_err(io(&path))?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// The marker at `project`'s root rewritten to its harp when it says its
    /// uid; a marker that says anything else, or none, is left as it is.
    fn mark(&self, project: &Split) -> Result<bool, MoveError> {
        if !self.moved_whole(project) || project.root.is_empty() {
            return Ok(false);
        }
        let marker = Path::new(&project.root).join(MARKER);
        let Ok(said) = self.fs.read_to_string(&marker) else {
            return Ok(false);
        };
        if said.trim() != project.uid {
            return Ok(false);
        }
        self.fs
            .write_atomic(
                &marker,
                format!("{}\n", project.harp).as_bytes(),
                Perms::Exact(Mode::FILE),
            )
            .map_err(io(&marker))?;
        Ok(true)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.fs
            .symlink_metadata(path)
            .is_ok_and(|meta| meta.kind == Kind::Dir)
    }

    /// The names in `dir`; none when it is not there.
    fn names(&self, dir: &Path) -> Result<Vec<String>, MoveError> {
        match self.fs.read_dir(dir) {
            Ok(entries) => Ok(entries
                .into_iter()
                .map(|e| e.name.to_string_lossy().into_owned())
                .collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(io(dir)(e)),
        }
    }

    /// The directories in `dir`, as paths; none when it is not there.
    fn children(&self, dir: &Path) -> Result<Vec<PathBuf>, MoveError> {
        Ok(self
            .names(dir)?
            .into_iter()
            .map(|name| dir.join(name))
            .filter(|path| self.is_dir(path))
            .collect())
    }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// This module's en-US messages, the crate's name first.
pub(crate) const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error the move raises, for the catalog tests.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(MoveError::Live {
            project: "high-tight-gulf".to_string(),
            lock: "/h/projects/high-tight-gulf/locks/s.lock".to_string(),
        }),
        Box::new(MoveError::Rename {
            project: "high-tight-gulf".to_string(),
            report: Report::of(&MoveError::OwnHome {
                home: "/h".to_string(),
            }),
        }),
        Box::new(MoveError::Io {
            path: "/h/worktrees/high-tight-gulf".to_string(),
            detail: "permission denied".to_string(),
        }),
        Box::new(MoveError::Repair {
            checkout: "/h/projects/p/worktrees/s/dev".to_string(),
            detail: "fatal: not a git repository".to_string(),
        }),
        Box::new(MoveError::OwnHome {
            home: "/home/u/.ctxloom".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "project_move.test.rs"]
mod tests;
