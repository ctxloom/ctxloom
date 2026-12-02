//! The check's shared-filesystem probe: a container made from a
//! `ContainerSpec` writes a marker into a directory the host mounted, and the
//! host reads it back. A runtime whose container does not share that
//! directory with the host (a VM route, a user-namespace mismatch) shows as a
//! mismatch here, before an agent's run finds out.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use file_system::Fs;
use isolation_ports::{Chosen, LayerMounts, ProjectMaps, Protected};
use os::Mode;

use crate::exec::{self, EngineCommand};
use crate::runtimes::HostRuntimes;
use crate::spec::{
    CheckProbe, Cli, ContainerSpec, Flavour, Ids, Ownership, ProbeDir, PROBE_MARKER,
};

/// How long the probe's create, start and removal each may take.
const STEP_DEADLINE: Duration = Duration::from_secs(60);

/// What the probe says of itself in the check's report.
pub(crate) const OK: &str = "ok";
const MISMATCH: &str = "mismatch: the container wrote a marker the host cannot read back";
const NO_HOME: &str = "unprobed: no ctxloom home to make the probe directory under";
const NO_RUNTIME: &str = "unprobed: the runtime is not installed";
const NOT_RUN: &str = "unprobed: the runtime did not run the probe container";
const REFUSED: &str = "unprobed: the probe container would not be a numeric non-root user";
const NO_DIR: &str = "unprobed: the probe directory could not be made";

/// What the probe needs of this machine besides the runtime: where it makes
/// its directory, whose ids the container runs as, whether SELinux enforces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeSite {
    pub home: std::path::PathBuf,
    pub user: Ids,
    pub selinux_enforcing: bool,
}

impl ProbeSite {
    /// This Linux machine's site under the ctxloom `home`: the process's
    /// effective ids from `/proc/self/status` and SELinux's mode from
    /// `/sys/fs/selinux/enforce`, read through `fs`. `None` where the ids
    /// cannot be read (not Linux).
    pub fn detect(fs: &dyn Fs, home: std::path::PathBuf) -> Option<ProbeSite> {
        let user = parse_ids(&fs.read_to_string(Path::new("/proc/self/status")).ok()?)?;
        let selinux_enforcing = fs
            .read_to_string(Path::new("/sys/fs/selinux/enforce"))
            .is_ok_and(|mode| mode.trim() == "1");
        Some(ProbeSite {
            home,
            user,
            selinux_enforcing,
        })
    }
}

/// The effective uid and gid of a `/proc/<pid>/status`: the second field of
/// its `Uid:` and `Gid:` lines.
pub(crate) fn parse_ids(status: &str) -> Option<Ids> {
    let effective = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .nth(1)?
            .parse::<u32>()
            .ok()
    };
    Some(Ids {
        uid: effective("Uid:")?,
        gid: effective("Gid:")?,
    })
}

/// A word unique to this probe: lower-case alphanumeric, so `ProbeDir`
/// accepts it.
fn token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{:x}{:x}", std::process::id(), nanos)
}

impl HostRuntimes {
    /// Probe `runtime` with a container of `image`: `ok`, `mismatch: ...` or
    /// `unprobed: ...`.
    pub(crate) fn probe_shared_fs(&self, runtime: &str, image: &str) -> String {
        let Some(site) = self.site.as_ref() else {
            return NO_HOME.to_string();
        };
        let Some(bin) = crate::runtimes::RUNTIMES
            .contains(&runtime)
            .then(|| self.find(runtime))
            .flatten()
        else {
            return NO_RUNTIME.to_string();
        };
        let token = token();
        let Some(dir) = ProbeDir::under(&site.home, &token) else {
            return NO_DIR.to_string();
        };
        if self.fs.create_dir_all(dir.host(), Mode::DIR).is_err() {
            return NO_DIR.to_string();
        }
        let verdict = self.run_probe(&bin, runtime, image, site, &token, &dir);
        let _ = self.fs.remove_dir_all(dir.host());
        verdict
    }

    fn run_probe(
        &self,
        bin: &Path,
        runtime: &str,
        image: &str,
        site: &ProbeSite,
        token: &str,
        dir: &ProbeDir,
    ) -> String {
        // The container sees the host's own path, not the caller's.
        let Ok(real_home) = self.fs.real_path(&site.home) else {
            return NO_DIR.to_string();
        };
        let Some(mounted) = ProbeDir::under(&real_home, token) else {
            return NO_DIR.to_string();
        };
        let name = format!("ctxloom-probe-{token}");
        let (cli, ownership) = if runtime == "podman" {
            let own = if site.user.uid == 0 {
                Ownership::Rootful
            } else {
                Ownership::Rootless
            };
            (Cli::Podman, own)
        } else {
            (Cli::Docker, Ownership::Rootful)
        };
        let spec = ContainerSpec::check_probe(CheckProbe {
            cli,
            ownership,
            user: site.user,
            selinux_enforcing: site.selinux_enforcing,
            home: real_home.display().to_string(),
            name: name.clone(),
            image: image.to_string(),
            probe: mounted,
        });
        let chosen = Chosen {
            maps: ProjectMaps::empty(),
            layers: LayerMounts::empty(),
        };
        if spec.validate(&chosen, &Protected::empty()).is_err() {
            return REFUSED.to_string();
        }
        let argv = spec.argv(Flavour::Linux);
        let step = |command: &EngineCommand| {
            exec::run(bin, command, &self.env, STEP_DEADLINE, self.drain_grace)
                .is_some_and(|ran| ran.success)
        };
        let ran = step(&EngineCommand::Create(&argv)) && step(&EngineCommand::Start(&name));
        step(&EngineCommand::ContainerRemove(&name));
        if !ran {
            return NOT_RUN.to_string();
        }
        let marker = dir.host().join(PROBE_MARKER);
        match self.fs.read_to_string(&marker) {
            Ok(text) if text.trim() == "ok" => OK.to_string(),
            _ => MISMATCH.to_string(),
        }
    }
}

#[cfg(test)]
#[path = "probe.test.rs"]
mod tests;
