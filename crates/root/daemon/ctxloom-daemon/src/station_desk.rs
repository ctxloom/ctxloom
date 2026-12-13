//! The station RPCs where the daemon stands (`GetSiteStatus` and
//! `TakeOverStation`): the use cases of `daemon-application`, over the
//! daemon's station index, liveness and process host, said in the station
//! domain's own diagnostics (its fix line included). The site is the host's
//! when the request names none.

use std::sync::Arc;

use daemon_api::{Answer, ApiError, Stations};
use daemon_application::{site_status, Liveness, StationHosts, TakeOver, TakeOverError, TakenOver};
use daemon_proto::v1;
use run_ports::Edge;
use station::StationRejection;
use station_index::StationIndexes;

/// The station RPCs: the index and liveness they read, and the takeover.
pub(crate) struct StationDesk<E: Edge, H: StationHosts> {
    pub(crate) takeover: TakeOver<E, H>,
    pub(crate) stations: StationIndexes,
    pub(crate) liveness: Arc<Liveness>,
}

/// `named`, or the host's site when none is named.
fn site_of(named: &str) -> String {
    if named.is_empty() {
        station::host_site()
    } else {
        named.to_string()
    }
}

impl<E: Edge + 'static, H: StationHosts + 'static> Stations for StationDesk<E, H> {
    fn status(&self, request: v1::GetSiteStatusRequest) -> Answer<'_, v1::GetSiteStatusResponse> {
        Box::pin(async move {
            let status = site_status(&self.stations, &self.liveness, &site_of(&request.site));
            let row = status.row;
            Ok(v1::GetSiteStatusResponse {
                site: status.site,
                attached: row.as_ref().is_some_and(|row| row.live),
                epoch: row.as_ref().map_or(0, |row| row.epoch),
                retired: row.as_ref().is_some_and(|row| row.retired),
                ttl_seconds: row.as_ref().map_or(0, |row| row.ttl_seconds),
                attached_at: row.as_ref().and_then(|row| row.attached_at).map(Into::into),
                renewed_seconds_ago: status
                    .heard_ago
                    .map(|ago| u32::try_from(ago.as_secs()).unwrap_or(u32::MAX)),
                silent: status.silent,
            })
        })
    }

    fn take_over(
        &self,
        request: v1::TakeOverStationRequest,
    ) -> Answer<'_, v1::TakeOverStationResponse> {
        Box::pin(async move {
            let id =
                sessions::request_id(&request.request_id).map_err(ApiError::request_id_invalid)?;
            let site = site_of(&request.site);
            let taken = self
                .takeover
                .take_over(&site, request.even_if_live, &id.to_string())
                .await
                .map_err(|error| match error {
                    TakeOverError::Held { epoch } => {
                        ApiError::diagnosed(&StationRejection::StationHeld { epoch })
                    }
                    TakeOverError::Retired => {
                        ApiError::diagnosed(&StationRejection::SiteRetired { site })
                    }
                    TakeOverError::Refused(rejection) => ApiError::diagnosed(&rejection),
                    TakeOverError::Failed(why) => ApiError::failed(why),
                })?;
            Ok(match taken {
                TakenOver::Started { epoch, ended, .. } => v1::TakeOverStationResponse {
                    epoch,
                    ended_epoch: ended,
                    duplicate: false,
                    attached: true,
                },
                TakenOver::Duplicate { epoch, attached } => v1::TakeOverStationResponse {
                    epoch,
                    ended_epoch: None,
                    duplicate: true,
                    attached,
                },
            })
        })
    }
}

#[cfg(test)]
#[path = "station_desk.test.rs"]
mod tests;
