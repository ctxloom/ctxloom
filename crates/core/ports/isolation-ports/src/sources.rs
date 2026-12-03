//! The root classes of a mount source: the places no project, layer or user map
//! may expose to a container, whatever its access. Pure over canonical path
//! strings (symlinks already resolved by the caller), so every host flavour
//! runs in the default lane.
//!
//! A source is refused when it is the filesystem root, a system root or under
//! one, a strict ancestor of the user's home, or contains the engine's API
//! socket from outside the user's home. A socket under the user's home is
//! not refused: it is returned to be covered by an empty read-only file.
//! Covering the user's home or the ctxloom home is not refused here: the
//! ctxloom home is masked by the mask step.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// Places where even a read-only view is root on the host. `/etc`, `/root` and
/// `/tmp` are NOT here, by design: a project may legitimately live there.
pub const SYSTEM_ROOTS: &[&str] = &[
    "/proc",
    "/sys",
    "/dev",
    "/boot",
    "/run",
    "/var/run",
    "/var/lib/docker",
    "/var/lib/containers",
    "/var/lib/containerd",
    "/var/lib/kubelet",
    "/var/snap",
];

/// The path syntax a host's paths are written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Unix,
    /// Drive letters, either slash, case-insensitive.
    Windows,
}

/// What the source check is given besides the source.
#[derive(Clone, Copy, Debug)]
pub struct SourceRules<'a> {
    pub platform: Platform,
    /// The user's home, canonical.
    pub home: &'a str,
    /// The API socket path(s) the probed engine CLI reports for its own engine.
    pub engine_sockets: &'a [String],
}

/// Why a mount source is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceRefusal {
    /// The source is `/`, a drive root, a system root or under one, or a
    /// strict ancestor of the user's home.
    ExposesRoot { source: String },
    /// The source contains the engine's API socket from outside the home.
    ExposesEngineSocket { source: String, socket: String },
}

/// A path's drive (Windows) and its components, case-folded on Windows.
struct Parts {
    drive: Option<String>,
    comps: Vec<String>,
}

impl Parts {
    fn of(path: &str, platform: Platform) -> Parts {
        match platform {
            Platform::Unix => Parts {
                drive: None,
                comps: components(path),
            },
            Platform::Windows => {
                let flat = path.replace('\\', "/").to_lowercase();
                let (drive, rest) = match flat.split_once(':') {
                    Some((d, r)) if d.len() == 1 => (Some(d.to_string()), r.to_string()),
                    _ => (None, flat),
                };
                Parts {
                    drive,
                    comps: components(&rest),
                }
            }
        }
    }

    /// Whether `self` equals `other` or lies above it.
    fn contains(&self, other: &Parts) -> bool {
        self.drive == other.drive
            && other.comps.len() >= self.comps.len()
            && other.comps[..self.comps.len()] == self.comps[..]
    }

    fn strictly_contains(&self, other: &Parts) -> bool {
        self.contains(other) && self.comps.len() < other.comps.len()
    }
}

fn components(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .map(str::to_string)
        .collect()
}

/// Judge one canonical host source. `Ok` carries the engine sockets under the
/// user's home that the source contains, each to be covered; `Err` is a root
/// class, which nothing lifts.
pub fn check_source(source: &str, rules: &SourceRules) -> Result<Vec<String>, SourceRefusal> {
    let src = Parts::of(source, rules.platform);
    let home = Parts::of(rules.home, rules.platform);
    let exposes_root = || SourceRefusal::ExposesRoot {
        source: source.to_string(),
    };
    if src.comps.is_empty() || src.strictly_contains(&home) {
        return Err(exposes_root());
    }
    if rules.platform == Platform::Unix
        && SYSTEM_ROOTS
            .iter()
            .any(|root| Parts::of(root, Platform::Unix).contains(&src))
    {
        return Err(exposes_root());
    }
    let mut covers = Vec::new();
    for socket in rules.engine_sockets {
        let sock = Parts::of(socket, rules.platform);
        if !src.contains(&sock) {
            continue;
        }
        if home.contains(&sock) {
            covers.push(socket.clone());
        } else {
            return Err(SourceRefusal::ExposesEngineSocket {
                source: source.to_string(),
                socket: socket.clone(),
            });
        }
    }
    Ok(covers)
}

impl fmt::Display for SourceRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for SourceRefusal {}

impl Diagnostic for SourceRefusal {
    fn code(&self) -> &str {
        match self {
            SourceRefusal::ExposesRoot { .. } => code!("mount-exposes-root"),
            SourceRefusal::ExposesEngineSocket { .. } => code!("mount-exposes-engine-socket"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            SourceRefusal::ExposesRoot { source } => vec![("source", source.as_str().into())],
            SourceRefusal::ExposesEngineSocket { source, socket } => vec![
                ("source", source.as_str().into()),
                ("socket", socket.as_str().into()),
            ],
        }
    }
}

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(SourceRefusal::ExposesRoot {
            source: "/".to_string(),
        }),
        Box::new(SourceRefusal::ExposesEngineSocket {
            source: "/srv".to_string(),
            socket: "/srv/engine.sock".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "sources.test.rs"]
mod tests;
