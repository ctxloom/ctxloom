//! The launcher of a child that runs in a container: the one place a
//! child's `Launch` becomes a container. It plans the run's mounts
//! (`MountSelection::prepare`), builds the closed spec (`ContainerSpec::agent`),
//! judges it (`ContainerSpec::validate`), creates the container through the
//! host launcher and starts it on the pipes its engine converses over. No flag
//! is written here: the rendered argv is the spec's, and a spec that does not
//! validate starts nothing.
//!
//! The environment's VALUES never enter an argv: the container takes each by
//! name from the engine process's own environment, except a variable whose
//! whole value is a secret file (`${file:PATH}`): that file is bound read-only
//! at `/run/secrets/<NAME>` and the container reads it, so the value is in
//! neither the argv nor the engine CLI's environment.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use container_runtime::{
    AgentSpec, Cli, ContainerSpec, Flavour, Ids, Network, Ownership, LITERAL_ENV,
};
use file_system::Fs;
use isolation_ports::{ProjectMaps, RunShape};
use run_ports::{
    Launch, LaunchFailure, LaunchKind, Limits, PipedProcess, ProcessControl, ProcessError,
    RunnerLauncher, Running, TurnCommand, Waited,
};

use crate::container_guest;
use crate::error::LibError;
use crate::mount_selection::MountSelection;

/// How long the container's creation may take.
const CREATE_DEADLINE: Duration = Duration::from_secs(60);

/// A child's launch that cannot become a container.
pub mod errmsg {
    pub const NOT_A_CHILD: &str = "a container hosts a child alone";
    pub const NO_PROJECT: &str = "a contained child has no directory to work in";
    /// The home a contained child's engine runs in is ctxloom's own, under
    /// the ctxloom home; any other directory is never mounted for it.
    pub const SESSION_HOME_OUTSIDE_HOME: &str =
        "a contained child's home is not under the ctxloom home";
    pub const CREATE_FAILED: &str = "the container engine could not create the container";
    /// No container engine is installed: a contained child is never started
    /// on the host in its place.
    pub const NO_ENGINE: &str = "no container engine is installed";
    /// An engine is installed and none answers.
    pub const ENGINE_UNREACHABLE: &str = "the container engine does not answer";
    /// The engine has no image for the child's engine; the daemon never
    /// builds one at a start.
    pub const NO_IMAGE: &str = "the child's engine has no agent image on this machine";
    /// Rootful engines are not supported yet; rootless is never swapped for
    /// rootful.
    pub const NOT_ROOTLESS: &str = "only a rootless container engine is supported";
    /// A by-name variable of the child's environment is one of the engine
    /// CLI's own: the child would get the engine's value. Path variables
    /// (`HOME`, `XDG_*`) never collide: they are rendered as literals; the
    /// host's `PATH` is not given to the container at all.
    pub const ENV_COLLIDES: &str =
        "the child's environment names a variable of the container engine's own";
}

/// The container engine the daemon found, and who runs it.
#[derive(Clone, Debug)]
pub struct ContainerHost {
    pub cli: Cli,
    pub ownership: Ownership,
    pub user: Ids,
    pub selinux_enforcing: bool,
    /// The engine's program, as the daemon probed it (absolute).
    pub program: String,
    /// The engine's own environment (`XDG_RUNTIME_DIR`, `DOCKER_HOST`...), as
    /// the probe recorded it.
    pub env: std::collections::BTreeMap<String, String>,
    /// A local image; never pulled.
    pub image: String,
}

/// Where the container engine of a child's start comes from: probed when the
/// child starts, so an engine that went away is a refusal of that start.
pub trait ContainerHosts: Send + Sync {
    /// The engine that runs a child of `engine` working in `project`, with
    /// the image it runs (the project's own, as `container build` builds
    /// it), or the [`errmsg`] constant that says why there is none.
    fn host_for(&self, engine: &str, project: &str) -> Result<ContainerHost, String>;
}

/// An engine found once and fixed.
impl ContainerHosts for ContainerHost {
    fn host_for(&self, _engine: &str, _project: &str) -> Result<ContainerHost, String> {
        Ok(self.clone())
    }
}

