//! The entropy of the operating system, read through the file-system seam: the keys that the daemon and the runner make come from it.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Open};

/// 32 bytes of the system's entropy, or why not.
pub fn os_entropy(fs: Arc<dyn Fs>) -> impl Fn() -> std::io::Result<[u8; 32]> + Send + Sync {
    move || {
        let mut bytes = [0u8; 32];
        fs.open(Path::new("/dev/urandom"), Open::Read)?
            .read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real entropy gives different keys.
    #[test]
    fn the_real_entropy_gives_different_keys() {
        let fs: Arc<dyn Fs> =
            Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("a file system"));
        let a = os_entropy(Arc::clone(&fs))().unwrap();
        let b = os_entropy(fs)().unwrap();
        assert_ne!(a, b);
    }
}
