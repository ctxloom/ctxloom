//! `GetSiteStatus`: a site's station attachment read. What does the work is the root's
//! ([`Stations`]), which holds the station index; a failure is said in the station domain's own
//! coded diagnostic, its fix line included.

use std::sync::Arc;

use daemon_proto::v1;

use crate::{Answer, Api};

/// What reads a site's station attachment where the daemon stands: the root's.
pub trait Stations: Send + Sync {
    /// The site's attachment as the daemon records it.
    fn status(&self, request: v1::GetSiteStatusRequest) -> Answer<'_, v1::GetSiteStatusResponse>;
}

impl<E> Api<E> {
    /// The API, the station RPC served by the use case `make` builds.
    #[must_use]
    pub fn stationing_with(self, make: impl FnOnce() -> Arc<dyn Stations>) -> Api<E> {
        let stations = make();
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
}

#[cfg(test)]
#[path = "stations.test.rs"]
mod tests;
