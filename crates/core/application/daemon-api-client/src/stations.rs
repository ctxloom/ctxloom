//! The client's half of a site's station: `station status` and `station
//! takeover`, as a [`Caller`] asks them of its daemon. The daemon's half is
//! `daemon-api`'s `stations`. A takeover is keyed by the id minted for the
//! call, so its retry on a new daemon is the same takeover, never a second.

use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;

use crate::caller::{on_daemon, Caller};
use crate::client::CallError;

/// The user's station verbs, as the CLI calls them. `site` names the site;
/// none, the host's.
#[allow(async_fn_in_trait)]
pub trait StationCalls {
    /// `station status`: the site's attachment, as the daemon records and sees it.
    async fn site_status(&self, site: Option<&str>)
        -> Result<v1::GetSiteStatusResponse, CallError>;

    /// `station takeover`: the site's station taken over. `even_if_live` takes
    /// it from a holder that still renews.
    async fn take_over_station(
        &self,
        site: Option<&str>,
        even_if_live: bool,
    ) -> Result<v1::TakeOverStationResponse, CallError>;
}

impl<D: Daemons> StationCalls for Caller<D> {
    async fn site_status(
        &self,
        site: Option<&str>,
    ) -> Result<v1::GetSiteStatusResponse, CallError> {
        let request = v1::GetSiteStatusRequest {
            site: site.unwrap_or_default().to_string(),
            caller: Some(self.filled(None)),
        };
        on_daemon!(self, |api| api.get_site_status(request.clone()).await)
    }

    async fn take_over_station(
        &self,
        site: Option<&str>,
        even_if_live: bool,
    ) -> Result<v1::TakeOverStationResponse, CallError> {
        let request = v1::TakeOverStationRequest {
            site: site.unwrap_or_default().to_string(),
            even_if_live,
            request_id: (self.ids)(),
            caller: Some(self.filled(None)),
        };
        on_daemon!(self, |api| api.take_over_station(request.clone()).await)
    }
}
