//! The opencode version ctxloom is written against, and the check of the
//! binary it launches against it. A mismatch or an unreadable version is a
//! notice, never a refusal.

use std::process::{Command, Stdio};
use std::sync::Arc;

use surface_ports::Json;

use crate::advice::OpencodeNotice;
use crate::home::PRESEED_LOCK;

/// Says the version of the opencode binary, or why it cannot.
/// Given the configured command (empty: opencode's default).
pub type VersionSource = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// The version ctxloom's opencode plugins are written against: the one the
/// preseeded lock names for the plugin package, the single place it is
/// written.
pub fn pinned_version() -> String {
    Json::parse(PRESEED_LOCK)
        .ok()
        .as_ref()
        .and_then(|lock| {
            lock.get("packages")?
                .get("")?
                .get("dependencies")?
                .get("@opencode-ai/plugin")
        })
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

/// What `<program> --version` says, as the version.
pub fn probe_version(program: &str) -> Result<String, String> {
    let out = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .last()
        .map(str::to_string)
        .ok_or_else(|| format!("{program} said no version"))
}

/// The notice for the `found` version against the pinned one: none when
/// they are the same.
pub fn version_notice(found: Result<String, String>) -> Option<OpencodeNotice> {
    let pinned = pinned_version();
    match found {
        Ok(found) if found == pinned => None,
        Ok(found) => Some(OpencodeNotice::VersionMismatch { pinned, found }),
        Err(why) => Some(OpencodeNotice::VersionUnreadable { pinned, why }),
    }
}

#[cfg(test)]
#[path = "version.test.rs"]
mod tests;
