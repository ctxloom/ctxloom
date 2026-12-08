//! The pseudo-terminal port: a program run on a terminal of a fixed size,
//! as a person at that terminal sees it and types to it.
//!
//! Nothing here names an operating system. An adapter implements
//! [`PseudoTerminals`] (pty-unix, on `pty-process`; a ConPTY one may follow)
//! and the composition picks one by cargo feature; code that drives a
//! terminal (the acceptance harness, a screen parser) depends on this crate
//! alone.
//!
//! What the program prints is read as [`Chunk`]s: the bytes of one read,
//! with the time since the spawn they arrived at, so a recording can replay
//! them at their real pace.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// A terminal's size, in character cells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
}

/// What to run on a new terminal.
///
/// The program sees exactly `env`: nothing of the spawning process's own
/// environment is inherited, so a run is the same wherever it is made. Its
/// standard input, output and error are the terminal.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Spawn {
    /// The program, by path or by a name looked up on the `PATH` in `env`.
    pub program: OsString,
    /// Its arguments, the program's name not among them.
    pub args: Vec<OsString>,
    /// Its whole environment, in order (a later name replaces an earlier).
    pub env: Vec<(OsString, OsString)>,
    /// Its working directory; none for the spawner's own.
    pub cwd: Option<PathBuf>,
    /// The terminal's size from the start, before the program draws.
    pub size: Size,
}

/// What one read of the terminal gave: the bytes, as printed, and when they
/// came, counted from the spawn.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Chunk {
    pub at: Duration,
    pub bytes: Vec<u8>,
}

/// How the program ended: its exit code, or none when it had none (ended by
/// a signal, or by a kill).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Exit {
    pub code: Option<i32>,
}

/// The terminal's output, read on a thread of its own.
pub trait Output: Send {
    /// The next chunk, blocking until one comes; none once the terminal has
    /// closed (the program, and everything holding the terminal, ended). A
    /// closed terminal stays closed.
    ///
    /// # Errors
    /// A read that failed for another reason than the close.
    fn next_chunk(&mut self) -> io::Result<Option<Chunk>>;
}

/// A program running on a pseudo-terminal. Dropping it kills the program.
pub trait PseudoTerminal: Send {
    /// The output, taken once: a second call gives none.
    fn output(&mut self) -> Option<Box<dyn Output>>;

    /// Type `bytes` to the program, as keys (Enter is `\r`).
    ///
    /// # Errors
    /// The terminal could not be written (it closed).
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Change the terminal's size; the program is told as a terminal tells
    /// it.
    ///
    /// # Errors
    /// The size could not be set.
    fn resize(&mut self, size: Size) -> io::Result<()>;

    /// Wait at most `within` for the program to end: how it ended, or none
    /// while it still runs.
    ///
    /// # Errors
    /// The program could not be waited for.
    fn wait(&mut self, within: Duration) -> io::Result<Option<Exit>>;

    /// End the program now. Killing one that already ended is no error.
    ///
    /// # Errors
    /// The program could not be signalled.
    fn kill(&mut self) -> io::Result<()>;
}

/// What makes terminals: an adapter.
pub trait PseudoTerminals: Send + Sync {
    /// Run `spawn` on a new terminal.
    ///
    /// # Errors
    /// [`io::ErrorKind::Unsupported`] when this adapter cannot make a
    /// terminal on this host or in this build, its message saying why; any
    /// other kind when the terminal or the program could not be started.
    fn spawn(&self, spawn: &Spawn) -> io::Result<Box<dyn PseudoTerminal>>;
}
