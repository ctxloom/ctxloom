//! The pseudo-terminal port ([`pty_ports`]) on a Unix pty, by the
//! `pty-process` crate's blocking API.
//!
//! The pty is compiled in by this crate's `pty-process` feature (the
//! binary's `pty-unix` feature turns it on). Without it this adapter still
//! builds, everywhere, and refuses every spawn as
//! [`std::io::ErrorKind::Unsupported`], naming the feature: a terminal test
//! is ignored in such a build, and one run anyway fails, saying why;
//! neither passes unrun.
//!
//! The program is the session leader of the pty's session, the pty its
//! controlling terminal; it sees only the environment it is given. The
//! output is read from the pty's master side; once nothing holds the
//! terminal any more, the read fails with EIO (Linux) or reads nothing,
//! either of which is the close.

use std::io;

use pty_ports::{PseudoTerminal, PseudoTerminals, Spawn};

#[cfg(feature = "pty-process")]
mod unix;

/// Terminals on a Unix pty.
#[derive(Clone, Copy, Default, Debug)]
pub struct UnixTerminals;

/// Why a spawn is refused in a build without the pty.
pub const NOT_BUILT: &str =
    "this build has no Unix pty: the pty-unix adapter's `pty-process` feature is off";

impl PseudoTerminals for UnixTerminals {
    fn spawn(&self, spawn: &Spawn) -> io::Result<Box<dyn PseudoTerminal>> {
        #[cfg(feature = "pty-process")]
        {
            unix::spawn(spawn)
        }
        #[cfg(not(feature = "pty-process"))]
        {
            let _ = spawn;
            Err(io::Error::new(io::ErrorKind::Unsupported, NOT_BUILT))
        }
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
