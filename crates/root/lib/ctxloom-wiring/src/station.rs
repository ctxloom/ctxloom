//! The `station` noun mounted on the command line: the user's daemon asked for
//! the site's attachment and to take it over, and the address the station
//! published probed on this machine. The noun is the host's, answered before
//! any project is looked at.

use std::io::Write;
use std::sync::Arc;

use cli_support::Exit;
use ctxloom_cli::{Call, Failure};
use ctxloom_compose::daemon::{block_on, called, site_caller, Reach};
use ctxloom_compose::station_process::{probe_endpoint, EndpointStatus};
use ctxloom_presentation::Speaker;
use daemon_api_client::{CallError, Caller, StationCalls};
use daemon_ports::Called;
use daemon_proto::v1;
use process_env::EnvSnapshot;
use station_cli::{daemon_older, Endpoint, Served};

use crate::Wiring;

/// The noun.
pub(crate) const NOUN: &str = "station";

/// `station ...`: the daemon asked, and this machine's endpoint file probed.
pub(crate) fn run(
    env: &Arc<EnvSnapshot>,
    version: &str,
    call: &Call<'_>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let wiring =
        Wiring::new(Arc::clone(env)).map_err(|e| Failure::boxed(Box::new(e), Exit::FAILED))?;
    let caller = site_caller(&wiring, version);
    station_cli::run(
        &Daemon {
            wiring: &wiring,
            caller,
        },
        call,
        speaker,
        out,
    )
}

/// The commands' daemon: the user's, reached through `caller`.
struct Daemon<'a> {
    wiring: &'a Wiring,
    caller: Caller<Reach<'a>>,
}

/// The command's failure for a call that came to nothing: a daemon that does
/// not serve `method` is older than this command, and says so with its fix;
/// every other failure is the daemon's own.
pub(crate) fn failed(method: &str, error: CallError) -> Failure {
    match error {
        CallError::Call(Called::Unimplemented { .. }) => daemon_older(method),
        other => called(other),
    }
}

/// What answers at the address, as the command says it.
pub(crate) fn endpoint_of(probed: &EndpointStatus) -> Endpoint {
    match probed {
        EndpointStatus::Unpublished => Endpoint::Unpublished,
        EndpointStatus::Unreadable => Endpoint::Unreadable,
        EndpointStatus::Listening(record) => Endpoint::Listening {
            host: record.host.clone(),
            port: record.port,
        },
        EndpointStatus::Stale(record) => Endpoint::Stale {
            host: record.host.clone(),
            port: record.port,
        },
    }
}

impl Served for Daemon<'_> {
    fn status(&self, site: Option<&str>) -> Result<v1::GetSiteStatusResponse, Failure> {
        block_on(self.caller.site_status(site))?.map_err(|e| failed("GetSiteStatus", e))
    }

    fn take_over(
        &self,
        site: Option<&str>,
        even_if_live: bool,
    ) -> Result<v1::TakeOverStationResponse, Failure> {
        block_on(self.caller.take_over_station(site, even_if_live))?
            .map_err(|e| failed("TakeOverStation", e))
    }

    /// The address this machine's station published is the host site's: probed
    /// when no other site is named.
    fn endpoint(&self, site: Option<&str>) -> Option<Endpoint> {
        site.is_none().then(|| {
            endpoint_of(&probe_endpoint(
                self.wiring.fs().as_ref(),
                self.wiring.home(),
            ))
        })
    }
}

#[cfg(test)]
#[path = "station.test.rs"]
mod tests;
