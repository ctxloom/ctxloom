//! The one shared key of the bus, written and read in ONE place: this file. The daemon and the runners get it through
//! [`Keys`]; a key for each runner later is another implementation of that trait, and nothing else changes.
//!
//! The key is a [`Token`]: its `Debug` is redacted and it is wiped when dropped. It is in the key file (0600, in a
//! directory of its own) and in the config of the bus (also 0600): never on a command line, in a log or in an error.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bearer_token::Token;
use file_system::{Fs, Open, Perms};
use os::Mode;

use crate::error::BusError;

/// Where the key of the bus comes from.
pub trait Keys: Send + Sync {
    /// The key of the bus, made first if there is none.
    fn shared(&self) -> Result<Token, BusError>;
}

/// 32 bytes of the system's entropy, or why not.
pub type Entropy = Box<dyn Fn() -> std::io::Result<[u8; 32]> + Send + Sync>;

/// The entropy of the operating system, read through the file-system seam.
pub fn os_entropy(fs: Arc<dyn Fs>) -> impl Fn() -> std::io::Result<[u8; 32]> + Send + Sync {
    move || {
        let mut bytes = [0u8; 32];
        fs.open(Path::new("/dev/urandom"), Open::Read)?
            .read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

/// The key in a file.
pub struct KeyFile {
    fs: Arc<dyn Fs>,
    path: PathBuf,
    entropy: Entropy,
}

impl KeyFile {
    /// The key at `path`, an absolute path; made from the system's entropy.
    pub fn new(fs: Arc<dyn Fs>, path: &Path) -> KeyFile {
        let entropy: Entropy = Box::new(os_entropy(Arc::clone(&fs)));
        KeyFile::with_entropy(fs, path, entropy)
    }

    pub fn with_entropy(fs: Arc<dyn Fs>, path: &Path, entropy: Entropy) -> KeyFile {
        KeyFile {
            fs,
            path: path.to_path_buf(),
            entropy,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn unusable(&self, why: impl ToString) -> BusError {
        BusError::KeyUnusable {
            path: self.path.display().to_string(),
            ext_err_txt: why.to_string(),
        }
    }

    /// The key as it is, none if there is none: a look that makes nothing.
    pub fn existing(&self) -> Result<Option<Token>, BusError> {
        self.read()
    }

    fn read(&self) -> Result<Option<Token>, BusError> {
        let meta = match self.fs.metadata(&self.path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(self.unusable(e)),
        };
        if let Some(mode) = meta.mode.filter(|m| m.bits() & 0o177 != 0) {
            return Err(BusError::KeyExposed {
                path: self.path.display().to_string(),
                mode: format!("{:o}", mode.bits() & 0o777),
            });
        }
        let text = self
            .fs
            .read_to_string(&self.path)
            .map_err(|e| self.unusable(e))?;
        // The error of a malformed token says only how long the text was; this says less.
        Token::from_text(text.trim())
            .map(Some)
            .map_err(|_| self.unusable("the file does not hold a key"))
    }

    /// Makes the key and puts it in place unless another got there first, in which case that one is read.
    fn make(&self) -> Result<Token, BusError> {
        let token = Token::from_bytes((self.entropy)().map_err(|e| self.unusable(e))?);
        let dir = self.path.parent().unwrap_or(Path::new("/"));
        self.fs
            .create_dir_all(dir, Mode::from_bits(0o700))
            .map_err(|e| self.unusable(e))?;
        let tmp = self
            .path
            .with_extension(format!("new{}", std::process::id()));
        self.fs
            .write_atomic(
                &tmp,
                token.to_text().as_bytes(),
                Perms::Exact(Mode::PRIVATE_FILE),
            )
            .map_err(|e| self.unusable(e))?;
        // Atomic and refusing a second: of two makers one wins, and the other reads the winner's.
        let placed = self.fs.rename_noreplace(&tmp, &self.path);
        let _ = self.fs.remove_file(&tmp);
        match placed {
            Ok(()) => Ok(token),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => self
                .read()?
                .ok_or_else(|| self.unusable("the key went away")),
            Err(e) => Err(self.unusable(e)),
        }
    }

    /// For the test of the race: the key is made as if it had been looked for, found nothing, and `between` ran after that.
    #[cfg(test)]
    fn make_after_look(&self, between: impl FnOnce() -> Token) -> Result<Token, BusError> {
        assert!(self.read()?.is_none());
        let _ = between();
        self.make()
    }
}

impl Keys for KeyFile {
    fn shared(&self) -> Result<Token, BusError> {
        match self.read()? {
            Some(token) => Ok(token),
            None => self.make(),
        }
    }
}

#[cfg(test)]
#[path = "key.test.rs"]
mod tests;
