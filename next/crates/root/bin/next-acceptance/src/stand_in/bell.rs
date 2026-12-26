//! Named pipes as bells, as `seat-test-support` has them but public to this crate: a process listens on a pipe it made, any
//! process rings it. Nothing polls and nothing sleeps: a listener blocks in a read until somebody writes a byte.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A pipe this process listens on, opened for reading and writing so a read blocks until a ring and never sees an end of
/// file. Removed when dropped.
pub struct Bell {
    path: PathBuf,
    file: File,
}

impl Bell {
    /// A new bell in `dir` (made if it is not there), under a name no other process or call has.
    pub fn create(dir: &Path) -> io::Result<Bell> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(dir)?;
        let name = format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = dir.join(name);
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        // SAFETY: `c_path` is a valid NUL-terminated string that outlives the call.
        if unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
        Ok(Bell { path, file })
    }

    /// Blocks until somebody rings.
    pub fn wait(&self) -> io::Result<()> {
        let mut byte = [0u8; 1];
        (&self.file).read_exact(&mut byte)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Rings the pipe at `path`: `true` when a process listens, `false` when it has died or the pipe is gone.
pub fn ring(path: &Path) -> io::Result<bool> {
    match OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    {
        Ok(mut file) => match file.write_all(&[1]) {
            Ok(()) => Ok(true),
            // A full pipe is a bell rung and not yet heard.
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(true),
            Err(e) => Err(e),
        },
        Err(e) if e.raw_os_error() == Some(libc::ENXIO) || e.kind() == io::ErrorKind::NotFound => {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Rings every bell of `dir`, and removes those whose listener has died.
pub fn ring_all(dir: &Path) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let path = entry?.path();
        if !ring(&path)? {
            let _ = std::fs::remove_file(&path);
        }
    }
    Ok(())
}

/// Rings every bell of `dir` (see [`ring_all`]); named for callers outside the stand-in.
pub fn ring_all_in(dir: &Path) -> io::Result<()> {
    ring_all(dir)
}
