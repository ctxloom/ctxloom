//! The ctxloom command line (D28): arguments parsed into commands, answers
//! written as json or text, errors as words or as the envelope.
//!
//! - Noun-verb, with `-h` at every depth and no `help` command; an unknown
//!   verb is an error that says "Did you mean" and lists the verbs there are.
//!   `--help` under an asked `--format json` is the envelope `ctxloom.cli.v1.Help`
//!   (path, about, arguments, flags, subcommands), read from clap's `Command`.
//! - `--format` is `json` or `text` (presentation's [`Format`]),
//!   json off a terminal; any other value is refused, whatever it once was.
//! - Under json an invocation prints ONE document on stdout, `{tidemark,
//!   source, type, value, notes, error}`: a failure is its `error` (with no
//!   `value`, unless the answer is itself the failure, as a doctor's is), and
//!   what was noticed is its `notes`. Under text the answer is on stdout and
//!   notes and errors are words on stderr: `ctxloom: <message>`, then
//!   `  fix: <remedy>` where its catalog has one. A command that owns stdout
//!   for a protocol (`hook`, `mcp serve`) or whose stderr is a log
//!   (`daemon serve`, `daemon supervise`) prints its notes and failure as one
//!   JSON line each on stderr.
//! - Exit codes (rulings 149, 152, 153): 0 ok, 1 would change (only under
//!   `--detailed-exitcode`), 10 failed, 20 refused, 21 fatal findings, 128+n
//!   a signal.
//! - `-v` is accepted everywhere and changes no output.
//! - With the `test-support` feature, `diagnostic_samples` (the hidden `test`
//!   commands are the wiring's, mounted as an extension).

mod commands;
mod error;
mod extension;
mod run;

pub use commands::{command, shaped, PROG};
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{CliError, EN_US};
pub use extension::{Call, Exit, Extension, Failure, NoExtension};
pub use presentation::Catalog;
pub use run::{run, Context, Services};

#[cfg(test)]
#[path = "run.test.rs"]
mod tests;
