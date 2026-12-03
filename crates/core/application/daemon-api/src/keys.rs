//! `ExportSealKey`, `ImportSealKey` and `ReplaceSealKey` (ONE WRITER): a
//! project's seal key moved to and from a file BY THE DAEMON, which owns the
//! keys. The client names the project and an absolute path; the daemon writes
//! or reads that file, so the key is in no request, no response, no log and
//! no argument vector. What does the work is the root's ([`Keys`]); a failure
//! is said in its own coded diagnostic.

use std::sync::Arc;

use daemon_proto::v1;

use crate::{Answer, Api};

/// What exports, imports and (a `purge` build) replaces a project's key where
/// the daemon stands: the root's, which holds the key store and the project
/// registry.
pub trait Keys: Send + Sync {
    /// Write the key of `request.project` to the new file `request.path`.
    fn export(&self, request: v1::ExportSealKeyRequest) -> Answer<'_, v1::ExportSealKeyResponse>;

    /// Install the key in `request.path` as the project's, when it has none.
    fn import(&self, request: v1::ImportSealKeyRequest) -> Answer<'_, v1::ImportSealKeyResponse>;

    /// Install the key in `request.path` over the project's key: what the old
    /// key sealed no longer opens. A `purge` build's. A root that replaces
    /// nothing answers a failure: cargo unifies this crate's `purge` into a
    /// root built without its own whenever a test build selects both, and
    /// the root must still compile.
    #[cfg(feature = "purge")]
    fn replace(
        &self,
        _request: v1::ReplaceSealKeyRequest,
    ) -> Answer<'_, v1::ReplaceSealKeyResponse> {
        Box::pin(async {
            Err(crate::ApiError::failed(
                "this daemon serves no ReplaceSealKey",
            ))
        })
    }
}

impl<E> Api<E> {
    /// The API, the key RPCs served by `keys`.
    #[must_use]
    pub fn keying(self, keys: Arc<dyn Keys>) -> Api<E> {
        Api {
            keys: Some(keys),
            ..self
        }
    }

    fn keys(&self, method: &str) -> Result<&Arc<dyn Keys>, crate::ApiError> {
        self.keys
            .as_ref()
            .ok_or_else(|| crate::ApiError::failed(format!("this daemon serves no {method}")))
    }

    /// `ExportSealKey`.
    pub async fn export_seal_key(
        &self,
        request: v1::ExportSealKeyRequest,
    ) -> Result<v1::ExportSealKeyResponse, crate::ApiError> {
        self.keys("ExportSealKey")?.export(request).await
    }

    /// `ImportSealKey`.
    pub async fn import_seal_key(
        &self,
        request: v1::ImportSealKeyRequest,
    ) -> Result<v1::ImportSealKeyResponse, crate::ApiError> {
        self.keys("ImportSealKey")?.import(request).await
    }

    /// `ReplaceSealKey`, a `purge` build's.
    #[cfg(feature = "purge")]
    pub async fn replace_seal_key(
        &self,
        request: v1::ReplaceSealKeyRequest,
    ) -> Result<v1::ReplaceSealKeyResponse, crate::ApiError> {
        self.keys("ReplaceSealKey")?.replace(request).await
    }
}

#[cfg(test)]
#[path = "keys.test.rs"]
mod tests;
