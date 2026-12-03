//! A project's seal key moved to and from a file BY THE DAEMON (ONE WRITER):
//! `ExportSealKey`, `ImportSealKey` and, in a `purge` build, `ReplaceSealKey`.
//! The client names the project and an ABSOLUTE path; the daemon, which holds
//! the keys, writes or reads that file as itself. The key is in no request or
//! answer (the answer holds the key's public id), and a failure is said in its
//! coded diagnostic, never a value.
//!
//! The path is the caller's, and the daemon acts on it with its own
//! authority: whoever holds the daemon's bearer can have the key written to
//! any new file the daemon's user can create, or the key of any file the
//! daemon's user can read (64 hex digits only) installed as a project's.
//! That reach is the user's own, and the bearer is the user's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use daemon_api::{Answer, ApiError, Keys};
use daemon_proto::v1;
use file_system::Fs;
use run_ports::{ProjectEvidence, ProjectFacts, ProjectSecrets, SealingError};

/// The key RPCs where the daemon stands.
pub(crate) struct KeyFiles {
    pub(crate) fs: Arc<dyn Fs>,
    /// ctxloom's home: the keys are under it.
    pub(crate) home: PathBuf,
    /// The registered projects, by harp or id.
    pub(crate) facts: Arc<dyn ProjectFacts>,
}

impl KeyFiles {
    fn secrets(&self) -> ctxloom_sealing::StoredSecrets {
        ctxloom_sealing::StoredSecrets::new(Arc::clone(&self.fs), &self.home)
    }

    /// The project's id, as its registry holds it: a project that is not
    /// registered, or has no id, has no key.
    fn evidence(&self, project: &str) -> Result<ProjectEvidence, ApiError> {
        self.facts
            .evidence(project)
            .filter(|evidence| !evidence.project_id.is_empty())
            .ok_or_else(|| {
                ApiError::diagnosed(&SealingError::Unregistered {
                    project: project.to_string(),
                })
            })
    }

    /// `path` as an absolute path, or why it is none: a relative path would
    /// be the DAEMON's directory's, not the caller's.
    fn absolute(path: &str) -> Result<&Path, ApiError> {
        let said = |why: &str| {
            ApiError::diagnosed(&SealingError::KeyFile {
                file: path.to_string(),
                ext_err_txt: why.to_string(),
            })
        };
        if path.is_empty() {
            return Err(said("no file is named"));
        }
        let path = Path::new(path);
        path.is_absolute()
            .then_some(path)
            .ok_or_else(|| said("the path is not absolute"))
    }

    /// The id of the project's key now (public: derived from its public half).
    fn key_id(&self, project: &str, evidence: &ProjectEvidence) -> Result<String, ApiError> {
        self.secrets()
            .key_set(project, evidence)
            .map(|keys| keys.current().id.clone())
            .map_err(|e| ApiError::diagnosed(&e))
    }
}

fn refused(error: &SealingError) -> ApiError {
    ApiError::diagnosed(error)
}

impl Keys for KeyFiles {
    fn export(&self, request: v1::ExportSealKeyRequest) -> Answer<'_, v1::ExportSealKeyResponse> {
        Box::pin(async move {
            let evidence = self.evidence(&request.project)?;
            let path = Self::absolute(&request.path)?;
            self.secrets()
                .export_key(&request.project, &evidence.project_id, path)
                .map_err(|e| refused(&e))?;
            Ok(v1::ExportSealKeyResponse {
                key_id: self.key_id(&request.project, &evidence)?,
            })
        })
    }

    fn import(&self, request: v1::ImportSealKeyRequest) -> Answer<'_, v1::ImportSealKeyResponse> {
        Box::pin(async move {
            let evidence = self.evidence(&request.project)?;
            let path = Self::absolute(&request.path)?;
            let done = self
                .secrets()
                .import_key(&request.project, &evidence.project_id, path)
                .map_err(|e| refused(&e))?;
            Ok(v1::ImportSealKeyResponse {
                key_id: self.key_id(&request.project, &evidence)?,
                installed: done == ctxloom_sealing::Imported::Installed,
            })
        })
    }

    #[cfg(feature = "purge")]
    fn replace(
        &self,
        request: v1::ReplaceSealKeyRequest,
    ) -> Answer<'_, v1::ReplaceSealKeyResponse> {
        Box::pin(async move {
            let evidence = self.evidence(&request.project)?;
            let path = Self::absolute(&request.path)?;
            self.secrets()
                .replace_key(&request.project, &evidence.project_id, path)
                .map_err(|e| refused(&e))?;
            Ok(v1::ReplaceSealKeyResponse {
                key_id: self.key_id(&request.project, &evidence)?,
            })
        })
    }
}

#[cfg(test)]
#[path = "key_files.test.rs"]
mod tests;
