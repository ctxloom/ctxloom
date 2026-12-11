//! `ExportStore` (ONE WRITER): the user's store written BY THE DAEMON, which
//! alone opens it, to a new directory a build of another proto generation
//! imports. The client names the directory, or none for the place beside the
//! store; what does the work is the root's ([`StoreExports`]), which holds the
//! store and its kernel. A refusal is said in its own coded diagnostic.

use std::sync::Arc;

use daemon_proto::v1;

use crate::{Answer, Api};

/// What exports the store where the daemon stands: the root's, which holds
/// the store, the kernel that folds it and the descriptors its rows are read
/// through.
pub trait StoreExports: Send + Sync {
    /// Write the export to `request.path`, a directory that does not exist
    /// yet (empty: the place beside the store).
    fn export(&self, request: v1::ExportStoreRequest) -> Answer<'_, v1::ExportStoreResponse>;
}

impl<E> Api<E> {
    /// The API, `ExportStore` served by `exports`.
    #[must_use]
    pub fn exporting(self, exports: Arc<dyn StoreExports>) -> Api<E> {
        Api {
            exports: Some(exports),
            ..self
        }
    }

    /// `ExportStore`.
    pub async fn export_store(
        &self,
        request: v1::ExportStoreRequest,
    ) -> Result<v1::ExportStoreResponse, crate::ApiError> {
        self.exports
            .as_ref()
            .ok_or_else(|| crate::ApiError::failed("this daemon serves no ExportStore"))?
            .export(request)
            .await
    }
}

#[cfg(test)]
#[path = "store_export.test.rs"]
mod tests;
