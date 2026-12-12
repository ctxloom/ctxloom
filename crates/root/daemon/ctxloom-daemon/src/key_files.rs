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
//!
//! It also keeps the daemon's own TLS identity in the data directory
//! ([`load_or_mint_identity`]), so a client that outlives the daemon pins
//! the same certificate after a restart.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use daemon_api::{Answer, ApiError, Keys};
use daemon_proto::v1;
use file_system::{Fs, Perms};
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

/// The daemon's TLS identity as kept in its data directory, and why it was
/// not the kept one when it was minted anew.
pub(crate) struct KeptIdentity {
    pub(crate) identity: local_record::TlsIdentity,
    /// Set when a file was there but unusable (corrupt, partial, expired or
    /// from the future) and a fresh identity replaced it; the daemon says it.
    pub(crate) reminted: Option<String>,
}

const IDENTITY_FILE: &str = "tls-identity";
const IDENTITY_HEADER: &str = "ctxloom-daemon-identity 1";

/// Where the identity is kept: under the daemon's directory in the ctxloom
/// home.
pub(crate) fn identity_path(home: &Path) -> PathBuf {
    home.join(run_ports::DAEMON_DIR).join(IDENTITY_FILE)
}

/// An identity is renewed once half its lifetime has passed, so a certificate
/// a client pins never lapses while that client is attached.
fn renew_after() -> Duration {
    Duration::from_secs(run_ports::DAEMON_CERT_LIFETIME_SECONDS as u64 / 2)
}

/// The identity kept in `home`, or a freshly minted one when none is kept or
/// the kept one is unusable. The minted identity is written whole in one
/// atomic replace, so a crash leaves the old file or the new, never a mix;
/// a file cut short by anything else is found by [`parse_identity`] and
/// re-minted.
pub(crate) fn load_or_mint_identity(
    fs: &dyn Fs,
    home: &Path,
    names: &local_tls::CertNames,
    now: SystemTime,
) -> Result<KeptIdentity, String> {
    let path = identity_path(home);
    let reminted = match fs.read_to_string(&path) {
        Ok(text) => match parse_identity(&text, now) {
            Ok(identity) => {
                return Ok(KeptIdentity {
                    identity,
                    reminted: None,
                })
            }
            Err(why) => Some(format!("{}: {why}; minted a new identity", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(format!(
            "{}: unreadable ({e}); minted a new identity",
            path.display()
        )),
    };
    let identity = local_tls::mint(
        names,
        now,
        Duration::from_secs(run_ports::DAEMON_CERT_LIFETIME_SECONDS as u64),
    )
    .map_err(|e| coded_diagnostic::Diagnostic::code(&e).to_string())?;
    keep_identity(fs, &path, &identity, now)?;
    Ok(KeptIdentity { identity, reminted })
}

fn keep_identity(
    fs: &dyn Fs,
    path: &Path,
    identity: &local_record::TlsIdentity,
    now: SystemTime,
) -> Result<(), String> {
    let minted = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let text = format!(
        "{IDENTITY_HEADER}\n{minted}\n{}\n{}",
        identity.public().to_base64(),
        identity.key_pem()
    );
    let failed = |e: std::io::Error| format!("{}: not kept ({e})", path.display());
    if let Some(dir) = path.parent() {
        fs.create_dir_all(dir, os::Mode::from_bits(0o700))
            .map_err(failed)?;
    }
    fs.write_atomic(
        path,
        text.as_bytes(),
        Perms::Exact(os::Mode::from_bits(0o600)),
    )
    .map_err(failed)
}

/// The kept identity in `text`, or what is wrong with it.
fn parse_identity(text: &str, now: SystemTime) -> Result<local_record::TlsIdentity, String> {
    let mut lines = text.splitn(4, '\n');
    if lines.next() != Some(IDENTITY_HEADER) {
        return Err("not an identity file".to_string());
    }
    let minted: u64 = lines
        .next()
        .and_then(|line| line.parse().ok())
        .ok_or("no mint time")?;
    let cert = lines
        .next()
        .and_then(|line| local_record::PublicCert::from_base64(line).ok())
        .ok_or("no certificate")?;
    let key = lines
        .next()
        .filter(|key| key.starts_with("-----BEGIN") && key.contains("-----END"))
        .ok_or("no private key")?;
    let age = now
        .duration_since(UNIX_EPOCH + Duration::from_secs(minted))
        .map_err(|_| "minted in the future")?;
    if age >= renew_after() {
        return Err(format!("minted {}s ago, due for renewal", age.as_secs()));
    }
    Ok(local_record::TlsIdentity::new(cert, key))
}

#[cfg(test)]
#[path = "key_files.test.rs"]
mod tests;
