//! The `store` command as a driving adapter: arguments in, answers out.
//!
//! ```text
//! ctxloom store export [--to <dir>]
//! ```
//!
//! It is a client of the user's daemon ([`daemon_api_client::StoreWrites`]),
//! the store's one writer, which reads the store and writes the export's
//! directory itself (ONE WRITER). A directory named is resolved to an
//! ABSOLUTE path here, against the directory the command was run in, because
//! the daemon's own directory is not the caller's; none named, the daemon
//! writes beside the store. An export reads the store and destroys nothing,
//! so it is in every build.

mod commands;
mod fault;
mod text;

use std::io::Write;
use std::path::{Path, PathBuf};

use cli_support::{Exit, ExitClass};
use coded_diagnostic::Diagnostic;
use ctxloom_presentation::Speaker;
use daemon_api_client::{CallError, StoreWrites};

pub use commands::{command, NOUN};
#[cfg(any(test, feature = "test-support"))]
pub use fault::diagnostic_samples;
pub use fault::{CliFault, EN_US};

pub use cli_support::{Call, Failure};

fn failure(cause: impl Diagnostic + 'static, exit: Exit) -> Failure {
    Failure::new(cause, exit)
}

/// A call to the daemon that came to nothing: its diagnostic and its exit.
fn called(error: CallError) -> Failure {
    let exit = error.exit();
    let refusals = error.refusals();
    Failure::new(error, exit).with_refusals(refusals)
}

/// The directory named, as the absolute path the daemon is given: itself
/// when it is absolute, else under `cwd` (none known: refused).
fn absolute(given: &str, cwd: Result<&Path, &std::io::Error>) -> Result<PathBuf, Failure> {
    match cwd {
        Ok(cwd) => Ok(cwd.join(given)),
        Err(_) if Path::new(given).is_absolute() => Ok(PathBuf::from(given)),
        Err(error) => Err(failure(
            CliFault::NoDirectory {
                dir: given.to_string(),
                ext_err_txt: error.to_string(),
            },
            Exit::FAILED,
        )),
    }
}

/// Run `store` (given the matches of the whole line) on `writes`, a
/// directory named relative to `cwd` (none: the directory is not known and
/// a relative one is refused).
pub fn run<W: StoreWrites, G>(
    writes: &W,
    call: &Call<'_, G>,
    speaker: &Speaker<'_>,
    cwd: Result<&Path, &std::io::Error>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let m = call
        .matches
        .subcommand_matches(NOUN)
        .and_then(|store| store.subcommand_matches("export"))
        .unwrap_or_else(|| unreachable!("the line named store export, its one verb"));
    let dir = m
        .get_one::<String>("to")
        .map(|given| absolute(given, cwd))
        .transpose()?
        .map(|dir| dir.display().to_string());
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            failure(
                CliFault::Runtime {
                    ext_err_txt: e.to_string(),
                },
                Exit::FAILED,
            )
        })?;
    let answer = runtime
        .block_on(writes.export_store(dir.as_deref()))
        .map_err(called)?;
    speaker
        .answer(out, &answer, |out| text::exported(&answer, out))
        .map_err(|e| {
            failure(
                CliFault::Output {
                    ext_err_txt: e.to_string(),
                },
                Exit::FAILED,
            )
        })?;
    Ok(Exit::OK)
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
