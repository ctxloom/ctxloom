//! The `station` commands as a driving adapter: arguments in, answers out, no
//! logic.
//!
//! ```text
//! ctxloom station                          (bare: help)
//! ctxloom station status   [--site SITE]
//! ctxloom station takeover [--site SITE] [--even-if-live]
//! ```
//!
//! The whole command line is parsed by the program's own; this crate gives it
//! the `station` noun and, given the matches of one, asks the daemon
//! ([`Served`]) and renders what it answers. The CLI is not a client of the
//! station itself: `status` reads the daemon's record and probes the address
//! the station published, and `takeover` is the user's alone. Neither
//! destroys event-store history, so both are in every build.

mod commands;
mod fault;
mod text;

use std::io::Write;

use cli_support::Exit;
use ctxloom_presentation::Speaker;
use daemon_proto::v1;
use presentation::Format;
use serde::Serialize;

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

/// The failure of a call the daemon answered UNIMPLEMENTED: it is older than
/// this command.
pub fn daemon_older(method: &str) -> Failure {
    failure(
        CliFault::DaemonOlder {
            method: method.to_string(),
        },
        Exit::REFUSED,
    )
}

/// What the address a station published answers: the probe of its endpoint
/// file, which can differ from the daemon's record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum Endpoint {
    /// No station published an address.
    Unpublished,
    /// The file names no loopback address.
    Unreadable,
    /// Something answers at the address.
    Listening { host: String, port: u16 },
    /// Nothing answers at the address: a station that died without retracting it.
    Stale { host: String, port: u16 },
}

/// What the `station` commands ask of the daemon (and of this machine, for the
/// probe). A refusal or failure is the daemon's own, in the [`Failure`] it ends
/// the command with.
pub trait Served {
    /// The site's attachment, as the daemon records and sees it; the host's
    /// site when none is named.
    fn status(&self, site: Option<&str>) -> Result<v1::GetSiteStatusResponse, Failure>;

    /// The site's station taken over; `even_if_live` takes it from a holder
    /// that still renews.
    fn take_over(
        &self,
        site: Option<&str>,
        even_if_live: bool,
    ) -> Result<v1::TakeOverStationResponse, Failure>;

    /// What answers at the address this machine's station published, for the
    /// site named (none for a site this machine does not run).
    fn endpoint(&self, site: Option<&str>) -> Option<Endpoint>;
}

/// `status`'s document: the daemon's record, and the probe beside it.
#[derive(Serialize)]
struct Status<'a> {
    #[serde(flatten)]
    site: &'a v1::GetSiteStatusResponse,
    endpoint: Option<&'a Endpoint>,
}

impl daemon_proto::SchemaName for Status<'_> {
    const FULL_NAME: &'static str = "ctxloom.cli.v1.StationStatus";
}

/// Run `station` (given the matches of the whole line).
pub fn run<G>(
    served: &dyn Served,
    call: &Call<'_, G>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let sub = call
        .matches
        .subcommand_matches("station")
        .unwrap_or_else(|| unreachable!("the line named station"));
    match sub.subcommand() {
        None => return bare(call, out),
        Some(("status", m)) => {
            let site = m.get_one::<String>("site").map(String::as_str);
            let answered = served.status(site)?;
            let endpoint = served.endpoint(site);
            let document = Status {
                site: &answered,
                endpoint: endpoint.as_ref(),
            };
            speaker
                .answer(out, &document, |out| {
                    text::status(&answered, endpoint.as_ref(), out)
                })
                .map_err(output)?;
        }
        Some(("takeover", m)) => {
            let site = m.get_one::<String>("site").map(String::as_str);
            let taken = served.take_over(site, m.get_flag("even-if-live"))?;
            speaker
                .answer(out, &taken, |out| text::taken_over(&taken, out))
                .map_err(output)?;
        }
        Some((other, _)) => unreachable!("clap parsed {other}, which station has not"),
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
    let mut station = commands::nouns()
        .remove(0)
        .bin_name("ctxloom station")
        .disable_help_subcommand(true);
    write!(out, "{}", station.render_help()).map_err(output)?;
    Ok(Exit::OK)
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "fault.test.rs"]
mod fault_tests;
