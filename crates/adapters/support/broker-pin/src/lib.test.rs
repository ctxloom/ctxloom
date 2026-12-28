//! The pin and what a sibling is against it.

use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Rooted};

use sha2::{Digest, Sha256};

use super::{
    inspect, pinned_binary_sha256, pinned_version, platform, sibling_of, version_within, Found,
};

const FAKE: &str = "#!/bin/sh\necho 'nats-server: v9.9.9'\n";

/// The host's own filesystem, for real paths.
fn fs() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).unwrap())
}

/// The checksum of the file as it was installed (the installer may add to it).
fn sha(path: &Path) -> String {
    hex::encode(Sha256::digest(fs().read(path).expect("the installed file")))
}

fn sibling() -> (Rooted, std::path::PathBuf) {
    let root = Rooted::temp().unwrap();
    let path = fixture_program::install_program(&*fs(), &root.root().join("nats-server"), FAKE)
        .expect("a fake sibling");
    (root, path)
}

/// A sibling that is not there is missing.
#[test]
fn test_a_sibling_that_is_not_there_is_missing() {
    let root = Rooted::temp().unwrap();
    let found = inspect(&*fs(), &root.root().join("nats-server"), "v9.9.9", None);
    assert_eq!(found, Found::Missing);
}

/// A sibling of another version is told by the version it says.
#[test]
fn test_a_sibling_of_another_version_says_which() {
    let (_root, path) = sibling();
    assert_eq!(
        inspect(&*fs(), &path, "v2.14.10", None),
        Found::Version {
            found: "v9.9.9".to_string()
        }
    );
}

/// A sibling of the pinned version whose bytes are not the pinned file's is
/// altered, and says both checksums.
#[test]
fn test_a_sibling_of_the_pinned_version_with_other_bytes_is_altered() {
    let (_root, path) = sibling();
    let found = inspect(&*fs(), &path, "v9.9.9", Some(&"0".repeat(64)));
    assert_eq!(
        found,
        Found::Altered {
            found: sha(&path),
            expected: "0".repeat(64)
        }
    );
}

/// The pinned version with the pinned bytes is sound; with no checksum
/// pinned for the machine, the version alone is judged.
#[test]
fn test_a_sibling_of_the_pinned_version_and_bytes_is_sound() {
    let (_root, path) = sibling();
    assert_eq!(
        inspect(&*fs(), &path, "v9.9.9", Some(&sha(&path))),
        Found::Sound
    );
    assert_eq!(inspect(&*fs(), &path, "v9.9.9", None), Found::Sound);
}

/// The sibling is beside the executable, whatever PATH holds.
#[test]
fn test_the_sibling_is_beside_the_executable() {
    let exe = Path::new("/home/u/.local/lib/ctxloom/ctxloom");
    assert_eq!(
        sibling_of(exe).parent(),
        Path::new("/home/u/.local/lib/ctxloom").into()
    );
}

/// The pin names a version and, for this machine's platform, the checksum
/// the sibling must have.
#[test]
fn test_the_pin_names_a_version_and_a_checksum_for_this_platform() {
    assert!(pinned_version().starts_with('v'), "{}", pinned_version());
    assert!(platform().is_some(), "a pinned platform");
    assert_eq!(pinned_binary_sha256().map(str::len), Some(64));
}

/// A sibling that never answers is ended at the bound, and the bound is named.
#[test]
fn test_a_sibling_that_never_says_its_version_is_not_waited_for() {
    let root = Rooted::temp().unwrap();
    let silent = fixture_program::install_program(
        &*fs(),
        &root.root().join("nats-server"),
        "#!/bin/sh\nexec sleep 600\n",
    )
    .expect("a silent sibling");
    let why = version_within(&silent, std::time::Duration::from_millis(200)).unwrap_err();
    assert!(why.contains("did not answer --version"), "{why}");
}
