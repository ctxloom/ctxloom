//! The station RPC where the daemon stands (`GetSiteStatus`): the daemon's station index read and
//! said as the site's recorded attachment. The site is the host's when the request names none.
//! Whether a station is alive is the site's lock, which the command probes on its own machine.

use daemon_api::{Answer, Stations};
use daemon_proto::v1;
use station_index::StationIndexes;

/// The station RPC: the index it reads.
pub(crate) struct StationDesk {
    pub(crate) stations: StationIndexes,
}

/// `named`, or the host's site when none is named.
fn site_of(named: &str) -> String {
    if named.is_empty() {
        station::host_site()
    } else {
        named.to_string()
    }
}

impl Stations for StationDesk {
    fn status(&self, request: v1::GetSiteStatusRequest) -> Answer<'_, v1::GetSiteStatusResponse> {
        Box::pin(async move {
            let site = site_of(&request.site);
            let row = self.stations.index().site(&site);
            Ok(v1::GetSiteStatusResponse {
                site,
                attached: row.as_ref().is_some_and(|row| row.live),
                retired: row.as_ref().is_some_and(|row| row.retired),
                attached_at: row.as_ref().and_then(|row| row.attached_at).map(Into::into),
            })
        })
    }
}

#[cfg(test)]
#[path = "station_desk.test.rs"]
mod tests;
