//! The agent's spec: a mount plan rendered into the closed spec value.
//!
//! The plan's mounts become `Mount::Planned` in the plan's own order. Its
//! masks are rendered by the engine's own mechanism: podman takes one
//! `mask=` list of container paths, docker has no custom mask, so a masked
//! file is the cover file bound read-only over it and a masked directory a
//! read-only tmpfs. A mask is not a mount the planner placed: it comes last.

use std::fmt;
use std::path::PathBuf;

use coded_diagnostic::{code, Arg, Diagnostic};
use isolation_ports::{MaskShape, MountPlan};

use super::{Cli, ContainerSpec, Ids, Mount, Network, Ownership, SpecKind, LITERAL_ENV};

/// What an agent's container is made from: the launch's own data and the plan.
#[derive(Clone, Debug)]
pub struct AgentSpec {
    pub cli: Cli,
    pub ownership: Ownership,
    pub user: Ids,
    pub selinux_enforcing: bool,
    pub name: String,
    pub run: String,
    pub session: String,
    /// The ctxloom home, labelled on the container so a sweep finds it.
    pub home: String,
    pub image: String,
    pub workdir: String,
    pub program: String,
    pub args: Vec<String>,
    /// Environment variable NAMES; a value never enters the argv.
    pub env: Vec<String>,
    /// Path variables given as `NAME=value`, each NAME one of
    /// [`LITERAL_ENV`]: a path is no secret. Any other name is refused.
    pub literal_env: Vec<(String, String)>,
    pub plan: MountPlan,
    /// The empty read-only file the daemon owns, bound over a masked file on
    /// docker.
    pub cover: Option<PathBuf>,
    pub interactive: bool,
    pub tty: bool,
    /// The host loopback ports the container may reach; none by default.
    pub network: Network,
    /// The ports the daemon listens on, which `validate` refuses to forward.
    pub daemon_ports: Vec<u16>,
}

/// Why a plan cannot be rendered for an engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecRefusal {
    /// A mask path holding `:` cannot be written in podman's `mask=` list.
    MaskPathUnrenderable { path: String },
    /// docker masks a file with the cover file, and none was given.
    MaskCoverMissing { path: String },
    /// A literal environment entry names a variable that is no path variable.
    /// Only the name is told: the value may be a secret.
    LiteralEnvNotAllowed { name: String },
    /// Host ports are forwarded by pasta, which only rootless podman has.
    HostPortsNeedRootlessPodman,
}

impl ContainerSpec {
    /// The spec of an agent's container.
    pub fn agent(agent: AgentSpec) -> Result<ContainerSpec, SpecRefusal> {
        if let Some((name, _)) = agent
            .literal_env
            .iter()
            .find(|(name, _)| !LITERAL_ENV.contains(&name.as_str()))
        {
            return Err(SpecRefusal::LiteralEnvNotAllowed { name: name.clone() });
        }
        if agent.network.forwards() && agent.network.argument(agent.cli, agent.ownership).is_none()
        {
            return Err(SpecRefusal::HostPortsNeedRootlessPodman);
        }
        let mut mounts: Vec<Mount> = agent
            .plan
            .mounts
            .iter()
            .cloned()
            .map(Mount::Planned)
            .collect();
        for mask in &agent.plan.masks {
            match (agent.cli, mask.shape) {
                (Cli::Podman, _) if mask.dst.contains(':') => {
                    return Err(SpecRefusal::MaskPathUnrenderable {
                        path: mask.dst.clone(),
                    })
                }
                (Cli::Docker, MaskShape::File) => match &agent.cover {
                    Some(cover) => mounts.push(Mount::HomeMask {
                        cover: cover.clone(),
                        dst: mask.dst.clone(),
                    }),
                    None => {
                        return Err(SpecRefusal::MaskCoverMissing {
                            path: mask.dst.clone(),
                        })
                    }
                },
                _ => {}
            }
        }
        // docker renders a masked file as a mount, a directory as a tmpfs;
        // podman keeps every mask in its one list.
        let masks = agent
            .plan
            .masks
            .iter()
            .filter(|m| agent.cli == Cli::Podman || m.shape == MaskShape::Dir)
            .cloned()
            .collect();
        Ok(ContainerSpec {
            kind: SpecKind::Agent,
            cli: agent.cli,
            ownership: agent.ownership,
            user: agent.user,
            keep_id: agent.cli == Cli::Podman && agent.ownership == Ownership::Rootless,
            label_disable: agent.selinux_enforcing,
            name: agent.name,
            labels: vec![
                ("ctxloom.run", agent.run),
                ("ctxloom.session", agent.session),
                ("ctxloom.home", agent.home),
            ],
            mounts,
            masks,
            network: agent.network,
            daemon_ports: agent.daemon_ports,
            env: agent.env,
            literal_env: agent.literal_env,
            interactive: agent.interactive,
            tty: agent.tty,
            workdir: agent.workdir,
            image: agent.image,
            program: agent.program,
            args: agent.args,
        })
    }
}

impl fmt::Display for SpecRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for SpecRefusal {}

impl Diagnostic for SpecRefusal {
    fn code(&self) -> &str {
        match self {
            SpecRefusal::MaskPathUnrenderable { .. } => code!("mask-path-unrenderable"),
            SpecRefusal::MaskCoverMissing { .. } => code!("mask-cover-missing"),
            SpecRefusal::LiteralEnvNotAllowed { .. } => code!("literal-env-not-allowed"),
            SpecRefusal::HostPortsNeedRootlessPodman => code!("host-ports-need-rootless-podman"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            SpecRefusal::MaskPathUnrenderable { path } | SpecRefusal::MaskCoverMissing { path } => {
                vec![("path", path.as_str().into())]
            }
            SpecRefusal::LiteralEnvNotAllowed { name } => vec![("name", name.as_str().into())],
            SpecRefusal::HostPortsNeedRootlessPodman => Vec::new(),
        }
    }
}

/// One value of every refusal, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(SpecRefusal::MaskPathUnrenderable {
            path: "/a:b".to_string(),
        }),
        Box::new(SpecRefusal::MaskCoverMissing {
            path: "/h/.ctxloom/ctxloom.db".to_string(),
        }),
        Box::new(SpecRefusal::LiteralEnvNotAllowed {
            name: "OPENAI_API_KEY".to_string(),
        }),
        Box::new(SpecRefusal::HostPortsNeedRootlessPodman),
    ]
}

#[cfg(test)]
#[path = "agent.test.rs"]
mod tests;
