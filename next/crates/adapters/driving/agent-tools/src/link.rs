use std::fmt;
use std::path::Path;

use file_system::Fs;
use local_record::Record;
use process_env::EnvSnapshot;

use crate::error::ToolsError;

/// The variable that names the file holding the door's record: where the runner is, the
/// certificate to trust and the key of this one run.
///
/// The file, not the key, is what the environment holds: a process list shows neither, and the file is
/// the runner's to write for its owner alone.
pub const DOOR_VARIABLE: &str = "CTXLOOM_DOOR";

/// The way to the runner's door, as the runner wrote it for this run's agent.
#[derive(Clone)]
pub struct Link {
    pub(crate) record: Record,
}

impl Link {
    /// The link the environment names: the file at `DOOR_VARIABLE`, read through `fs`.
    pub fn from_environment(env: &EnvSnapshot, fs: &dyn Fs) -> Result<Link, ToolsError> {
        let path = env
            .non_empty(DOOR_VARIABLE)
            .ok_or_else(|| ToolsError::NoDoor {
                variable: DOOR_VARIABLE.to_owned(),
            })?;
        Link::from_file(fs, Path::new(path))
    }

    /// The link the file at `path` holds.
    pub fn from_file(fs: &dyn Fs, path: &Path) -> Result<Link, ToolsError> {
        let shown = path.display().to_string();
        let bytes = fs.read(path).map_err(|e| ToolsError::DoorUnreadable {
            path: shown.clone(),
            ext_err_txt: e.to_string(),
        })?;
        Link::from_bytes(&bytes, &shown)
    }

    /// The link of a record's bytes; `path` is only what an error names.
    pub fn from_bytes(bytes: &[u8], path: &str) -> Result<Link, ToolsError> {
        Record::decode(bytes)
            .map(|record| Link { record })
            .ok_or_else(|| ToolsError::DoorMalformed {
                path: path.to_owned(),
            })
    }
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("endpoint", &self.record.endpoint.url())
            .field("key", &"<redacted>")
            .finish()
    }
}