/// Starts children in containers.
pub struct ContainerLauncher {
    inner: Arc<dyn RunnerLauncher>,
    selection: MountSelection,
    hosts: Box<dyn ContainerHosts>,
    home: String,
    /// The ports the daemon listens on: a child is never given a forward to
    /// one of them.
    daemon_ports: Vec<u16>,
    /// The static ctxloom every child is given, and the file system it is
    /// judged on at each launch.
    guest: Option<(Arc<dyn Fs>, PathBuf)>,
}

impl ContainerLauncher {
    /// A launcher that runs the engine CLI through `inner` and plans mounts
    /// with `selection`, under the ctxloom home `home`.
    pub fn new(
        inner: Arc<dyn RunnerLauncher>,
        selection: MountSelection,
        hosts: impl ContainerHosts + 'static,
        home: &Path,
    ) -> ContainerLauncher {
        ContainerLauncher {
            inner,
            selection,
            hosts: Box::new(hosts),
            home: home.display().to_string(),
            daemon_ports: Vec::new(),
            guest: None,
        }
    }

    /// Gives every child the static ctxloom at `path`, read-only at
    /// `/usr/local/bin/ctxloom`, and refuses at the launch a child whose
    /// guest binary is not a static executable or whose endpoint for the
    /// daemon is the host's loopback (see [`Self::preflight`]).
    #[must_use]
    pub fn with_guest(mut self, fs: Arc<dyn Fs>, path: &Path) -> ContainerLauncher {
        self.selection = self.selection.with_guest(path);
        self.guest = Some((fs, path.to_path_buf()));
        self
    }

    /// What the child needs of ctxloom, judged before anything is created: a
    /// ctxloom it can run, and a daemon it can reach. A child that lacks
    /// either would only find out when its engine cannot start the MCP
    /// server, mid-turn.
    fn preflight(&self, launch: &Launch) -> Result<(), LaunchFailure> {
        if let Some((fs, path)) = &self.guest {
            container_guest::check(&**fs, path).map_err(|e| refused(e.to_string()))?;
        }
        let endpoint = launch.env.get(run_ports::ENDPOINT_VARIABLE);
        // The daemon's own ports are never forwarded into a container, and
        // host networking is never produced, so a loopback endpoint is
        // unreachable whatever the child's `host_ports` say.
        match endpoint {
            Some(endpoint) if container_guest::daemon_unreachable_from(endpoint) => Err(refused(
                LibError::ContainerDaemonUnreachable {
                    endpoint: endpoint.clone(),
                }
                .to_string(),
            )),
            _ => Ok(()),
        }
    }

    /// The ports the daemon listens on, which `validate` refuses to forward.
    #[must_use]
    pub fn with_daemon_ports(mut self, ports: Vec<u16>) -> ContainerLauncher {
        self.daemon_ports = ports;
        self
    }

    /// The name of the container of `launch`'s run.
    fn name_of(launch: &Launch) -> String {
        format!("ctxloom-{}-{}", launch.at.harp, launch.at.run)
    }

    fn spec_of(
        &self,
        host: &ContainerHost,
        launch: &Launch,
        project: &str,
        name: &str,
    ) -> Result<ContainerSpec, LaunchFailure> {
        let session_home = self.session_home_of(launch)?;
        let (program, args) = started_as(launch);
        let planned = self
            .selection
            .prepare(
                RunShape::Project { project },
                ProjectMaps::of(Vec::new()),
                session_home,
                &launch.secret_files,
            )
            .map_err(|e| refused(e.to_string()))?;
        let spec = ContainerSpec::agent(AgentSpec {
            cli: host.cli,
            ownership: host.ownership,
            user: host.user,
            selinux_enforcing: host.selinux_enforcing,
            name: name.to_string(),
            run: launch.at.run.clone(),
            session: launch.at.session.clone(),
            home: self.home.clone(),
            image: host.image.clone(),
            workdir: project.to_string(),
            program,
            args,
            env: by_name(launch).map(|(name, _)| name.clone()).collect(),
            literal_env: literal(launch, session_home),

            plan: planned.plan.clone(),
            cover: None,
            interactive: true,
            tty: false,
            network: Network::host_ports(launch.host_ports.clone()),
            daemon_ports: self.daemon_ports.clone(),
        })
        .map_err(|e| refused(format!("{e:?}")))?;
        spec.validate(&planned.chosen, &planned.protected)
            .map_err(|violation| refused(violation.to_string()))?;
        Ok(spec)
    }

