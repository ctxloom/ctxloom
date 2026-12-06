//! The seam through which another crate's commands join the command line:
//! the library commands (S1) are one, the sessions' another. This crate parses
//! the whole line (so help, usage errors and the exit ladder are one
//! behaviour) and hands the extension's noun its matches; the extension
//! answers, and its errors are reported like any other.

use std::io::Write;

use clap::Command;
use client_args::Flags;
use ctxloom_presentation::{Answering, Speaker};

pub use cli_support::{Exit, Failure};

/// One command, with the global flags the library's use cases take.
pub type Call<'a> = cli_support::Call<'a, Flags>;

/// A group of nouns another crate owns.
pub trait Extension {
    /// The nouns it adds to the command, each already shaped (its verbs, its
    /// default verb, no `help` command).
    fn nouns(&self) -> Vec<Command>;

    /// How the command `call` names answers: one document, a stream of
    /// them (a failure ends it with a line carrying its `error`), or on a
    /// protocol's standard output (its notes and failure on the error
    /// stream).
    fn answering(&self, call: &Call<'_>) -> Answering {
        let _ = call;
        Answering::Document
    }

    /// Run `noun`, saying through `speaker`. Its exit on success: ok, a
    /// distinguishing success (would change, said only under
    /// `--detailed-exitcode`), or fatal findings that followed an answer that
    /// was still printed.
    fn run(
        &mut self,
        noun: &str,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure>;
}

/// No extension: the command line holds only this crate's own commands.
pub struct NoExtension;

impl Extension for NoExtension {
    fn nouns(&self) -> Vec<Command> {
        Vec::new()
    }

    fn run(
        &mut self,
        _noun: &str,
        _call: &Call<'_>,
        _speaker: &Speaker<'_>,
        _out: &mut dyn Write,
        _err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        Ok(Exit::OK)
    }
}
