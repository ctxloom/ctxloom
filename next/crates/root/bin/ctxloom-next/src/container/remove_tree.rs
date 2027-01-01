//! Taking away a directory that something else made, however deep it is and whatever rights it took away: by steps relative to an open
//! directory, never by a path that names the whole way, following no link, with two directories open at a time.
//!
//! The library call that does this for the rest of the program holds a directory open for each level it is in, so a tree as deep as a
//! process has files fails with "too many open files", and a path beyond what the system takes in a path cannot be named at all. Here the
//! way down is kept as names, and the way up is by `..` of the directory that is open.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::io;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::Path;

/// What opens a directory to read and to step from: no link is followed at the last name.
const OPEN_DIR: libc::c_int =
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;

fn c_name(name: &OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

fn checked(ret: libc::c_int) -> io::Result<libc::c_int> {
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret)
    }
}

fn open_at(parent: libc::c_int, name: &CStr) -> io::Result<OwnedFd> {
    // SAFETY: `name` is a NUL-ended string, `parent` an open directory of this process; the descriptor that comes back is ours.
    let fd = checked(unsafe { libc::openat(parent, name.as_ptr(), OPEN_DIR) })?;
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn unlink_at(parent: libc::c_int, name: &CStr, flags: libc::c_int) -> io::Result<()> {
    // SAFETY: as in `open_at`.
    checked(unsafe { libc::unlinkat(parent, name.as_ptr(), flags) }).map(|_| ())
}

/// Whether `error` says that the name is a directory (what `unlinkat` without `AT_REMOVEDIR` answers for one).
fn is_directory(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EISDIR | libc::EPERM))
}

/// One pass over the entries of `dir`: every entry that is not a directory is taken away; the first directory found is returned by name.
/// `None` when the pass ended and no directory is in it.
fn sweep(dir: &OwnedFd) -> io::Result<Option<OsString>> {
    // SAFETY: the duplicate is ours until `closedir` takes it; `readdir` returns entries that live until the next call.
    let copy = checked(unsafe { libc::dup(dir.as_raw_fd()) })?;
    let stream = unsafe { libc::fdopendir(copy) };
    if stream.is_null() {
        let error = io::Error::last_os_error();
        unsafe { libc::close(copy) };
        return Err(error);
    }
    let mut found = None;
    let mut failure = None;
    loop {
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_owned();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        match unlink_at(dir.as_raw_fd(), &name, 0) {
            Ok(()) => {}
            Err(e) if is_directory(&e) => {
                found = Some(OsString::from_vec(name.into_bytes()));
                break;
            }
            Err(e) => {
                failure = Some(e);
                break;
            }
        }
    }
    unsafe { libc::closedir(stream) };
    match failure {
        Some(e) => Err(e),
        None => Ok(found),
    }
}

/// Everything in the open directory `dir` goes, and the directories below it, a level at a time. `dir` itself stays.
fn empty(dir: OwnedFd) -> io::Result<()> {
    let mut here = dir;
    let mut way: Vec<OsString> = Vec::new();
    loop {
        match sweep(&here)? {
            Some(child) => {
                let name = c_name(&child)?;
                // A directory whose rights were taken away is given them back: the person's own, and the agent's no more.
                // SAFETY: as in `open_at`; the directory was found by `sweep` as what it is, not a link.
                let _ = unsafe { libc::fchmodat(here.as_raw_fd(), name.as_ptr(), 0o700, 0) };
                let below = open_at(here.as_raw_fd(), &name)?;
                way.push(child);
                here = below;
            }
            None => {
                // Nothing is left but what the pass could not see go: another pass finds the directory empty, or the last was clean.
                let Some(child) = way.pop() else {
                    return Ok(());
                };
                let up = open_at(here.as_raw_fd(), c"..")?;
                let name = c_name(&child)?;
                drop(here);
                unlink_at(up.as_raw_fd(), &name, libc::AT_REMOVEDIR)?;
                here = up;
            }
        }
    }
}

/// `dir` and all that it holds go. A link at `dir` is taken away as a link. What cannot be taken away is the error, with nothing said of
/// the path but what the system says.
pub(crate) fn remove_tree(dir: &Path) -> io::Result<()> {
    let parent = dir.parent().unwrap_or_else(|| Path::new("/"));
    let Some(last) = dir.file_name() else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    let parent = open_at(libc::AT_FDCWD, &c_name(parent.as_os_str())?)?;
    let name = c_name(last)?;
    match unlink_at(parent.as_raw_fd(), &name, 0) {
        Ok(()) => return Ok(()),
        Err(e) if is_directory(&e) => {}
        Err(e) => return Err(e),
    }
    // SAFETY: as in `empty`.
    let _ = unsafe { libc::fchmodat(parent.as_raw_fd(), name.as_ptr(), 0o700, 0) };
    empty(open_at(parent.as_raw_fd(), &name)?)?;
    unlink_at(parent.as_raw_fd(), &name, libc::AT_REMOVEDIR)
}

#[cfg(test)]
#[path = "remove_tree.test.rs"]
mod tests;
