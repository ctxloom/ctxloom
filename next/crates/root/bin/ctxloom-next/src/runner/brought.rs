//! What a role brings besides its fragments (commands, skills, servers, hooks), as the runner that launches the agent makes it from the
//! library's files, just before the launch. The daemon decided which items are given and whether the project is trusted; it never sends
//! the items themselves: a server's entry can hold a secret, and a skill can be larger than a message may be. They go from the files into
//! the worker's own home through the program's adapter, and nowhere else.

use std::path::PathBuf;

use engine_ports::LaunchSurfaces;

use crate::library::Libraries;

pub(super) struct Brought {
    libraries: Libraries,
    /// What the companions of this run brought, and what her settings leave out of the role.
    held: super::asked::Held,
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
            held: super::asked::Held::default(),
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
        }
    }

    /// For a run of the new core, whose start holds what the role brings by name and content id: the daemon judged these, and whether the
    /// project is trusted is what the process says until the launch carries it.
    pub(super) fn of_launch(
        libraries: Libraries,
        launch: &words_v2::domain::Launch,
        trusted: bool,
    ) -> Brought {
        let piece = |kind: &str, name: &str, id: &str| Judged {
            kind: kind.to_owned(),
            bundle: String::new(),
            name: name.to_owned(),
            id: id.to_owned(),
        };
        let mut ordered: Vec<Judged> = Vec::new();
        for (kind, pieces) in [
            ("command", &launch.commands),
            ("skill", &launch.skills),
            ("hook", &launch.hooks),
            ("denial", &launch.denied),
        ] {
            ordered.extend(pieces.iter().map(|p| piece(kind, &p.name, &p.id)));
        }
        ordered.extend(
            launch
                .servers
                .iter()
                .map(|s| piece("server", &s.name, &s.id)),
        );
        Brought {
            libraries,
            held: super::asked::Held::default(),
            role: launch.opening.role.clone(),
            folder: PathBuf::from(&launch.opening.directory),
            trusted,
            expects: !(launch.commands.is_empty()
                && launch.skills.is_empty()
                && launch.hooks.is_empty()
                && launch.servers.is_empty()),
            ordered: ordered
                .into_iter()
                .filter(|j| COMPARED.contains(&j.kind.as_str()))
                .collect(),
        }
    }

    /// Whether the servers, hooks and denials that the launch would give are those that the daemon judged and ordered: compared by the
    /// id of their content. What the daemon ordered and the files no longer have (a guard whose file is gone), what they have and it did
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
            // What the companions of the run brought is the runner's own addition: the daemon judged none of it, and it is not compared.
            .filter(|i| !i.source.starts_with("companion "))
            .filter(|i| i.state == loadout::State::Given && COMPARED.contains(&i.kind.word()))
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

    /// This, for a run whose companions were asked.
    pub(super) fn with(mut self, held: super::asked::Held) -> Brought {
        self.held = held;
        self
    }

    /// What the agent is given, from the files as they are now. A library that cannot be read now, for a role that was to bring
    /// something, is a start that does not happen (and is tried again): the agent must not run without a guard that it was to have.
    pub(super) fn surfaces(&self) -> Result<LaunchSurfaces, String> {
        match self.libraries.launch_surfaces(
            &self.role,
            &self.folder,
            self.trusted,
            (&self.held.asked, &self.held.leave_out),
        ) {
            Some(carried) => Ok(carried.surfaces),
            None if self.expects => Err(format!(
                "the library of {} cannot be read now, so what the role {} brings cannot be given",
                self.folder.display(),
                self.role
            )),
            None => Ok(LaunchSurfaces::default()),
        }
    }
}

#[cfg(test)]
#[path = "brought.test.rs"]
mod tests;
