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
    /// The API, the station RPCs served by `stations`.
    #[must_use]
    pub fn stationing(self, stations: Arc<dyn Stations>) -> Api<E> {
        Api {
            stations: Some(stations),
            ..self
        }
    }

    fn stations(&self, method: &str) -> Result<&Arc<dyn Stations>, crate::ApiError> {
        self.stations
            .as_ref()
            .ok_or_else(|| crate::ApiError::failed(format!("this daemon serves no {method}")))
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
