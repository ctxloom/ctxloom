//! The `container` commands as a driving adapter (S11): arguments in,
//! answers out, no logic.
//!
//! ```text
//! ctxloom container                    (bare: help, which is no payload)
//! ctxloom container check [backend]    diagnostic only
//! ctxloom container build [backend] [--runtime ...]
//! ctxloom container prune [--yes] [--runtime ...] [--min-age ...]
//! ctxloom container scaffold
//! ctxloom container tooling [list]     (bare: lists)
//! ```
//!
//! The whole command line is parsed by the program's own; this crate gives it
//! the `container` noun and, given the matches of one, runs it.

mod commands;
mod fault;
mod text;

use cli_support::{Exit, ExitClass};
use std::io::Write;

use coded_diagnostic::Diagnostic;
use container_application::{ContainerError, ContainerUse};
use presentation::{write_json, Format};

pub use commands::nouns;
#[cfg(any(test, feature = "test-support"))]
pub use fault::diagnostic_samples;
pub use fault::{CliFault, EN_US};

pub use cli_support::{Call, Failure};

fn failure(cause: impl Diagnostic + 'static, exit: Exit) -> Failure {
    Failure::new(cause, exit)
}

fn app(error: ContainerError) -> Failure {
    let exit = error.exit();
    failure(error, exit)
}

fn output(error: std::io::Error) -> Failure {
    failure(
        CliFault::Output {
            ext_err_txt: error.to_string(),
        },
        Exit::FAILED,
    )
}

/// Run `container` (given the matches of the whole line).
pub fn run<G>(
    uses: &dyn ContainerUse,
    call: &Call<'_, G>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let format = call.explicit_format.unwrap_or(call.default_format);
    let sub = call
        .matches
        .subcommand_matches("container")
        .ok_or_else(|| {
            failure(
                CliFault::NoSuchCommand {
                    noun: "container".to_string(),
                },
                Exit::REFUSED,
            )
        })?;
    match sub.subcommand() {
        None => return bare(call, out),
        Some(("check", m)) => {
            let report = uses
                .check(m.get_one::<String>("backend").map(String::as_str))
                .map_err(app)?;
            match format {
                Format::Text => text::check(&report, out),
                _ => write_json(out, &report),
            }
            .map_err(output)?;
        }
        Some(("build", m)) => {
            let report = uses
                .build(
                    m.get_one::<String>("backend").map(String::as_str),
                    m.get_one::<String>("runtime").map(String::as_str),
                )
                .map_err(app)?;
            match format {
                Format::Text => text::build(&report, out),
                _ => write_json(out, &report),
            }
            .map_err(output)?;
        }
        Some(("prune", m)) => {
            let report = uses
                .prune(
                    m.get_one::<String>("runtime").map(String::as_str),
                    m.get_flag("yes"),
                    m.get_one::<String>("min-age").map(String::as_str),
                )
                .map_err(app)?;
            match format {
                Format::Text => text::prune(&report, out),
                _ => write_json(out, &report),
            }
            .map_err(output)?;
            if !report.failed.is_empty() {
                return Ok(Exit::FAILED);
            }
        }
        Some(("scaffold", _)) => {
            let report = uses.scaffold().map_err(app)?;
            writeln!(out, "Devcontainer: {}", report.dir)
                .and_then(|()| {
                    writeln!(
                        out,
                        "Edit its Dockerfile (the engine's agent stage layers on top), then run `ctxloom container build`."
                    )
                })
                .map_err(output)?;
        }
        // `tooling` and `tooling list` are one command: the bare form lists.
        Some(("tooling", _)) => {
            let report = uses.tooling().map_err(app)?;
            match format {
                Format::Text => text::tooling(&report, out),
                _ => write_json(out, &report),
            }
            .map_err(output)?;
        }
        Some((other, _)) => {
            return Err(failure(
                CliFault::NoSuchCommand {
                    noun: other.to_string(),
                },
                Exit::REFUSED,
            ))
        }
    }
    Ok(Exit::OK)
}

/// The bare noun prints its help, which is prose: no encoding carries it, so
/// a machine-readable format aimed at it is refused rather than answered with
/// text and a 0.
fn bare<G>(call: &Call<'_, G>, out: &mut dyn Write) -> Result<Exit, Failure> {
    if call.explicit_format == Some(Format::Json) {
        return Err(failure(
            CliFault::HelpNotPayload {
                format: "json".to_string(),
            },
            Exit::REFUSED,
        ));
    }
    let mut container = commands::nouns()
        .remove(0)
        .bin_name("ctxloom container")
        .disable_help_subcommand(true);
    write!(out, "{}", container.render_help()).map_err(output)?;
    Ok(Exit::OK)
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "fault.test.rs"]
mod fault_tests;
