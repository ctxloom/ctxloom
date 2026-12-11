//! The client's half of the store's export (ONE WRITER): `store export`, as a
//! [`Caller`] asks it of its daemon. The DAEMON reads the store and writes the
//! directory at the absolute path given; the daemon's half is `daemon-api`'s
//! `store_export`.

use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;

use crate::caller::{on_daemon, Caller};
use crate::client::CallError;

/// The user's store verbs, as the CLI calls them.
#[allow(async_fn_in_trait)]
pub trait StoreWrites {
    /// `store export`: the store written by the daemon to the new directory
    /// `path` (absolute: the caller resolves it, the daemon refuses any
    /// other); none, the place beside the store.
    async fn export_store(&self, path: Option<&str>) -> Result<v1::ExportStoreResponse, CallError>;
}

impl<D: Daemons> StoreWrites for Caller<D> {
    async fn export_store(&self, path: Option<&str>) -> Result<v1::ExportStoreResponse, CallError> {
        let request = v1::ExportStoreRequest {
            path: path.unwrap_or_default().to_string(),
            request_id: (self.ids)(),
            caller: Some(self.filled(None)),
        };
        on_daemon!(self, |api| api.export_store(request.clone()).await)
    }
}
