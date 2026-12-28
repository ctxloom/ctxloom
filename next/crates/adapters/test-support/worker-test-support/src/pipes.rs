//! Named pipes as bells: a process listens on one it made, and any process may ring it.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A pipe that this process listens on. It is opened for reading and writing, so it never reads the end of a file and a
/// read blocks until somebody rings. Removed when dropped.
pub struct Pipe {
    path: PathBuf,
    file: File,
}

impl Pipe {
    /// A new pipe in `dir`, under a name no other process or call has. `dir` is made if it is not there.
    pub fn create(dir: &Path) -> io::Result<Pipe> {
        Pipe::create_with(dir, || ())
    }

    /// [`Pipe::create`], with a call at the point where the pipe is made and not yet opened.
    fn create_with(dir: &Path, between: impl FnOnce()) -> io::Result<Pipe> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(dir)?;
        let name = format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        // Made and opened under a hidden name, then put in place: a pipe that is made and not yet opened has no reader, and
        // whoever rang the directory in between would take it for a dead process's and remove it.
        let hidden = dir.join(format!(".{name}"));
        let path = dir.join(name);
        let c_path = CString::new(hidden.as_os_str().as_bytes())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        // SAFETY: `c_path` is a valid NUL-terminated string that outlives the call.
        if unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) } != 0 {
            return Err(io::Error::last_os_error());
        }
        between();
        let file = OpenOptions::new().read(true).write(true).open(&hidden)?;
        std::fs::rename(&hidden, &path)?;
        Ok(Pipe { path, file })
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

impl Drop for Pipe {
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
            // A full pipe is a bell that has been rung and not yet heard.
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(true),
            Err(e) => Err(e),
        },
        Err(e) if e.raw_os_error() == Some(libc::ENXIO) || e.kind() == io::ErrorKind::NotFound => {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Whether a process listens on the pipe at `path`, without ringing it.
fn listened_to(path: &Path) -> bool {
    OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .is_ok()
}

/// The paths of the pipes of `dir`, without those still being made (their names begin with a dot).
fn pipes_of(dir: &Path) -> io::Result<Vec<PathBuf>> {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter(|e| !matches!(e, Ok(e) if e.file_name().as_bytes().starts_with(b".")))
            .map(|e| e.map(|e| e.path()))
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Rings every pipe of `dir` that is listened to, and removes those whose process has died. Returns how many it rang.
pub fn ring_all(dir: &Path) -> io::Result<usize> {
    let mut rang = 0;
    for path in pipes_of(dir)? {
        match ring(&path)? {
            true => rang += 1,
            false => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(rang)
}

/// Blocks until `wanted` pipes of `pipes` are listened to. A process that comes to listen rings the pipes of `bells`, so
/// this one looks again when something changed and at no other time.
pub fn wait_for_listeners(pipes: &Path, bells: &Path, wanted: usize) -> io::Result<()> {
    let bell = Pipe::create(bells)?;
    // Listening first, then looking: a pipe that appears between the two has rung this bell.
    while pipes_of(pipes)?.iter().filter(|p| listened_to(p)).count() < wanted {
        bell.wait()?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "pipes.test.rs"]
mod tests;
