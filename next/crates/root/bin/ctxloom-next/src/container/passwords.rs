//! A password in the project's version control settings (ISO-PROJECT-005). The agent in a container reads the project's `.git/config` (it
//! needs it, so it is not hidden), and whatever that file includes from inside the project; a password that stands there, in the address
//! of a remote or in a header that logs in, is readable by it. Each start says so, naming the remote and never the value.

use std::path::Path;

use git_cli::{Invocation, Runner};

use crate::tell::visible;

/// One warning for each setting that holds a password, or may hold a token, in the settings that the agent can read: the project's own
/// file of settings and the files that it includes that lie inside the project. The settings of the person's own home are not the box's.
pub(crate) fn warnings(git: &Runner, project: &Path, common: &Path) -> Vec<String> {
    let Ok(ran) = git.run(&Invocation::new(
        Some(project),
        &[
            "config",
            "--local",
            "--includes",
            "--list",
            "--null",
            "--show-origin",
        ],
    )) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&ran.stdout).into_owned();
    // Each entry is `file:PATH`, a NUL, `key`, a newline, `value` and a NUL.
    let mut parts = text.split('\0');
    let mut found = Vec::new();
    while let (Some(origin), Some(entry)) = (parts.next(), parts.next()) {
        let Some(file) = origin.strip_prefix("file:") else {
            continue;
        };
        // The origin of the project's own file is told relative to where git ran.
        let file = project.join(file);
        if !(file.starts_with(project) || file.starts_with(common)) {
            continue;
        }
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        if let Some(warning) = judged(key, value) {
            if !found.contains(&warning) {
                found.push(warning);
            }
        }
    }
    found
}

/// What one setting says of itself: a warning that names the remote or the setting, or nothing. The value is read and never said.
fn judged(key: &str, value: &str) -> Option<String> {
    let lower = key.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("remote.") {
        let name = key.get("remote.".len()..)?;
        for end in [".url", ".pushurl"] {
            if rest.ends_with(end) {
                let remote = name.get(..name.len() - end.len())?;
                return match in_address(value) {
                    Login::Password => Some(format!(
                        "warning: the project's version control settings hold a password in the address of the remote \"{}\"; the agent in the container can read it",
                        visible(remote, 100)
                    )),
                    Login::Name => Some(format!(
                        "warning: the address of the remote \"{}\" in the project's version control settings names a user, which may be a token; the agent in the container can read it",
                        visible(remote, 100)
                    )),
                    Login::None => None,
                };
            }
        }
    }
    // A header that logs in: `http.extraHeader`, or one for an address (`http.<address>.extraHeader`).
    if lower.starts_with("http.")
        && lower.ends_with(".extraheader")
        && value
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("authorization:")
        || lower == "http.extraheader"
            && value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("authorization:")
    {
        return Some(
            "warning: the project's version control settings hold a header that logs in (http.extraHeader); the agent in the container can read it"
                .to_owned(),
        );
    }
    None
}

/// What an address holds of a login.
enum Login {
    Password,
    Name,
    None,
}

/// The login in an address of the form `scheme://user:password@host/path`. An address of the other form (`user@host:path`) has a name
/// only, which is not a login that a program can use without a key.
fn in_address(address: &str) -> Login {
    let Some((_, rest)) = address.split_once("://") else {
        return Login::None;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let Some((userinfo, _)) = authority.rsplit_once('@') else {
        return Login::None;
    };
    match userinfo.split_once(':') {
        Some((_, password)) if !password.is_empty() => Login::Password,
        _ if userinfo.is_empty() => Login::None,
        _ => Login::Name,
    }
}

#[cfg(test)]
#[path = "passwords.test.rs"]
mod tests;
