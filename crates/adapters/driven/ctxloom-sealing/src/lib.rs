//! The driven adapters of per-project seal keys: [`StoredSecrets`], which
//! gives a project the key ctxloom generated and keeps for it
//! (`<home>/projects/<id>/seal.key`, made at its first sealing) as an opaque
//! one-key [`run_ports::KeySet`]. No file of the project (its `.env`
//! included) is a key source, and this crate opens none. And
//! [`AngzarrSealer`], which seals and opens with one over angzarr-sealed
//! (RFC 9180 HPKE to the key's own public half, the OS random source). All
//! key material and crypto are here and nowhere else.
//!
//! A key is 64 hexadecimal digits, an X25519 private key. A key's id is
//! derived from its public half, so the id on a sealed value names the key
//! that opens it.

use std::path::Path;
use std::sync::Arc;

use angzarr_sealed::{open_with, KeyId, KeySet, OpenError, RecipientPrivateKey, Sealed};
use file_system::Fs;
use prost::Message;
use run_ports::{KeyInfo, ProjectEvidence, ProjectSecrets, Sealer, SealingError};
use sha2::{Digest, Sha256};

/// A key's id: the first eight hex digits of the SHA-256 of its public half.
fn id_of(key: &RecipientPrivateKey) -> KeyId {
    let digest = Sha256::digest(key.public_key().as_bytes());
    KeyId::new(format!("k-{}", hex::encode(&digest[..4])))
}

/// A key's fingerprint: the first sixteen bytes of the SHA-256 of its public
/// half, in hex: enough to tell keys apart, nothing of the key.
fn fingerprint_of(key: &RecipientPrivateKey) -> String {
    hex::encode(&Sha256::digest(key.public_key().as_bytes())[..16])
}

fn key_of(project: &str, file: &Path, text: &str) -> Result<RecipientPrivateKey, SealingError> {
    let bad = || SealingError::BadKey {
        project: project.to_string(),
        file: file.display().to_string(),
    };
    let bytes = hex::decode(text.trim()).map_err(|_| bad())?;
    let bytes: [u8; 32] = bytes.try_into().map_err(|_| bad())?;
    Ok(RecipientPrivateKey::from_bytes(bytes))
}

fn info_of(key: &RecipientPrivateKey) -> KeyInfo {
    KeyInfo {
        id: id_of(key).as_str().to_string(),
        fingerprint: fingerprint_of(key),
    }
}

/// The file ctxloom keeps a project's generated key in, under the project's
/// own directory of ctxloom's home.
pub const GENERATED_KEY_FILE: &str = "seal.key";

/// Where the key of the project `project_id` is kept under ctxloom's `home`:
/// the one place a key is read from or made at, for whoever must notice it
/// change.
pub fn stored_key_path(home: &Path, project_id: &str) -> std::path::PathBuf {
    home.join("projects")
        .join(project_id)
        .join(GENERATED_KEY_FILE)
}

/// A project's seal key: the key ctxloom GENERATES for it at its first
/// sealing and keeps itself (`<home>/projects/<id>/seal.key`, a random 256-bit
/// key, mode 0600, never in the repository). It is the project's only key.
pub struct StoredSecrets {
    fs: Arc<dyn Fs>,
    /// ctxloom's home: the directory `projects/<id>/` is under.
    home: std::path::PathBuf,
}

impl StoredSecrets {
    pub fn new(fs: Arc<dyn Fs>, home: &Path) -> StoredSecrets {
        StoredSecrets {
            fs,
            home: home.to_path_buf(),
        }
    }

    /// Where `project`'s generated key is, or why it has no place.
    fn key_path(
        &self,
        project: &str,
        evidence: &ProjectEvidence,
    ) -> Result<std::path::PathBuf, SealingError> {
        let id = if evidence.project_id.is_empty() {
            project
        } else {
            evidence.project_id.as_str()
        };
        if id.is_empty() || id.contains(['/', '\\']) || id == "." || id == ".." {
            return Err(SealingError::Seal {
                field: String::new(),
                ext_err_txt: "the project has no name a directory can take".to_string(),
            });
        }
        Ok(stored_key_path(&self.home, id))
    }

