//! Where the supervisor and what it keeps put their files, below the data directory the caller gives. [inferred] A
//! stand-in until the host's own places exist: only this file names a path, so replacing it replaces them all.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Places {
    data: PathBuf,
}

/// The files of one program the supervisor keeps.
#[derive(Clone, Debug)]
pub struct KeptFiles {
    /// Held by the program for its life (the supervisor hands it down as its standard input), free the moment it ends.
    pub lock: PathBuf,
    /// Its number and start time.
    pub record: PathBuf,
    /// Where its output goes.
    pub log: PathBuf,
}

impl Places {
    /// The places below `data`, an absolute path.
    pub fn new(data: &Path) -> Places {
        Places {
            data: data.to_path_buf(),
        }
    }

    pub fn data(&self) -> &Path {
        &self.data
    }

    fn supervisor_dir(&self) -> PathBuf {
        self.data.join("supervisor")
    }

    /// Held by the supervisor for its life.
    pub fn supervisor_lock(&self) -> PathBuf {
        self.supervisor_dir().join("supervisor.lock")
    }

    pub fn supervisor_record(&self) -> PathBuf {
        self.supervisor_dir().join("supervisor.proc")
    }

    /// Exists from the moment a stop on purpose is asked, until the next supervisor starts.
    pub fn stop_mark(&self) -> PathBuf {
        self.supervisor_dir().join("stop")
    }

    pub fn kept(&self, name: &str) -> KeptFiles {
        let dir = self.supervisor_dir();
        KeptFiles {
            lock: dir.join(format!("{name}.lock")),
            record: dir.join(format!("{name}.proc")),
            log: dir.join(format!("{name}.log")),
        }
    }

    /// The bus's directory: its config, its key, its address, its JetStream store.
    pub fn bus_dir(&self) -> PathBuf {
        self.data.join("bus")
    }

    pub fn bus_key(&self) -> PathBuf {
        self.bus_dir().join("key")
    }

    /// Where the daemon says its health service listens.
    pub fn health_addr(&self) -> PathBuf {
        self.data.join("daemon").join("health.addr")
    }
}
