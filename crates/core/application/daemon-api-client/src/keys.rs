//! The client's half of a project's seal key (ONE WRITER): `key export`,
//! `key import` and, in a `purge` build's CLI, `key import --replace`, as a
//! [`Caller`] asks them of its daemon. The DAEMON writes and reads the file
//! at the absolute path given: the key is in no request and no answer. The
//! daemon's half is `daemon-api`'s `keys`.

use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;

use crate::caller::{on_daemon, Caller};
use crate::client::CallError;

/// The user's key verbs, as the CLI calls them. `project` names the project
/// (its harp); none, the caller's own. `path` is absolute: the caller resolves
/// it, the daemon refuses any other.
#[allow(async_fn_in_trait)]
pub trait KeyWrites {
    /// `key export`: the key written by the daemon to the new file `path`.
    async fn export_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ExportSealKeyResponse, CallError>;

    /// `key import`: the key in `path` installed when the project has none.
    async fn import_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ImportSealKeyResponse, CallError>;

    /// `key import --replace`: the key in `path` installed over the project's
    /// key; a daemon of the default build does not serve it.
    async fn replace_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ReplaceSealKeyResponse, CallError>;
}

impl<D: Daemons> Caller<D> {
    /// The project a key verb is about: the one named, else this caller's.
    fn key_project(&self, named: Option<&str>) -> String {
        named.map_or_else(|| self.project.harp().to_string(), str::to_string)
    }
}

impl<D: Daemons> KeyWrites for Caller<D> {
    async fn export_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ExportSealKeyResponse, CallError> {
        let request = v1::ExportSealKeyRequest {
            project: self.key_project(project),
            path: path.to_string(),
            request_id: (self.ids)(),
            caller: Some(self.filled(None)),
        };
        on_daemon!(self, |api| api.export_seal_key(request.clone()).await)
    }

    async fn import_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ImportSealKeyResponse, CallError> {
        let request = v1::ImportSealKeyRequest {
            project: self.key_project(project),
            path: path.to_string(),
            request_id: (self.ids)(),
            caller: Some(self.filled(None)),
        };
        on_daemon!(self, |api| api.import_seal_key(request.clone()).await)
    }

    async fn replace_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ReplaceSealKeyResponse, CallError> {
        let request = v1::ReplaceSealKeyRequest {
            project: self.key_project(project),
            path: path.to_string(),
            request_id: (self.ids)(),
            caller: Some(self.filled(None)),
        };
        on_daemon!(self, |api| api.replace_seal_key(request.clone()).await)
    }
}
