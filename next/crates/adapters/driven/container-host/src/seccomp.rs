//! Docker's default list of system calls, carried with ctxloom and named at the creation of every container of ctxloom's own, whichever
//! runtime makes it: podman's own list is wider (it lets an agent make namespaces, mount, and open the kind of socket by which this year's
//! faults were used), and a runtime's own configuration can name another. The file is the one of `moby/profiles`, unchanged
//! (`seccomp/SOURCE.md` says which commit, and its licence lies beside it).

use std::path::{Path, PathBuf};

use file_system::{Fs, Perms};
use os::Mode;
use sha2::{Digest, Sha256};

/// The list, as Docker keeps it.
pub const PROFILE: &str = include_str!("../seccomp/default.json");
/// Its SHA-256 (hexadecimal), which a test holds to the bytes above and to `seccomp/SOURCE.md`.
pub const SHA256: &str = "3320527d4568265ac97a077609b1bfd4cfd0d789eeb9239b7e094b1526675406";
/// The commit of `moby/profiles` that it is from; `seccomp/SOURCE.md` names it too, and a test holds the two together.
#[cfg(test)]
pub const COMMIT: &str = "9ee3204f0d0cfa19ca2c6a7b0fcf5a2b353954ae";

/// The hexadecimal SHA-256 of `bytes`.
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The list as a file that the runtime is given the path of: named by what it holds, and written again if what is there is not it (a
/// file that was changed or cut short). `scratch` is ctxloom's own directory; nothing a box sees.
///
/// # Errors
/// The directory or the file could not be made or written.
pub fn put(fs: &dyn Fs, scratch: &Path) -> std::io::Result<PathBuf> {
    let at = scratch.join(format!("seccomp-{}.json", &SHA256[..16]));
    let there = fs.read(&at).is_ok_and(|bytes| digest(&bytes) == SHA256);
    if !there {
        fs.create_dir_all(scratch, Mode::DIR)?;
        fs.write_atomic(&at, PROFILE.as_bytes(), Perms::Exact(Mode::FILE))?;
    }
    Ok(at)
}

#[cfg(test)]
#[path = "seccomp.test.rs"]
mod tests;