    /// The text of the generated key at `path`, none where there is none.
    fn generated(&self, path: &Path) -> Option<String> {
        let bytes = self.fs.read(path).ok()?;
        Some(String::from_utf8_lossy(&bytes).trim().to_string())
    }

    /// The generated key of `project`, made now if it is not there yet. A
    /// first launch that races another makes ONE key: it is written beside
    /// its place and moved in without replacing (a file already there wins),
    /// and what is read back is the one that stands.
    fn generate(&self, project: &str, path: &Path) -> Result<String, SealingError> {
        let failed = |why: String| SealingError::Seal {
            field: String::new(),
            ext_err_txt: why,
        };
        if let Some(held) = self.generated(path) {
            return Ok(held);
        }
        let dir = path
            .parent()
            .ok_or_else(|| failed("no directory".to_string()))?;
        self.fs
            .create_dir_all(dir, os::Mode::from_bits(0o700))
            .map_err(|e| failed(e.to_string()))?;
        let fresh = RecipientPrivateKey::generate().map_err(|e| failed(e.to_string()))?;
        let text = hex::encode(fresh.expose_secret());
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|e| failed(e.to_string()))?;
        let beside = dir.join(format!("{GENERATED_KEY_FILE}.{}.tmp", hex::encode(nonce)));
        self.fs
            .write_atomic(
                &beside,
                text.as_bytes(),
                file_system::Perms::Exact(os::Mode::from_bits(0o600)),
            )
            .map_err(|e| failed(e.to_string()))?;
        let placed = self.fs.rename_noreplace(&beside, path);
        let _ = self.fs.remove_file(&beside);
        match placed {
            Ok(()) => Ok(text),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                self.generated(path).ok_or_else(|| SealingError::BadKey {
                    project: project.to_string(),
                    file: path.display().to_string(),
                })
            }
            Err(e) => Err(failed(e.to_string())),
        }
    }
}

fn set_of(project: &str, file: &Path, text: &str) -> Result<run_ports::KeySet, SealingError> {
    let key = key_of(project, file, text)?;
    let info = info_of(&key);
    let set = KeySet::new(id_of(&key), key);
    Ok(run_ports::KeySet::new(info, Vec::new(), Arc::new(set)))
}

impl ProjectSecrets for StoredSecrets {
    fn key_set(
        &self,
        project: &str,
        evidence: &ProjectEvidence,
    ) -> Result<run_ports::KeySet, SealingError> {
        let path = self.key_path(project, evidence)?;
        let stored = self.generate(project, &path)?;
        set_of(project, &path, &stored)
    }
}

/// Seals and opens over angzarr-sealed.
#[derive(Clone, Copy, Debug, Default)]
pub struct AngzarrSealer;

fn angzarr_set(keys: &run_ports::KeySet) -> Result<&KeySet, SealingError> {
    keys.material()
        .downcast_ref::<KeySet>()
        .ok_or_else(|| SealingError::Seal {
            field: String::new(),
            ext_err_txt: "the key set was not made by this adapter".to_string(),
        })
}

impl Sealer for AngzarrSealer {
    fn seal(
        &self,
        keys: &run_ports::KeySet,
        field: &str,
        plain: &[u8],
    ) -> Result<Vec<u8>, SealingError> {
        let sealed = angzarr_set(keys)?
            .seal(field.as_bytes(), plain)
            .map_err(|e| SealingError::Seal {
                field: field.to_string(),
                ext_err_txt: e.to_string(),
            })?;
        Ok(sealed.encode_to_vec())
    }

    fn open(
        &self,
        keys: &run_ports::KeySet,
        field: &str,
        sealed: &[u8],
    ) -> Result<Vec<u8>, SealingError> {
        let failed = |e: &dyn std::fmt::Display| SealingError::Open {
            field: field.to_string(),
            ext_err_txt: e.to_string(),
        };
        let sealed = Sealed::decode(sealed).map_err(|e| failed(&e))?;
        match open_with(angzarr_set(keys)?, &sealed, field.as_bytes()) {
            Ok(plain) => Ok(plain.into_vec()),
            Err(OpenError::UnknownKey { key_id }) => Err(SealingError::UnknownKey {
                project: String::new(),
                key_id,
            }),
            Err(e) => Err(failed(&e)),
        }
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
