//! The `container` commands as a driving adapter (S11): arguments in,
//! answers out, no logic.
//!
//! ```text
//! ctxloom container                    (bare: help, which is no payload)
//! ctxloom container check [engine]     diagnostic only
//! ctxloom container build [engine] [--container-tool ...]
//! ctxloom container prune [--yes] [--container-tool ...] [--min-age ...]
//! ctxloom container scaffold
//! ctxloom container tooling [list]     (bare: lists)
//! ```
//!
//! The whole command line is parsed by the program's own; this crate gives it
//! the `container` noun and, given the matches of one, asks the daemon and
//! renders what it answers.

mod commands;
mod fault;
mod text;

use cli_support::Exit;
use daemon_proto::v1;
use std::io::Write;

use presentation::{write_json, Format};

pub use commands::nouns;
#[cfg(any(test, feature = "test-support"))]
pub use fault::diagnostic_samples;
pub use fault::{CliFault, EN_US};

pub use cli_support::{Call, Failure};

fn failure(cause: CliFault, exit: Exit) -> Failure {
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

/// What the `container` commands ask of the daemon, which runs each as
/// itself and answers in the API's messages (owner, 2026-12-03): the
/// container engine and its images are the daemon's, never this process's.
/// A refusal or failure is the daemon's own, in the [`Failure`] it ends the
/// command with.
pub trait Served {
    fn check(&self, request: v1::CheckContainerRequest)
        -> Result<v1::ContainerCapability, Failure>;

    /// Build, told each event as the daemon streams it.
    fn build(
        &self,
        request: v1::BuildContainerImageRequest,
        on_event: &mut dyn FnMut(v1::ImageBuildEvent) -> Result<(), Failure>,
    ) -> Result<(), Failure>;

    /// Prune, told each event as the daemon streams it.
    fn prune(
        &self,
        request: v1::PruneContainerImagesRequest,
        on_event: &mut dyn FnMut(v1::ImagePruneEvent) -> Result<(), Failure>,
    ) -> Result<(), Failure>;

    fn scaffold(
        &self,
        request: v1::ScaffoldDevcontainerRequest,
    ) -> Result<v1::ScaffoldDevcontainerResponse, Failure>;

    fn tooling(
        &self,
        request: v1::ListContainerToolingRequest,
    ) -> Result<v1::ListContainerToolingResponse, Failure>;
}

/// A streamed event as one line of its proto3 JSON.
fn event_line<T: serde::Serialize>(out: &mut dyn Write, event: &T) -> std::io::Result<()> {
    let line = serde_json::to_string(event).map_err(std::io::Error::other)?;
    writeln!(out, "{line}")
}

fn named(m: &clap::ArgMatches, id: &str) -> String {
    m.get_one::<String>(id).cloned().unwrap_or_default()
}

/// Run `container` (given the matches of the whole line).
pub fn run<G>(
    served: &dyn Served,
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
            let report = served.check(v1::CheckContainerRequest {
                backend: named(m, "engine"),
                ..v1::CheckContainerRequest::default()
            })?;
            match format {
                Format::Text => text::check(&report, out),
                _ => write_json(out, &report),
            }
            .map_err(output)?;
        }
        Some(("build", m)) => {
            let json = format != Format::Text;
            served.build(
                v1::BuildContainerImageRequest {
                    backend: named(m, "engine"),
                    runtime: named(m, "container-tool"),
                    ..v1::BuildContainerImageRequest::default()
                },
                &mut |event| {
                    if json {
                        event_line(out, &event)
                    } else {
                        text::build_event(&event, out)
                    }
                    .map_err(output)
                },
            )?;
        }
        Some(("prune", m)) => {
            let json = format != Format::Text;
            let apply = m.get_flag("yes");
            let mut seen = Prune::default();
            served.prune(
                v1::PruneContainerImagesRequest {
                    runtime: named(m, "container-tool"),
                    apply,
                    min_age: named(m, "min-age"),
                    ..v1::PruneContainerImagesRequest::default()
                },
                &mut |event| {
                    seen.take(&event);
                    if json {
                        event_line(out, &event)
                    } else {
                        text::prune_event(&event, out)
                    }
                    .map_err(output)
                },
            )?;
            if !json {
                text::prune_end(&seen, apply, out).map_err(output)?;
            }
            if seen.kept > 0 {
                return Ok(Exit::FAILED);
            }
        }
        Some(("scaffold", _)) => {
            let report = served.scaffold(v1::ScaffoldDevcontainerRequest::default())?;
            match format {
                Format::Text => text::scaffold(&report, out),
                _ => write_json(out, &report),
            }
            .map_err(output)?;
        }
        // `tooling` and `tooling list` are one command: the bare form lists.
        Some(("tooling", _)) => {
            let report = served.tooling(v1::ListContainerToolingRequest::default())?;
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

/// What a prune's stream told, for its exit and its closing line.
#[derive(Default)]
pub(crate) struct Prune {
    pub(crate) removed: usize,
    pub(crate) kept: usize,
}

impl Prune {
    fn take(&mut self, event: &v1::ImagePruneEvent) {
        match event.event {
            Some(v1::image_prune_event::Event::Removed(_)) => self.removed += 1,
            Some(v1::image_prune_event::Event::Kept(_)) => self.kept += 1,
            None => {}
        }
    }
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
