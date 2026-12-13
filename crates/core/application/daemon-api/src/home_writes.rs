//! The predefined home write set a run is enqueued with, and the user's
//! narrowing of it: `ListHomeWrites` lists each entry as the enqueue folds
//! the settings stream (the one read, [`runs_application::disabled_home_writes`]),
//! and `UpdateHomeWrite` records the user's narrowing or widening as a FACT on
//! the settings stream through the daemon's own edge, keyed by the caller's
//! request id so a retry is a DUPLICATE. The aggregate records it only when it
//! changes what the stream holds. A run enqueued after a narrowing is left
//! without the entry; one already enqueued keeps its footprint.

use angzarr_embedded::v1::Cover;
use daemon_api_contract::{ApiError, ApiRefusal};
use daemon_proto::v1;
use run_ports::Edge;
use runs_application::{disabled_home_writes, HOME_WRITE_SET};

impl<E: Edge + 'static> crate::Api<E> {
    /// `ListHomeWrites`: the set in its order, each entry with its operations,
    /// its change limit and whether the user disabled it.
    pub async fn list_home_writes(
        &self,
        request: v1::ListHomeWritesRequest,
    ) -> Result<v1::ListHomeWritesResponse, ApiError> {
        let _ = request;
        let disabled = disabled_home_writes(&*self.parts.edge).await;
        let home_writes = HOME_WRITE_SET
            .iter()
            .map(|entry| v1::HomeWrite {
                name: entry.name.to_string(),
                ops: entry.op_words().into_iter().map(String::from).collect(),
                max_changes: entry.max_changes,
                disabled: disabled.iter().any(|held| held == entry.name),
            })
            .collect();
        Ok(v1::ListHomeWritesResponse { home_writes })
    }

    /// `UpdateHomeWrite`: narrows (`disabled`) or restores `entry`, answered
    /// with where the entry stands after.
    pub async fn update_home_write(
        &self,
        request: v1::UpdateHomeWriteRequest,
    ) -> Result<v1::UpdateHomeWriteResponse, ApiError> {
        if !HOME_WRITE_SET
            .iter()
            .any(|entry| entry.name == request.entry)
        {
            return Err(ApiError::from(ApiRefusal::of(&v1::UnknownHomeWrite {
                entry: request.entry,
                known: HOME_WRITE_SET
                    .iter()
                    .map(|entry| entry.name.to_string())
                    .collect(),
            })));
        }
        let request_id =
            sessions::request_id(&request.request_id).map_err(ApiError::request_id_invalid)?;
        let cover = Cover {
            domain: user_settings::SETTINGS_DOMAIN.to_string(),
            root: Some(user_settings::settings_root()),
            edition: None,
        };
        let key = format!(
            "home-write:{}:{}:{request_id}",
            request.entry, request.disabled
        );
        let fact = user_settings::RecordHomeWriteNarrowed {
            entry: request.entry.clone(),
            disabled: request.disabled,
        };
        self.parts
            .edge
            .handle(sessions::fact_book(cover, &fact, &key))
            .await
            .map_err(ApiError::failed)?;
        let disabled = disabled_home_writes(&*self.parts.edge)
            .await
            .iter()
            .any(|held| *held == request.entry);
        Ok(v1::UpdateHomeWriteResponse {
            entry: request.entry,
            disabled,
        })
    }
}

#[cfg(test)]
#[path = "home_writes.test.rs"]
mod tests;

#[cfg(test)]
#[path = "home_writes_e2e.test.rs"]
mod end_to_end;
