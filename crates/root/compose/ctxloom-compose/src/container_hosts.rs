//! The container engine of a child's start, probed on this machine: the
//! first runtime installed and answering, and the agent image its engine
//! runs. Nothing is cached, so an engine that went away is a refusal of the
//! next start, never a start on the host.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Arc;

use container_runtime::{HostRuntimes, Ids, Unavailable, ENGINE_ENV};
use file_system::Fs;
use isolation_ports::Images;
use process_env::EnvSnapshot;

use crate::container_launcher::{errmsg, ContainerHost, ContainerHosts};
use crate::containers::{host_images, ImageSettings};

/// Where the kernel says whether SELinux enforces.
const SELINUX_ENFORCE: &str = "/sys/fs/selinux/enforce";

/// What a project says about its agent image, as the daemon reads it for
/// the project a child works in. It resolves exactly as `container build`
/// does ([`crate::containers::image_settings`]); the error is why it cannot.
pub trait ProjectImages: Send + Sync {
    fn settings(&self, project: &std::path::Path) -> Result<ImageSettings, String>;
}

/// The probing source of [`ContainerHost`]s.
pub struct ProbedHosts {
    fs: Arc<dyn Fs>,
    env: Arc<EnvSnapshot>,
    projects: Arc<dyn ProjectImages>,
}

impl ProbedHosts {
    pub fn over(
        fs: Arc<dyn Fs>,
        env: Arc<EnvSnapshot>,
        projects: Arc<dyn ProjectImages>,
    ) -> ProbedHosts {
        ProbedHosts { fs, env, projects }
    }

    fn enforcing(&self) -> bool {
        self.fs
            .read_to_string(std::path::Path::new(SELINUX_ENFORCE))
            .is_ok_and(|text| text.trim() == "1")
    }
}

/// This process's user or group id, as `id` prints it.
fn id_of(flag: &str) -> Option<u32> {
    let out = Command::new("id").arg(flag).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

impl ContainerHosts for ProbedHosts {
    fn host_for(&self, engine: &str, project: &str) -> Result<ContainerHost, String> {
        let runtimes = HostRuntimes::from_env(Arc::clone(&self.fs), Arc::clone(&self.env));
        let found = runtimes.rootless_engine().map_err(|why| {
            match why {
                Unavailable::NoneInstalled => errmsg::NO_ENGINE,
                Unavailable::NoneAnswers => errmsg::ENGINE_UNREACHABLE,
                Unavailable::NotRootless => errmsg::NOT_ROOTLESS,
            }
            .to_string()
        })?;
        let settings = self.projects.settings(std::path::Path::new(project))?;
        let choice = host_images(&self.fs, &self.env)
            .choose(
                engine,
                settings.base.as_deref(),
                settings.devcontainer.as_ref(),
            )
            .map_err(|_| errmsg::NO_IMAGE.to_string())?;
        let images = host_images(&self.fs, &self.env);
        if !images.present(&found.runtime, &choice) {
            return Err(errmsg::NO_IMAGE.to_string());
        }
        let env: BTreeMap<String, String> = ENGINE_ENV
            .iter()
            .filter_map(|name| {
                self.env
                    .utf8(name)
                    .map(|value| ((*name).to_string(), value.to_string()))
            })
            .collect();
        Ok(ContainerHost {
            cli: found.cli,
            ownership: found.ownership,
            user: Ids {
                uid: id_of("-u").ok_or_else(|| errmsg::NO_ENGINE.to_string())?,
                gid: id_of("-g").ok_or_else(|| errmsg::NO_ENGINE.to_string())?,
            },
            selinux_enforcing: self.enforcing(),
            program: found.program.display().to_string(),
            env,
            image: choice.image,
        })
    }
}

/// What removes the containers a lost run left under ctxloom home `home`:
/// the ones labelled with it and the run, on the engine this machine has.
pub fn container_releases(
    home: &std::path::Path,
    fs: &Arc<dyn Fs>,
    env: &Arc<EnvSnapshot>,
) -> Arc<dyn isolation_ports::ContainerReleases> {
    Arc::new(container_runtime::HostContainerReleases::new(
        HostRuntimes::from_env(Arc::clone(fs), Arc::clone(env)),
        &home.display().to_string(),
    ))
}

#[cfg(test)]
#[path = "container_hosts.test.rs"]
mod tests;
