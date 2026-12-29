//! What a role brings besides its fragments (commands, skills, servers, hooks), as the runner that launches the agent makes it from the
//! library's files, just before the launch. The daemon decided which items are given and whether the project is trusted; it never sends
//! the items themselves: a server's entry can hold a secret, and a skill can be larger than a message may be. They go from the files into
//! the worker's own home through the program's adapter, and nowhere else.

use std::path::PathBuf;

use engine_ports::LaunchSurfaces;

use crate::library::Libraries;

pub(super) struct Brought {
    libraries: Libraries,
    role: String,
    /// The folder whose library the role is read from.
    folder: PathBuf,
    /// The daemon's decision for this start.
    trusted: bool,
    /// The daemon said that the role brings something that is given: not being able to make it is then no small matter.
    expects: bool,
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
            role: loadout.role.clone(),
            folder: PathBuf::from(folder),
            trusted: loadout.trusted,
            expects: loadout.items.iter().any(|item| {
                item.state == "given"
                    && ["command", "skill", "server", "hook"].contains(&item.kind.as_str())
            }),
        }
    }

    /// What the agent is given, from the files as they are now. A library that cannot be read now, for a role that was to bring
    /// something, is a start that does not happen (and is tried again): the agent must not run without a guard that it was to have.
    pub(super) fn surfaces(&self) -> Result<LaunchSurfaces, String> {
        match self
            .libraries
            .launch_surfaces(&self.role, &self.folder, self.trusted)
        {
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
