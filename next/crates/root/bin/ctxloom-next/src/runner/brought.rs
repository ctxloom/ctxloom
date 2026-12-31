//! What a role brings besides its fragments (commands, skills, servers, hooks), as the runner that launches the agent makes it just before
//! the launch. The daemon decided which items are given and whether the project is trusted. In a start of the new core the commands, skills
//! and hooks stand whole in the start (each with its content id, which is checked here) and are turned into what the program is given by
//! the functions that the library's launch uses; the runner reads the library for the server entries alone, since an entry can hold a
//! secret and no event holds one. They go into the worker's own home through the program's adapter, and nowhere else.

use std::path::PathBuf;

use engine_ports::{Brings, LaunchSurfaces, Named};

use crate::library::Libraries;
use crate::start_pieces;

pub(super) struct Brought {
    libraries: Libraries,
    /// What the companions of this run brought, and what her settings leave out of the role.
    held: crate::asked::Held,
    role: String,
    /// The folder whose library the role is read from.
    folder: PathBuf,
    /// The daemon's decision for this start.
    trusted: bool,
    /// The daemon said that the role brings something that is given: not being able to make it is then no small matter.
    pub(super) expects: bool,
    /// What the daemon judged and ordered of what can run or forbid, by what stands for it: its kind, bundle and name, and the id of its
    /// content (empty where the order has none).
    ordered: Vec<Judged>,
    /// A start of the new core: its commands, skills, hooks and denied tools, whole. None where the order is the old core's, whose runner
    /// reads all of it from the library.
    pieces: Option<Pieces>,
}

/// What a start of the new core carries whole.
struct Pieces {
    commands: Vec<words_v2::domain::Piece>,
    skills: Vec<words_v2::domain::Piece>,
    hooks: Vec<words_v2::domain::Piece>,
    denied: Vec<words_v2::domain::Piece>,
}

/// An item of the order that the launch is compared with: a server, a hook, or the denial of tools, given.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Judged {
    kind: String,
    bundle: String,
    name: String,
    id: String,
}

/// The kinds of item that the launch must find as the daemon judged them.
const COMPARED: [&str; 3] = ["server", "hook", "denial"];

/// Whether two items are the same one: by kind and name, and by bundle where both say it (a launch of the new core names none).
fn same_item(a: &Judged, b: &Judged) -> bool {
    a.kind == b.kind
        && a.name == b.name
        && (a.bundle == b.bundle || a.bundle.is_empty() || b.bundle.is_empty())
}

/// How the files, as the launch finds them now, stand against what the daemon ordered.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Check {
    /// What can run or forbid is what was judged.
    Same,
    /// It is not: each difference, by the item's kind and name (never a value).
    Changed(Vec<String>),
}

impl Brought {
    /// For the run whose order holds `loadout`. A worker opened before the library was read has no folder of its own recorded for it, and
    /// reads that of the folder it works in.
    pub(super) fn of(libraries: Libraries, loadout: &words::wire::Loadout) -> Brought {
        let folder = match loadout.library_folder.is_empty() {
            true => &loadout.folder,
            false => &loadout.library_folder,
        };
        Brought {
            libraries,
            held: crate::asked::Held::default(),
            role: loadout.role.clone(),
            folder: PathBuf::from(folder),
            trusted: loadout.trusted,
            expects: loadout.items.iter().any(|item| {
                item.state == "given"
                    && ["command", "skill", "server", "hook"].contains(&item.kind.as_str())
            }),
            ordered: loadout
                .items
                .iter()
                .filter(|i| i.state == "given" && COMPARED.contains(&i.kind.as_str()))
                .map(|i| Judged {
                    kind: i.kind.clone(),
                    bundle: i.bundle.clone(),
                    name: i.name.clone(),
                    id: i.id.clone(),
                })
                .collect(),
            pieces: None,
        }
    }

    /// For a run of the new core, whose start holds the commands, skills, hooks and denied tools whole and the servers by name and content
    /// id: the daemon judged these, and whether the project is trusted is what the launch says. Only the servers are read again.
    pub(super) fn of_launch(libraries: Libraries, launch: &words_v2::domain::Launch) -> Brought {
        let ordered = launch
            .servers
            .iter()
            .map(|s| Judged {
                kind: "server".to_owned(),
                bundle: String::new(),
                name: s.name.clone(),
                id: s.id.clone(),
            })
            .collect();
        Brought {
            libraries,
            // What her own settings left out of the role, as the start judged it.
            held: crate::asked::Held {
                leave_out: launch.leave_out.clone(),
                ..crate::asked::Held::default()
            },
            role: launch.opening.role.clone(),
            folder: PathBuf::from(&launch.opening.project),
            trusted: launch.trusted,
            expects: !launch.servers.is_empty(),
            ordered,
            pieces: Some(Pieces {
                commands: launch.commands.clone(),
                skills: launch.skills.clone(),
                hooks: launch.hooks.clone(),
                denied: launch.denied.clone(),
            }),
        }
    }

