//! The `key` commands as a driving adapter: arguments in, answers out, no
//! logic, and no key in either.
//!
//! ```text
//! ctxloom project key export <file>
//! ctxloom project key import <file>
//! ctxloom project key import --replace <file>   (`ctxloom-purge` only)
//! ```
//!
//! Each is a client of the user's daemon ([`daemon_api_client::KeyWrites`]),
//! which holds the keys and reads or writes the file itself (ONE WRITER): the
//! key is in no request, no answer, no log and no argument vector, and the
//! answer names it by its public id. The file is resolved to an ABSOLUTE
//! path here, against the directory the command was run in, because the
//! daemon's own directory is not the caller's.
//!
//! `--replace` installs a key over the project's own and so makes what the
//! old key sealed unreadable. Not available in the default `ctxloom` build;
//! this verb exists only in `ctxloom-purge`: the default build shows the flag
//! and refuses it ([`not_in_this_build`]).

mod commands;
mod fault;
mod text;

use std::io::Write;
use std::path::{Path, PathBuf};

use cli_support::{Exit, ExitClass};
use coded_diagnostic::Diagnostic;
use ctxloom_presentation::Speaker;
use daemon_api_client::{CallError, KeyWrites};

pub use commands::project_verbs;
#[cfg(any(test, feature = "test-support"))]
pub use fault::diagnostic_samples;
pub use fault::{CliFault, EN_US};

pub use cli_support::{Call, Failure};

fn failure(cause: impl Diagnostic + 'static, exit: Exit) -> Failure {
    Failure::new(cause, exit)
}

fn output(error: std::io::Error) -> Failure {
    failure(
        CliFault::Output {
            ext_err_txt: error.to_string(),
        },
        Exit::FAILED,
    )
}

/// A call to the daemon that came to nothing: its diagnostic and its exit.
fn called(error: CallError) -> Failure {
    let exit = error.exit();
    let refusals = error.refusals();
    Failure::new(error, exit).with_refusals(refusals)
}

/// `file` as the absolute path the daemon is given: itself when it is
/// absolute, else under `cwd`.
fn absolute(file: &str, cwd: &Path) -> PathBuf {
    cwd.join(file)
}

/// Run `project key` (given the matches of the whole line) on `writes`, files named
/// relative to `cwd` (none: the directory is not known and a relative file is
/// refused).
pub fn run<W: KeyWrites, G>(
    writes: &W,
    call: &Call<'_, G>,
    speaker: &Speaker<'_>,
    cwd: Result<&Path, &std::io::Error>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let sub = call
        .matches
        .subcommand_matches("project")
        .and_then(|project| project.subcommand_matches("key"))
        .unwrap_or_else(|| unreachable!("the line named project key"));
    // A bare `project key` prints its usage before it reaches here, and
    // `file` is a required argument of both verbs.
    let (verb, m) = sub
        .subcommand()
        .unwrap_or_else(|| unreachable!("project key has a verb"));
    let given = m
        .get_one::<String>("file")
        .map(String::as_str)
        .unwrap_or_else(|| unreachable!("{verb} requires a file"));
    let file = match cwd {
        Ok(cwd) => absolute(given, cwd),
        Err(_) if Path::new(given).is_absolute() => PathBuf::from(given),
        Err(error) => {
            return Err(failure(
                CliFault::NoDirectory {
                    file: given.to_string(),
                    ext_err_txt: error.to_string(),
                },
                Exit::FAILED,
            ))
        }
    };
    let file = file.display().to_string();
    // The project is the one the command line is run in (`--root` moves it).
    let shown = "this project";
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
    match (verb, replacing(m)) {
        ("export", _) => {
            let answer = runtime
                .block_on(writes.export_key(None, &file))
                .map_err(called)?;
            speaker
                .answer(out, &answer, |out| {
                    text::exported(shown, &file, &answer, out)
                })
                .map_err(output)?;
        }
        ("import", false) => {
            let answer = runtime
                .block_on(writes.import_key(None, &file))
                .map_err(called)?;
            speaker
                .answer(out, &answer, |out| text::imported(shown, &answer, out))
                .map_err(output)?;
        }
        #[cfg(feature = "purge")]
        ("import", true) => {
            let answer = runtime
                .block_on(writes.replace_key(None, &file))
                .map_err(called)?;
            speaker
                .answer(out, &answer, |out| text::replaced(shown, &answer, out))
                .map_err(output)?;
        }
        // The default build runs no replacement: it refuses it, as the wiring does before
        // anything is opened, should a caller reach here.
        #[cfg(not(feature = "purge"))]
        ("import", true) => return Err(refused_replace()),
        (other, _) => unreachable!("clap parsed {other}, which key has not"),
    }
    Ok(Exit::OK)
}

/// Whether `import` was given `--replace`.
fn replacing(m: &clap::ArgMatches) -> bool {
    // `export` defines no such flag: asked of it, it is not given.
    matches!(m.try_get_one::<bool>("replace"), Ok(Some(true)))
}

/// The refusal of `import --replace` in the default build, said before anything is opened or
/// the daemon is asked: the flag is shown, and refused with a typed diagnostic. None for any
/// other command. The `purge` build never asks it.
pub fn not_in_this_build<G>(call: &Call<'_, G>) -> Option<Failure> {
    let key = call
        .matches
        .subcommand_matches("project")?
        .subcommand_matches("key")?;
    let (verb, m) = key.subcommand()?;
    (verb == "import" && replacing(m)).then(refused_replace)
}

/// The refusal of `import --replace`: the one place that builds it.
fn refused_replace() -> Failure {
    failure(
        CliFault::NotInThisBuild {
            verb: "project key import --replace".to_string(),
        },
        Exit::REFUSED,
    )
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "fault.test.rs"]
mod fault_tests;