    /// The home ctxloom prepared for the child's engine, which its `HOME` and
    /// `XDG_*` name: a directory under the ctxloom home, mounted alone. None
    /// when the launch has no home of its own; a home elsewhere is refused.
    fn session_home_of<'a>(&self, launch: &'a Launch) -> Result<Option<&'a Path>, LaunchFailure> {
        if launch.session_home.is_empty() {
            return Ok(None);
        }
        let home = Path::new(&launch.session_home);
        match home.starts_with(&self.home) && home != Path::new(&self.home) {
            true => Ok(Some(home)),
            false => Err(refused(errmsg::SESSION_HOME_OUTSIDE_HOME.to_string())),
        }
    }

    /// The engine CLI's command: its own environment, and the child's
    /// values under their names for `-e NAME` to read.
    fn engine(
        host: &ContainerHost,
        args: Vec<String>,
        values: &Launch,
    ) -> Result<TurnCommand, LaunchFailure> {
        if by_name(values).any(|(name, _)| host.env.contains_key(name)) {
            return Err(refused(errmsg::ENV_COLLIDES.to_string()));
        }
        let mut env = host.env.clone();
        env.extend(by_name(values).map(|(name, value)| (name.clone(), value.clone())));
        Ok(TurnCommand {
            program: host.program.clone(),
            args,
            env,
            stdin: Vec::new(),
            cwd: None,
        })
    }
}

/// What a variable whose whole value is a secret file is read from inside the
/// container: `/run/secrets/<NAME>`, where the secret-files layer binds it.
const SECRETS_SCRIPT: &str = "while [ \"$1\" != -- ]; do v=$(cat \"/run/secrets/$1\") || exit 1; export \"$1=$v\"; shift; done; shift; exec \"$@\"";

/// The program and arguments the container starts. With no secret file, the
/// engine's own, found on the image's `PATH` ([`in_image`]). With some, a
/// shell that reads each into its variable from its mount and then execs the
/// engine: the value is in the engine's environment inside the container and
/// in no argument, no environment of the engine CLI, no image layer. The
/// shell is the image's own (`sh`, which a Debian-family base has).
fn started_as(launch: &Launch) -> (String, Vec<String>) {
    let program = in_image(&launch.program);
    if launch.secret_files.is_empty() {
        return (program, launch.args.clone());
    }
    let mut args: Vec<String> = ["-c", SECRETS_SCRIPT, "ctxloom-secrets"]
        .map(String::from)
        .into();
    args.extend(launch.secret_files.iter().map(|f| f.variable.clone()));
    args.push("--".to_string());
    args.push(program);
    args.extend(launch.args.iter().cloned());
    ("sh".to_string(), args)
}