    /// Whether the servers, hooks and denials that the launch would give are those that the daemon judged and ordered: compared by the
    /// id of their content. A launch of the new core compares the servers alone: the rest stands in the start itself. What the daemon ordered and the files no longer have (a guard whose file is gone), what they have and it did
    /// not order (a hook that was added), and what changed (a command of a guard) are each a difference. `None` where the library cannot
    /// be read now.
    pub(super) fn check(&self) -> Option<Check> {
        let (_, items) = self.libraries.launch_items(
            &self.role,
            &self.folder,
            self.trusted,
            (&self.held.asked, &self.held.leave_out),
        )?;
        let mut now: Vec<Judged> = items
            .iter()
            // What the companions of an old order brought is the runner's own addition: the daemon judged none of it, and it is not
            // compared. A start of the new core holds the servers of its companions by name and content id, and they are compared.
            .filter(|i| self.pieces.is_some() || !i.source.starts_with("companion "))
            .filter(|i| {
                i.state == loadout::State::Given
                    && match self.pieces {
                        Some(_) => i.kind.word() == "server",
                        None => COMPARED.contains(&i.kind.word()),
                    }
            })
            .map(|i| Judged {
                kind: i.kind.word().to_owned(),
                bundle: i.bundle.clone(),
                name: i.name.clone(),
                id: i.id.clone(),
            })
            .collect();
        let mut then = self.ordered.clone();
        now.sort();
        then.sort();
        let label = |j: &Judged| format!("{} {}", j.kind, j.name);
        let mut changes: Vec<String> = Vec::new();
        for ordered in &then {
            match now.iter().find(|n| same_item(n, ordered)) {
                None => changes.push(format!("{} is gone", label(ordered))),
                // An order that carries no id (an old one) is compared by what stands for it alone.
                Some(found) if !ordered.id.is_empty() && found.id != ordered.id => {
                    changes.push(format!("{} has changed", label(ordered)));
                }
                Some(_) => {}
            }
        }
        for found in &now {
            if !then.iter().any(|o| same_item(o, found)) {
                changes.push(format!("{} was added", label(found)));
            }
        }
        Some(match changes.is_empty() {
            true => Check::Same,
            false => Check::Changed(changes),
        })
    }

    /// What the role names of the environment, from the files as they are now: `environ` is the environment of whoever starts the agent.
    /// `None` where the library cannot be read now `[inferred]`: the agent then starts without it, as it does for a role that names none.
    pub(super) fn role_env(
        &self,
        environ: Vec<(String, String)>,
    ) -> Option<worker_runner::RoleEnv> {
        self.libraries
            .launch_env(&self.role, &self.folder, self.trusted, environ)
    }

    /// This, for a run whose companions were asked.
    pub(super) fn with(mut self, held: crate::asked::Held) -> Brought {
        self.held = held;
        self
    }

    /// What the agent is given. For a start of the new core: its commands, skills and hooks from the start, each checked against its content
    /// id, and its servers from the files as they are now. For the old core's order: all of it from the files. A library that cannot be
    /// read now, for a role that was to bring something from it, is a start that does not happen (and is tried again): the agent must not
    /// run without a guard that it was to have.
    pub(super) fn surfaces(&self) -> Result<LaunchSurfaces, String> {
        if let Some(pieces) = &self.pieces {
            return self.surfaces_of(pieces);
        }
        match self.libraries.launch_surfaces(
            &self.role,
            &self.folder,
            self.trusted,
            (&self.held.asked, &self.held.leave_out),
        ) {
            Some(carried) => Ok(carried.surfaces),
            None if self.expects => Err(self.unreadable()),
            None => Ok(LaunchSurfaces::default()),
        }
    }

    fn unreadable(&self) -> String {
        format!(
            "the library of {} cannot be read now, so what the role {} brings cannot be given",
            self.folder.display(),
            self.role
        )
    }

    fn surfaces_of(&self, pieces: &Pieces) -> Result<LaunchSurfaces, String> {
        let named = |piece: &words_v2::domain::Piece| piece.name.clone();
        let mut brings = Brings {
            deny_tools: pieces.denied.iter().map(|d| d.text.clone()).collect(),
            ..Brings::default()
        };
        for piece in &pieces.commands {
            brings
                .commands
                .push(Named::new(&named(piece), start_pieces::to_command(piece)?));
        }
        for piece in &pieces.skills {
            brings.skills.push(Named::new(
                &named(piece),
                start_pieces::to_skill(&piece.name, piece)?,
            ));
        }
        for piece in &pieces.hooks {
            brings
                .hooks
                .push(Named::new(&named(piece), start_pieces::to_hook(piece)?));
        }
        if !self.ordered.is_empty() {
            let servers = self
                .libraries
                .launch_servers(
                    &self.role,
                    &self.folder,
                    self.trusted,
                    (&self.held.asked, &self.held.leave_out),
                )
                .ok_or_else(|| self.unreadable())?;
            brings.servers = servers
                .into_iter()
                .filter(|s| self.ordered.iter().any(|o| o.name == s.item.name))
                .collect();
        }
        Ok(self.libraries.program().carry(&brings).surfaces)
    }
}

#[cfg(test)]
#[path = "brought.test.rs"]
mod tests;
