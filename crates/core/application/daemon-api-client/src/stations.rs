//! The client's half of a site's station: `station status`, as a [`Caller`] asks it of its daemon.
//! The daemon's half is `daemon-api`'s `stations`.

use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;

use crate::caller::{on_daemon, Caller};
use crate::client::CallError;

/// The user's station verb, as the CLI calls it. `site` names the site;
/// none, the host's.
#[allow(async_fn_in_trait)]
pub trait StationCalls {
    /// `station status`: the site's attachment, as the daemon records it.
    async fn site_status(&self, site: Option<&str>)
        -> Result<v1::GetSiteStatusResponse, CallError>;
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
}