/// The child's path variables: each reaches the container as a literal, and
/// the engine CLI never sees them, since its own `HOME` and `XDG_*` find its
/// image storage. The container's `HOME` is its own (owner ruling
/// 2026-12-08): the session home, mounted where the host has it, whatever the
/// engine set (a host engine's is the user's, which the container lacks).
fn literal(launch: &Launch, session_home: Option<&Path>) -> Vec<(String, String)> {
    let mut literals: Vec<(String, String)> = launch
        .env
        .iter()
        .filter(|(name, _)| LITERAL_ENV.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    if let Some(home) = session_home {
        literals.retain(|(name, _)| name != "HOME");
        literals.push(("HOME".to_string(), home.display().to_string()));
    }
    literals
}

/// The child's variables that name places on the HOST and mean nothing in the
/// image: the image has its own `PATH`, which the program is found on
/// ([`in_image`]), and the engine CLI keeps the one it was probed with. They
/// reach neither the container nor the collision check.
const HOST_ONLY_ENV: [&str; 1] = ["PATH"];

/// The rest of the child's environment, which travels by name in the engine
/// CLI's environment and never in an argument: all but the variables a
/// secret file feeds, which the container reads from their mounts.
fn by_name(launch: &Launch) -> impl Iterator<Item = (&String, &String)> {
    launch.env.iter().filter(|(name, _)| {
        !LITERAL_ENV.contains(&name.as_str())
            && !HOST_ONLY_ENV.contains(&name.as_str())
            && !launch.secret_files.iter().any(|f| f.variable == **name)
    })
}

/// The program as the image names it: its file name, found on the image's
/// own `PATH`.
fn in_image(program: &str) -> String {
    Path::new(program)
        .file_name()
        .map_or_else(|| program.to_string(), |n| n.to_string_lossy().into_owned())
}

fn refused(detail: String) -> LaunchFailure {
    LaunchFailure {
        deterministic: true,
        detail,
    }
}

impl RunnerLauncher for ContainerLauncher {
    fn launch(
        &self,
        command: &TurnCommand,
        limits: &Limits,
    ) -> Result<Box<dyn Running>, LaunchFailure> {
        self.inner.launch(command, limits)
    }

    fn launch_terminal(&self, command: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        self.inner.launch_terminal(command)
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        self.inner.launch_piped(command)
    }

    fn start_child(&self, launch: &Launch) -> Result<PipedProcess, LaunchFailure> {
        if launch.kind != LaunchKind::Child {
            return Err(refused(errmsg::NOT_A_CHILD.to_string()));
        }
        let project = launch
            .cwd
            .as_deref()
            .ok_or_else(|| refused(errmsg::NO_PROJECT.to_string()))?;
        let host = self
            .hosts
            .host_for(&launch.engine, project)
            .map_err(refused)?;
        self.preflight(launch)?;
        let name = Self::name_of(launch);
        let spec = self.spec_of(&host, launch, project, &name)?;
        let create = spec.argv(Flavour::Linux).as_slice().to_vec();
        let created = self
            .inner
            .launch(
                &Self::engine(&host, create, launch)?,
                &Limits::new(CREATE_DEADLINE),
            )?
            .finish()?;
        if created.exit.code != Some(0) {
            return Err(LaunchFailure {
                deterministic: false,
                detail: format!(
                    "{}: {}",
                    errmsg::CREATE_FAILED,
                    String::from_utf8_lossy(&created.stderr).trim()
                ),
            });
        }
        let start: Vec<String> = ["start", "--attach", "--interactive", &name]
            .map(String::from)
            .into();
        let started = self.inner.launch_piped(&TurnCommand {
            program: host.program.clone(),
            args: start,
            env: host.env.clone(),
            stdin: Vec::new(),
            cwd: None,
        });
        let removal = Removal {
            inner: Arc::clone(&self.inner),
            command: TurnCommand {
                program: host.program.clone(),
                args: ["rm", "-f", &name].map(String::from).into(),
                env: host.env.clone(),
                stdin: Vec::new(),
                cwd: None,
            },
            done: AtomicBool::new(false),
        };
        match started {
            Ok(piped) => Ok(PipedProcess {
                process: Arc::new(Contained {
                    process: piped.process,
                    removal,
                }),
                ..piped
            }),
            Err(failure) => {
                removal.remove();
                Err(failure)
            }
        }
    }
}

/// The removal of a child's container, once: `rm -f` by name, which is
/// idempotent at the engine. Only the container ctxloom created is removed.
struct Removal {
    inner: Arc<dyn RunnerLauncher>,
    command: TurnCommand,
    done: AtomicBool,
}

impl Removal {
    fn remove(&self) {
        if self.done.swap(true, Ordering::SeqCst) {
            return;
        }
        // A removal that fails leaves the container for the sweep, which
        // finds it by its labels.
        let _ = self
            .inner
            .launch(&self.command, &Limits::new(CREATE_DEADLINE))
            .and_then(Running::finish);
    }
}

/// A child's process that takes its container with it: the container is
/// removed when the child is found ended, and when the handle is let go.
struct Contained {
    process: Arc<dyn ProcessControl>,
    removal: Removal,
}

impl ProcessControl for Contained {
    fn pid(&self) -> u32 {
        self.process.pid()
    }

    fn try_wait(&self) -> Result<Option<Waited>, ProcessError> {
        let waited = self.process.try_wait()?;
        if waited.is_some() {
            self.removal.remove();
        }
        Ok(waited)
    }

    fn wait(&self) -> Result<Waited, ProcessError> {
        let waited = self.process.wait();
        self.removal.remove();
        waited
    }

    fn terminate(&self, grace: Duration) -> Result<(), ProcessError> {
        self.process.terminate(grace)
    }

    fn kill(&self) -> Result<(), ProcessError> {
        self.process.kill()
    }
}

impl Drop for Contained {
    fn drop(&mut self) {
        self.removal.remove();
    }
}

#[cfg(test)]
#[path = "container_launcher.test.rs"]
mod tests;
