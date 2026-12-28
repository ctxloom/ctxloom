//! The broker's pin: the nats-server version this build runs beside ctxloom,
//! the SHA-256 of the file it must be, and what a sibling found there is.
//! The supervisor refuses a sibling of another version, and `doctor` says
//! which of the three a sibling is off by.

use std::path::{Path, PathBuf};
use std::time::Duration;

use file_system::Fs;
use process_env::EnvSnapshot;
use run_within::{run_within, Spec, Within};
use sha2::{Digest, Sha256};

/// The pin file: the version, and per platform the archive's checksum and
/// the checksum of the nats-server file inside it.
const PIN: &str = include_str!("../nats-server.pin");

/// The version the pin names, `v2.14.10`.
pub fn pinned_version() -> &'static str {
    pin_value("version").unwrap_or_default()
}

fn pin_value(key: &str) -> Option<&'static str> {
    PIN.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
}

/// The pin's name for this machine, `linux-amd64`; none where no build is
/// pinned.
pub fn platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux-amd64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("macos", "x86_64") => Some("darwin-amd64"),
        ("macos", "aarch64") => Some("darwin-arm64"),
        ("windows", "x86_64") => Some("windows-amd64"),
        _ => None,
    }
}

/// The SHA-256 the sibling file must have on this machine; none where no
/// build is pinned.
pub fn pinned_binary_sha256() -> Option<&'static str> {
    pin_value(&format!("binary-sha256-{}", platform()?))
}

/// The sibling's file name, with the platform's executable suffix.
pub fn sibling_name() -> String {
    format!("nats-server{}", std::env::consts::EXE_SUFFIX)
}

/// Where the sibling is: beside `executable`, never searched for on PATH.
pub fn sibling_of(executable: &Path) -> PathBuf {
    executable.with_file_name(sibling_name())
}

/// How long a sibling is given to say its version. A nats-server answers at once, so this only bounds one that never does:
/// the supervisor and `doctor` go on instead of waiting for it.
const VERSION_WITHIN: Duration = Duration::from_secs(10);

/// What `<sibling> --version` says, as the version: `v2.14.10`.
pub fn version_of(sibling: &Path) -> Result<String, String> {
    version_within(sibling, VERSION_WITHIN)
}

fn version_within(sibling: &Path, within: Duration) -> Result<String, String> {
    let spec = Spec::new(sibling)
        .args(["--version"])
        .envs(EnvSnapshot::from_process().vars());
    let out = run_within(&spec, &Within::new(within)).map_err(|e| e.io().to_string())?;
    if out.status.is_none() {
        return Err(format!(
            "it did not answer --version within {} s",
            within.as_secs_f32()
        ));
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .rsplit(' ')
        .next()
        .filter(|version| !version.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "it said no version".to_string())
}

/// What a sibling is, against the pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// No file there.
    Missing,
    /// A file that would not read or run: why.
    Unreadable(String),
    /// It runs and says another version.
    Version { found: String },
    /// It says the pinned version, and its bytes are not the pinned file's.
    Altered { found: String, expected: String },
    /// The pinned version, and (where a checksum is pinned) the pinned bytes.
    Sound,
}

/// What the file at `sibling` is, against `version` and, where one is
/// pinned, the `sha256` of the file it must be.
pub fn inspect(fs: &dyn Fs, sibling: &Path, version: &str, sha256: Option<&str>) -> Found {
    let bytes = match fs.read(sibling) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Found::Missing,
        Err(e) => return Found::Unreadable(e.to_string()),
    };
    let found = match version_of(sibling) {
        Ok(found) => found,
        Err(why) => return Found::Unreadable(why),
    };
    if found != version {
        return Found::Version { found };
    }
    let actual = hex::encode(Sha256::digest(&bytes));
    match sha256 {
        Some(expected) if expected != actual => Found::Altered {
            found: actual,
            expected: expected.to_string(),
        },
        _ => Found::Sound,
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
