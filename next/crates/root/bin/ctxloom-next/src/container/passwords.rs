//! A password in the project's version control settings (ISO-PROJECT-005). The agent in a container reads the project's `.git/config` (it
//! needs it, so it is not hidden), and whatever that file includes from inside the project; a password that stands there, in the address
//! of a remote or in a header that logs in, is readable by it. Each start says so, naming the remote and never the value.

use std::path::{Path, PathBuf};

use git_cli::{Invocation, Runner};

use crate::tell::visible;

/// One warning for each setting that holds a password, or may hold a token, in the settings that the agent can read: the project's own
/// file of settings (in the common directory of its repository, whether the project is a linked worktree or not) and the files that it
/// includes that lie inside the project. The settings of the person's own home are not the box's.
pub(crate) fn warnings(git: &Runner, project: &Path) -> Vec<String> {
    let Ok(common) = git.run(&Invocation::new(
        Some(project),
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )) else {
        return Vec::new();
    };
    let common = PathBuf::from(String::from_utf8_lossy(&common.stdout).trim());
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
        if !(file.starts_with(project) || file.starts_with(&common)) {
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

/// How a remote is named in a warning: by its name, unless the name is itself an address (then a login may stand in it, and it is not shown).
fn remote_shown(name: &str) -> String {
    if name.contains("://") || name.contains('@') {
        "a remote whose name is an address (not shown)".to_owned()
    } else {
        format!("the remote \"{}\"", visible(name, 100))
    }
}

/// Header names whose value is a login or a token, by the name.
const SECRET_HEADERS: [&str; 7] = [
    "authorization",
    "token",
    "cookie",
    "key",
    "secret",
    "password",
    "auth",
];

/// What one setting says of itself: a warning that names the remote or the setting, or nothing. The value is read and never said.
fn judged(key: &str, value: &str) -> Option<String> {
    let lower = key.to_ascii_lowercase();
    let warn = |what: String, may: bool| {
        Some(format!(
            "warning: the project's version control settings hold {} {what}; the agent in the container can read it",
            if may { "what may be a token in" } else { "a password in" }
        ))
    };
    if let Some(rest) = lower.strip_prefix("remote.") {
        for end in [".url", ".pushurl"] {
            if rest.ends_with(end) {
                let name = key.get("remote.".len()..key.len() - end.len())?;
                return match in_address(value) {
                    Login::Password => {
                        warn(format!("the address of {}", remote_shown(name)), false)
                    }
                    Login::Name => warn(format!("the address of {}", remote_shown(name)), true),
                    Login::None => None,
                };
            }
        }
    }
    for (end, word) in [
        (".insteadof", "insteadOf"),
        (".pushinsteadof", "pushInsteadOf"),
    ] {
        if lower.starts_with("url.") && lower.ends_with(end) {
            let base = key.get("url.".len()..key.len() - end.len())?;
            let worst = [in_address(base), in_address(value)]
                .into_iter()
                .fold(Login::None, Login::worse);
            return match worst {
                Login::Password => warn(format!("an address rewrite ({word})"), false),
                Login::Name => warn(format!("an address rewrite ({word})"), true),
                Login::None => None,
            };
        }
    }
    if lower == "http.proxy" || (lower.starts_with("http.") && lower.ends_with(".proxy")) {
        return match in_address(value) {
            Login::Password => warn("a proxy address (http.proxy)".to_owned(), false),
            Login::Name => warn("a proxy address (http.proxy)".to_owned(), true),
            Login::None => None,
        };
    }
    if lower == "credential.helper"
        || (lower.starts_with("credential.") && lower.ends_with(".helper"))
    {
        let inline =
            value.trim_start().starts_with('!') || value.to_ascii_lowercase().contains("password");
        return inline
            .then(|| {
                warn(
                    "an inline credential helper (credential.helper)".to_owned(),
                    false,
                )
            })
            .flatten();
    }
    if lower.starts_with("http.") && lower.ends_with("extraheader") {
        let name = value.split(':').next().unwrap_or_default().trim();
        let low = name.to_ascii_lowercase();
        if SECRET_HEADERS.iter().any(|w| low.contains(w)) {
            return warn(
                format!(
                    "a header that logs in or carries a token ({})",
                    visible(name, 60)
                ),
                false,
            );
        }
    }
    None
}

/// What an address holds of a login.
#[derive(Clone, Copy)]
enum Login {
    Password,
    Name,
    None,
}

impl Login {
    /// The one of the two that is more of a login.
    fn worse(self, other: Login) -> Login {
        match (self, other) {
            (Login::Password, _) | (_, Login::Password) => Login::Password,
            (Login::Name, _) | (_, Login::Name) => Login::Name,
            _ => Login::None,
        }
    }
}

/// The login in an address of the form `scheme://user:password@host/path`. The user's part runs to the last `@` (a password may hold a
/// slash); an address of the other form (`user@host:path`) has a name only, which is not a login that a program can use without a key.
fn in_address(address: &str) -> Login {
    let Some((_, rest)) = address.split_once("://") else {
        return Login::None;
    };
    let Some((userinfo, _)) = rest.rsplit_once('@') else {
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
