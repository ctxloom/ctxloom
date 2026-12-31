//! The id of the image that ctxloom built for a proxy: a file for each runtime and proxy, in a directory that only ctxloom writes.

use std::path::PathBuf;
use std::sync::Arc;

use container_ports::{RecordedImages, Runtime, RuntimeError};
use file_system::{Fs, Perms};
use os::Mode;

pub struct FileRecordedImages {
    fs: Arc<dyn Fs>,
    dir: PathBuf,
}

impl FileRecordedImages {
    pub fn new(fs: Arc<dyn Fs>, dir: PathBuf) -> FileRecordedImages {
        FileRecordedImages { fs, dir }
    }

    fn path(&self, runtime: Runtime, proxy: &str) -> Result<PathBuf, RuntimeError> {
        let plain =
            !proxy.is_empty() && proxy.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !plain {
            return Err(files(&self.dir, "a proxy name that is no file name"));
        }
        Ok(self.dir.join(format!("{}-{proxy}", runtime.name())))
    }
}

fn files(path: &std::path::Path, why: &str) -> RuntimeError {
    RuntimeError::Files {
        path: path.display().to_string(),
        ext_err_txt: why.to_owned(),
    }
}

impl RecordedImages for FileRecordedImages {
    fn record(&self, runtime: Runtime, proxy: &str, id: &str) -> Result<(), RuntimeError> {
        let path = self.path(runtime, proxy)?;
        self.fs
            .create_dir_all(&self.dir, Mode::DIR)
            .map_err(|e| files(&self.dir, &e.to_string()))?;
        // Only the person's own account writes it, and no other reads it for another purpose.
        self.fs
            .write_atomic(&path, id.as_bytes(), Perms::Exact(Mode::from_bits(0o600)))
            .map_err(|e| files(&path, &e.to_string()))
    }

    fn recorded(&self, runtime: Runtime, proxy: &str) -> Result<Option<String>, RuntimeError> {
        let path = self.path(runtime, proxy)?;
        match self.fs.read_to_string(&path) {
            Ok(text) => Ok(Some(text.trim().to_owned()).filter(|t| !t.is_empty())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(files(&path, &e.to_string())),
        }
    }
}

#[cfg(test)]
#[path = "proxy_images.test.rs"]
mod tests;
