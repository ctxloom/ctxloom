use std::path::{Path, PathBuf};

use engine_ports::DATA_DIR_VARIABLE;
use file_system::{Fs, Perms};
use os::Mode;
use process_env::EnvSnapshot;
use seat_ports::SeatName;
use tree_ports::valid_seat;

use crate::HostError;

/// The data directory of the new program, under the home, while today's `~/.ctxloom` is another's.
pub const DEFAULT_DIR: &str = ".ctxloom-next";

/// Every path under the data directory, and the only place one is built. A directory that this makes is
/// `0700`; a file that holds a key is written `0600`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    root: PathBuf,
}

impl Places {
    /// The data directory at `root`, which must be absolute.
    pub fn at(root: impl Into<PathBuf>) -> Result<Places, HostError> {
        let root = root.into();
        match root.is_absolute() {
            true => Ok(Places { root }),
            false => Err(HostError::RelativeDataDir {
                path: root.display().to_string(),
            }),
        }
    }

    /// Where the data directory is: the setting, else `CTXLOOM_DATA_DIR` (the directory itself, as today's
    /// ctxloom reads it), else [`DEFAULT_DIR`] under `HOME`. A variable that is set and empty is not set.
    ///
    /// [inferred] The account's home from the system's database is not asked when `HOME` is missing, as
    /// today's CLI (not its daemon) does not: a program with neither is told so.
    pub fn resolve(setting: Option<&Path>, env: &EnvSnapshot) -> Result<Places, HostError> {
        if let Some(path) = setting {
            return Places::at(path);
        }
        if let Some(path) = env.non_empty(DATA_DIR_VARIABLE) {
            return Places::at(PathBuf::from(path));
        }
        match env.home() {
            Some(home) => Places::at(Path::new(home).join(DEFAULT_DIR)),
            None => Err(HostError::NoDataDir),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The daemon's own files.
    pub fn daemon_dir(&self) -> PathBuf {
        self.root.join("daemon")
    }

    /// The message bus' files: its store and its key.
    pub fn bus_dir(&self) -> PathBuf {
        self.root.join("bus")
    }

    /// One JSON file for each role.
    pub fn roles_dir(&self) -> PathBuf {
        self.root.join("roles")
    }

    pub fn role_file(&self, role: &str) -> Result<PathBuf, HostError> {
        Ok(self.roles_dir().join(format!("{}.json", name(role)?)))
    }

    /// The worktrees of child seats: outside every repository.
    pub fn trees_dir(&self) -> PathBuf {
        self.root.join("trees")
    }

    pub fn seats_dir(&self) -> PathBuf {
        self.root.join("seats")
    }

    /// Everything of one seat: its lock, its log, its home.
    pub fn seat_dir(&self, seat: &SeatName) -> Result<PathBuf, HostError> {
        Ok(self.seats_dir().join(name(seat.as_str())?))
    }

    /// The file that is locked while the seat's runner lives.
    pub fn runner_lock(&self, seat: &SeatName) -> Result<PathBuf, HostError> {
        Ok(self.seat_dir(seat)?.join("runner.lock"))
    }

    /// What the seat's runner says on its output and its error output: appended to over its runs.
    pub fn runner_log(&self, seat: &SeatName) -> Result<PathBuf, HostError> {
        Ok(self.seat_dir(seat)?.join("runner.log"))
    }

    /// The configuration folder of the seat's agent program (Claude's `CLAUDE_CONFIG_DIR`).
    pub fn seat_home(&self, seat: &SeatName) -> Result<PathBuf, HostError> {
        Ok(self.seat_dir(seat)?.join("home"))
    }

    /// Makes `dir` and every folder above it that is not there, each `0700`. Only under the data directory.
    pub fn make_dir(&self, fs: &dyn Fs, dir: &Path) -> Result<(), HostError> {
        self.inside(dir)?;
        fs.create_dir_all(dir, Mode::from_bits(0o700))
            .map_err(|e| HostError::files(dir, &e))
    }

    /// Writes a file that holds a key, `0600`, whole or not at all. Only under the data directory.
    pub fn write_private(&self, fs: &dyn Fs, file: &Path, bytes: &[u8]) -> Result<(), HostError> {
        self.inside(file)?;
        if let Some(dir) = file.parent() {
            self.make_dir(fs, dir)?;
        }
        fs.write_atomic(file, bytes, Perms::Exact(Mode::PRIVATE_FILE))
            .map_err(|e| HostError::files(file, &e))
    }

    fn inside(&self, path: &Path) -> Result<(), HostError> {
        let plain = path.starts_with(&self.root)
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));
        match plain {
            true => Ok(()),
            false => Err(HostError::Outside {
                path: path.display().to_string(),
            }),
        }
    }
}

/// A name that can be one folder or file name: never a way out of its folder.
fn name(name: &str) -> Result<&str, HostError> {
    match valid_seat(name) {
        true => Ok(name),
        false => Err(HostError::BadName {
            name: name.to_owned(),
        }),
    }
}

#[cfg(test)]
#[path = "places.test.rs"]
mod tests;
