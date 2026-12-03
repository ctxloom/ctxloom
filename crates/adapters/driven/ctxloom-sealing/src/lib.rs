//! The driven adapters of per-project seal keys: [`StoredSecrets`], which
//! gives a project the one key ctxloom generated and keeps for it
//! (`<home>/keys/<id>/seal.key`, made when it is first needed) as an opaque
//! [`run_ports::KeySet`]. No file of the project is a key source, and this
//! crate opens none. And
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
use file_system::{Fs, Kind};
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

/// The name of a project's key file, in its directory under `keys/`.
pub const GENERATED_KEY_FILE: &str = "seal.key";

/// The directory of ctxloom's home that holds keys and nothing else, so that
/// a mount can leave it out wholesale.
pub const KEYS_DIR: &str = "keys";

/// Whether `name` is a temp file `place_new` makes beside a key and a crash
/// can leave: `seal.key.<hex>.tmp`, exactly.
fn is_orphan_temp(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(GENERATED_KEY_FILE))
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .is_some_and(|nonce| !nonce.is_empty() && nonce.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Removes the orphan `seal.key.<hex>.tmp` files a crash left in the
/// directories `<home>/keys/<id>/`, and returns how many it removed. Only a
/// regular file of that exact name in a project's key directory is removed;
/// a link (the keys directory, a project's directory or a temp) is never
/// followed, and nothing outside `keys/` is looked at. It reads and says no
/// content. Best effort: what cannot be listed or removed is left for the
/// next start. The daemon calls it once as it starts (it alone holds keys).
pub fn sweep_orphan_temps(fs: &dyn Fs, home: &Path) -> usize {
    let keys = home.join(KEYS_DIR);
    if !fs
        .symlink_metadata(&keys)
        .is_ok_and(|meta| meta.kind == Kind::Dir)
    {
        return 0;
    }
    let Ok(projects) = fs.read_dir(&keys) else {
        return 0;
    };
    let mut swept = 0;
    for project in projects.iter().filter(|entry| entry.kind == Kind::Dir) {
        let dir = keys.join(&project.name);
        let Ok(files) = fs.read_dir(&dir) else {
            continue;
        };
        for file in files
            .iter()
            .filter(|entry| entry.kind == Kind::File && is_orphan_temp(&entry.name))
        {
            if fs.remove_file(&dir.join(&file.name)).is_ok() {
                swept += 1;
            }
        }
    }
    swept
}

/// Where the key of the project `project_id` is kept under ctxloom's `home`:
/// the one place a key is read from, made at or installed to.
pub fn stored_key_path(home: &Path, project_id: &str) -> std::path::PathBuf {
    home.join(KEYS_DIR)
        .join(project_id)
        .join(GENERATED_KEY_FILE)
}

/// Where a key was kept before `keys/`: moved to [`stored_key_path`] the first
/// time its project's key is asked for, and read nowhere else.
fn legacy_key_path(home: &Path, project_id: &str) -> std::path::PathBuf {
    home.join("projects")
        .join(project_id)
        .join(GENERATED_KEY_FILE)
}

/// The SHA-256 of the stored key file's bytes, none where there is no file or
/// it cannot be read: what a cache of a key set compares to learn that the key
/// was replaced, equal length or not. It holds nothing of the key.
pub fn stored_key_digest(fs: &dyn Fs, home: &Path, project_id: &str) -> Option<[u8; 32]> {
    let bytes = fs.read(&stored_key_path(home, project_id)).ok()?;
    Some(Sha256::digest(&bytes).into())
}

/// A project's seal key: the ONE key ctxloom GENERATES for it when it is first
/// needed and keeps itself (`<home>/keys/<id>/seal.key`: a random 256-bit key,
/// the file 0600 in a 0700 directory, never in the repository).
pub struct StoredSecrets {
    fs: Arc<dyn Fs>,
    /// ctxloom's home: the directory `keys/<id>/` is under.
    home: std::path::PathBuf,
}

impl StoredSecrets {
    pub fn new(fs: Arc<dyn Fs>, home: &Path) -> StoredSecrets {
        StoredSecrets {
            fs,
            home: home.to_path_buf(),
        }
    }

    /// Where the key of the project `evidence` names is, or why it has no place.
    /// The id is the project's one identity: an empty one has no key.
    fn key_path(
        &self,
        project: &str,
        evidence: &ProjectEvidence,
    ) -> Result<std::path::PathBuf, SealingError> {
        let id = evidence.project_id.as_str();
        if id.is_empty() {
            return Err(SealingError::Unregistered {
                project: project.to_string(),
            });
        }
        if id.contains(['/', '\\']) || id == "." || id == ".." {
            return Err(SealingError::Seal {
                field: String::new(),
                ext_err_txt: "the project has no name a directory can take".to_string(),
            });
        }
        Ok(stored_key_path(&self.home, id))
    }

    /// `dir`, made if it is not there, and left a real directory only its
    /// owner can enter: a link or a file in its place is refused, never
    /// followed.
    fn private_dir(&self, project: &str, dir: &Path) -> Result<(), SealingError> {
        let refused = |_: std::io::Error| no_key(project, dir);
        match self.fs.symlink_metadata(dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self
                .fs
                .create_dir_all(dir, os::Mode::from_bits(0o700))
                .map_err(refused)?,
            Err(e) => return Err(refused(e)),
            Ok(_) => {}
        }
        let meta = self.fs.symlink_metadata(dir).map_err(refused)?;
        if meta.kind != Kind::Dir {
            return Err(no_key(project, dir));
        }
        if meta
            .mode
            .is_some_and(|mode| mode != os::Mode::from_bits(0o700))
        {
            self.fs
                .set_permissions(dir, os::Mode::from_bits(0o700))
                .map_err(refused)?;
        }
        Ok(())
    }

    /// The key's directories, made private: `keys/` and `keys/<id>/`.
    fn private_dirs(&self, project: &str, path: &Path) -> Result<(), SealingError> {
        let dir = path.parent().ok_or_else(|| no_key(project, path))?;
        self.private_dir(project, &self.home.join(KEYS_DIR))?;
        self.private_dir(project, dir)
    }

    /// The text of the stored key at `path`, none where there is none. A file
    /// that is no regular file is refused; one others could read is made
    /// private before it is read.
    fn stored(&self, project: &str, path: &Path) -> Result<Option<String>, SealingError> {
        let meta = match self.fs.symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(no_key(project, path)),
            Ok(meta) => meta,
        };
        if meta.kind != Kind::File {
            return Err(SealingError::BadKey {
                project: project.to_string(),
                file: path.display().to_string(),
            });
        }
        if meta
            .mode
            .is_some_and(|mode| mode != os::Mode::from_bits(0o600))
        {
            self.fs
                .set_permissions(path, os::Mode::from_bits(0o600))
                .map_err(|_| no_key(project, path))?;
        }
        match self.fs.read(path) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).trim().to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(no_key(project, path)),
        }
    }

    /// A key at the old place, moved to `path` unless one is already there:
    /// once, atomically, and then the old place is read by no one.
    fn adopt_legacy(
        &self,
        project: &str,
        project_id: &str,
        path: &Path,
    ) -> Result<(), SealingError> {
        let legacy = legacy_key_path(&self.home, project_id);
        match self.fs.symlink_metadata(&legacy) {
            Ok(meta) if meta.kind == Kind::File => {}
            _ => return Ok(()),
        }
        self.private_dirs(project, path)?;
        match self.fs.rename_noreplace(&legacy, path) {
            Ok(()) => Ok(()),
            // another start moved it first, or a key stands: nothing to move
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::NotFound
                ) =>
            {
                Ok(())
            }
            Err(_) => Err(no_key(project, path)),
        }
    }

    /// The key of `project`, made now if it is not there yet. A first need
    /// that races another makes ONE key: it is written beside its place and
    /// moved in without replacing (a file already there wins), and what is
    /// read back is the one that stands.
    fn generate(&self, project: &str, path: &Path) -> Result<String, SealingError> {
        let failed = |why: String| SealingError::Seal {
            field: String::new(),
            ext_err_txt: why,
        };
        if let Some(held) = self.stored(project, path)? {
            return Ok(held);
        }
        self.private_dirs(project, path)?;
        let fresh = RecipientPrivateKey::generate().map_err(|e| failed(e.to_string()))?;
        let text = hex::encode(fresh.expose_secret());
        if self.place_new(project, path, &text)? {
            return Ok(text);
        }
        self.stored(project, path)?
            .ok_or_else(|| SealingError::BadKey {
                project: project.to_string(),
                file: path.display().to_string(),
            })
    }

    /// `text` as the key at `path`, written beside it and moved in without
    /// replacing: whether it was placed, false where a key already stands. The
    /// directories are `private_dirs`' to have made.
    fn place_new(&self, project: &str, path: &Path, text: &str) -> Result<bool, SealingError> {
        let dir = path.parent().ok_or_else(|| no_key(project, path))?;
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|e| SealingError::Seal {
            field: String::new(),
            ext_err_txt: e.to_string(),
        })?;
        let beside = dir.join(format!("{GENERATED_KEY_FILE}.{}.tmp", hex::encode(nonce)));
        self.fs
            .write_atomic(
                &beside,
                text.as_bytes(),
                file_system::Perms::Exact(os::Mode::from_bits(0o600)),
            )
            .map_err(|_| no_key(project, path))?;
        let placed = self.fs.rename_noreplace(&beside, path);
        let _ = self.fs.remove_file(&beside);
        match placed {
            Ok(()) => {
                let _ = self.fs.sync_dir(dir);
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(_) => Err(no_key(project, path)),
        }
    }

    /// The path of the key of `project_id`, and its text if it has one (a key
    /// at the old place moved first); an id that names no project is `Unregistered`.
    fn existing(
        &self,
        project: &str,
        project_id: &str,
    ) -> Result<(std::path::PathBuf, Option<String>), SealingError> {
        let evidence = ProjectEvidence {
            project_id: project_id.to_string(),
        };
        let path = self.key_path(project, &evidence)?;
        self.adopt_legacy(project, project_id, &path)?;
        let held = self.stored(project, &path)?;
        Ok((path, held))
    }

    /// Writes the key of `project_id` to the NEW file `dest`, created 0600 and
    /// never overwriting: the key never leaves this process but in that file,
    /// and no message holds it. A project with no key has none to export (an
    /// export makes none).
    pub fn export_key(
        &self,
        project: &str,
        project_id: &str,
        dest: &Path,
    ) -> Result<(), SealingError> {
        let (path, held) = self.existing(project, project_id)?;
        let text = held.ok_or_else(|| no_key(project, &path))?;
        let said = |e: std::io::Error| SealingError::KeyFile {
            file: dest.display().to_string(),
            ext_err_txt: e.to_string(),
        };
        let mut file = match self.fs.open(
            dest,
            file_system::Open::CreateNew(os::Mode::from_bits(0o600)),
        ) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(SealingError::KeyFileExists {
                    file: dest.display().to_string(),
                })
            }
            Err(e) => return Err(said(e)),
        };
        // The file's bytes, then its directory entry: a backup that reported
        // success must survive a power loss.
        let wrote = std::io::Write::write_all(&mut file, format!("{text}\n").as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| dest.parent().map_or(Ok(()), |dir| self.fs.sync_dir(dir)));
        if let Err(e) = wrote {
            let _ = self.fs.remove_file(dest);
            return Err(said(e));
        }
        Ok(())
    }

    /// The key in `source`, as hex normalised, or why it is none.
    fn read_import(&self, source: &Path) -> Result<String, SealingError> {
        let said = |why: String| SealingError::KeyFile {
            file: source.display().to_string(),
            ext_err_txt: why,
        };
        // Invariant: what is read is a regular file of at most MAX_KEY_FILE
        // bytes, and a path that is not one is refused before any read. The
        // path is the caller's. The port has no non-blocking open, so the
        // type is told by `metadata` BEFORE the open (a FIFO's open would
        // block) and by the descriptor's own `metadata` after it. Residual: a
        // swap of the file for a FIFO between those two can still block the
        // open; it needs write access to the directory the file is in, which
        // the caller or the daemon's user already has, so it gains nothing.
        let meta = self.fs.metadata(source).map_err(|e| said(e.to_string()))?;
        if meta.kind != Kind::File {
            return Err(said(NOT_A_FILE.to_string()));
        }
        let file = self
            .fs
            .open(source, file_system::Open::Read)
            .map_err(|e| said(e.to_string()))?;
        if !file.metadata().is_ok_and(|opened| opened.is_file()) {
            return Err(said(NOT_A_FILE.to_string()));
        }
        // A key file is 64 digits and some whitespace: one byte past the cap
        // is read to tell an oversized file from one that fills it exactly.
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_KEY_FILE + 1), &mut bytes)
            .map_err(|e| said(e.to_string()))?;
        if bytes.len() as u64 > MAX_KEY_FILE {
            return Err(said(TOO_LARGE.to_string()));
        }
        let text = String::from_utf8_lossy(&bytes);
        let decoded = hex::decode(text.trim())
            .ok()
            .filter(|bytes| bytes.len() == 32)
            .ok_or_else(|| said("not 64 hexadecimal digits".to_string()))?;
        Ok(hex::encode(decoded))
    }

    /// Installs the key in `source` as `project_id`'s, when the project has no
    /// key; the same key already there changes nothing; a different one is
    /// refused (`KeyConflict`) and the stored key stands.
    pub fn import_key(
        &self,
        project: &str,
        project_id: &str,
        source: &Path,
    ) -> Result<Imported, SealingError> {
        let (path, held) = self.existing(project, project_id)?;
        let wanted = self.read_import(source)?;
        let same_as = |held: &str| -> Result<Imported, SealingError> {
            let held = key_of(project, &path, held)?;
            if hex::encode(held.expose_secret()) == wanted {
                Ok(Imported::Unchanged)
            } else {
                Err(SealingError::KeyConflict {
                    project: project.to_string(),
                })
            }
        };
        if let Some(held) = held {
            return same_as(&held);
        }
        self.private_dirs(project, &path)?;
        if self.place_new(project, &path, &wanted)? {
            return Ok(Imported::Installed);
        }
        // another start made a key between the check and the move
        match self.stored(project, &path)? {
            Some(held) => same_as(&held),
            None => Err(no_key(project, &path)),
        }
    }

    /// Installs the key in `source` as `project_id`'s whatever it has now: the
    /// values the old key sealed no longer open. Destroys a key, so the purge
    /// build's alone.
    #[cfg(feature = "purge")]
    pub fn replace_key(
        &self,
        project: &str,
        project_id: &str,
        source: &Path,
    ) -> Result<(), SealingError> {
        let (path, _) = self.existing(project, project_id)?;
        let wanted = self.read_import(source)?;
        self.private_dirs(project, &path)?;
        self.fs
            .write_atomic(
                &path,
                wanted.as_bytes(),
                file_system::Perms::Exact(os::Mode::from_bits(0o600)),
            )
            .map_err(|_| no_key(project, &path))
    }
}

/// What an import did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Imported {
    /// The project had no key: this one is its key now.
    Installed,
    /// The project already had this very key.
    Unchanged,
}

/// The most an import source may hold: 64 hex digits and whitespace.
const MAX_KEY_FILE: u64 = 256;
const NOT_A_FILE: &str = "not a regular file";
const TOO_LARGE: &str = "larger than a key file";

/// `project` has no key: its place `path` cannot be read or made.
fn no_key(project: &str, path: &Path) -> SealingError {
    SealingError::NoKey {
        project: project.to_string(),
        file: path.display().to_string(),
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
        self.adopt_legacy(project, &evidence.project_id, &path)?;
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
