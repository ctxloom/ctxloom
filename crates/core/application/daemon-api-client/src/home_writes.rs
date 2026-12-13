//! The client's half of the home write set (`ctxloom home-write`): the set
//! listed, and one entry narrowed or restored, each through the user's daemon.
//! The daemon's half is `daemon-api`'s `home_writes`.

use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;

use crate::caller::{on_daemon, Caller};
use crate::client::CallError;

/// The user's home write verbs, as the CLI calls them.
#[allow(async_fn_in_trait)]
pub trait HomeWrites {
    /// `home-write list`: each entry of the set, with whether it is disabled.
    async fn list_home_writes(&self) -> Result<v1::ListHomeWritesResponse, CallError>;

    /// `home-write disable|enable`: `entry` narrowed (`disabled`) or restored.
    /// The request id is minted once per call, so a resend to a new daemon is
    /// the same request and a duplicate there.
    async fn update_home_write(
        &self,
        entry: &str,
        disabled: bool,
    ) -> Result<v1::UpdateHomeWriteResponse, CallError>;
}

impl<D: Daemons> HomeWrites for Caller<D> {
    async fn list_home_writes(&self) -> Result<v1::ListHomeWritesResponse, CallError> {
        let request = v1::ListHomeWritesRequest::default();
        on_daemon!(self, |api| api.list_home_writes(request.clone()).await)
    }

    async fn update_home_write(
        &self,
        entry: &str,
        disabled: bool,
    ) -> Result<v1::UpdateHomeWriteResponse, CallError> {
        let request = v1::UpdateHomeWriteRequest {
            entry: entry.to_string(),
            disabled,
            request_id: (self.ids)(),
        };
        on_daemon!(self, |api| api.update_home_write(request.clone()).await)
    }
}

#[cfg(test)]
#[path = "home_writes.test.rs"]
mod tests;
