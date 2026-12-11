//! The export's files as they are written: each new (0600), counted and
//! hashed as it goes, and listed in the manifest; and the descriptor sets
//! merged into the one `FileDescriptorSet` the export holds.

use std::path::{Path, PathBuf};

use angzarr_store_transfer::ExportError;
use file_system::Fs;

use super::StoreExportError;

/// An I/O failure at `path`, as the export says it.
pub(super) fn io(path: &Path) -> impl Fn(std::io::Error) -> StoreExportError + '_ {
    move |e| StoreExportError::Io {
        path: path.display().to_string(),
        detail: e.to_string(),
    }
}

/// A new file of the export (0600: the store's rows are its owner's alone),
/// its bytes counted and hashed as they are written.
pub(super) struct Hashed {
    path: PathBuf,
    file: std::io::BufWriter<std::fs::File>,
    sha: sha2::Sha256,
    bytes: u64,
}

impl Hashed {
    pub(super) fn create(fs: &dyn Fs, path: &Path) -> Result<Hashed, StoreExportError> {
        let file = fs
            .open(
                path,
                file_system::Open::CreateNew(os::Mode::from_bits(0o600)),
            )
            .map_err(io(path))?;
        Ok(Hashed {
            path: path.to_path_buf(),
            file: std::io::BufWriter::new(file),
            sha: sha2::Digest::new(),
            bytes: 0,
        })
    }

    /// A new file holding `bytes`.
    pub(super) fn written(
        fs: &dyn Fs,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Hashed, StoreExportError> {
        let mut file = Hashed::create(fs, path)?;
        std::io::Write::write_all(&mut file, bytes).map_err(io(path))?;
        Ok(file)
    }

    /// The file flushed and made durable, as the manifest lists it.
    pub(super) fn finish(
        self,
        fs: &dyn Fs,
        name: &str,
    ) -> Result<serde_json::Value, StoreExportError> {
        let file = self
            .file
            .into_inner()
            .map_err(|e| io(&self.path)(e.into_error()))?;
        fs.sync_file(&file, &self.path).map_err(io(&self.path))?;
        Ok(serde_json::json!({
            "name": name,
            "bytes": self.bytes,
            "sha256": hex::encode(sha2::Digest::finalize(self.sha)),
        }))
    }
}

impl std::io::Write for Hashed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf)?;
        sha2::Digest::update(&mut self.sha, &buf[..n]);
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// The sets as one `FileDescriptorSet`, each file once (the first set to
/// hold it gives it).
pub(super) fn merged(sets: &[&[u8]]) -> Result<Vec<u8>, StoreExportError> {
    use prost::Message as _;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = prost_types::FileDescriptorSet::default();
    for (index, set) in (1u64..).zip(sets) {
        let set = prost_types::FileDescriptorSet::decode(*set)
            .map_err(|_| ExportError::DescriptorSet { index })?;
        out.file.extend(
            set.file
                .into_iter()
                .filter(|f| seen.insert(f.name().to_string())),
        );
    }
    Ok(out.encode_to_vec())
}
