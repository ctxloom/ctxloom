//! `GetSiteStatus` and `TakeOverStation`: a site's station attachment read,
//! and taken over by the human. What does the work is the root's
//! ([`Stations`]), which holds the station index, the liveness and the
//! process host; a failure is said in the station domain's own coded
//! diagnostic, its fix line included.

use std::sync::Arc;

use daemon_proto::v1;

use crate::{Answer, Api};

/// What reads and takes over a site's station attachment where the daemon
/// stands: the root's.
pub trait Stations: Send + Sync {
    /// The site's attachment as the daemon records and sees it.
    fn status(&self, request: v1::GetSiteStatusRequest) -> Answer<'_, v1::GetSiteStatusResponse>;

    /// The human's takeover of the site's station. Refused while the holder
    /// renews unless `request.even_if_live`; keyed by `request.request_id`, so
    /// a request seen again does nothing more.
    fn take_over(
        &self,
        request: v1::TakeOverStationRequest,
    ) -> Answer<'_, v1::TakeOverStationResponse>;
}

impl<E> Api<E> {
    /// The API, the station RPCs served by the use cases `make` builds from
    /// the API's own edge and liveness. None are served when the API keeps no
    /// liveness (`renewing`), which a station's attachment is judged by.
    #[must_use]
    pub fn stationing_with(
        self,
        make: impl FnOnce(&Arc<E>, &Arc<daemon_application::Liveness>) -> Arc<dyn Stations>,
    ) -> Api<E> {
        let Some(liveness) = self.liveness.clone() else {
            return self;
        };
        let stations = make(&self.parts.edge, &liveness);
        Api {
            stations: Some(stations),
            ..self
        }
    }

    fn stations(&self, method: &str) -> Result<&Arc<dyn Stations>, crate::ApiError> {
        self.stations
            .as_ref()
            .ok_or_else(|| crate::ApiError::Unimplemented {
                method: method.to_string(),
            })
    }

    /// `GetSiteStatus`.
    pub async fn get_site_status(
        &self,
        request: v1::GetSiteStatusRequest,
    ) -> Result<v1::GetSiteStatusResponse, crate::ApiError> {
        self.stations("GetSiteStatus")?.status(request).await
    }

    /// `TakeOverStation`.
    pub async fn take_over_station(
        &self,
        request: v1::TakeOverStationRequest,
    ) -> Result<v1::TakeOverStationResponse, crate::ApiError> {
        self.stations("TakeOverStation")?.take_over(request).await
    }
}

#[cfg(test)]
#[path = "stations.test.rs"]
mod tests;
