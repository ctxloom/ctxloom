//! `container build` and `container check`: the image that an agent's program runs in, and the wall tried from inside a box with and
//! without it. The person's own commands: they need no daemon. Arguments in and the report out; what is decided is `container-app`'s.

mod before;
mod place;
mod project;
mod render;

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Args, Subcommand, ValueEnum};
use container_app::{BuildRequest, Containers, WayPorts, WaySettings};
use container_host::{
    FileOwners, FileProxyImages, FileRecords, FileRunFiles, HostAddresses, HostBeacons,
    HostReleases, HostRuntimes,
};
use container_ports::{Proxies, Runtime};
use file_system::Fs;
use process_env::EnvSnapshot;
use proxy_smokescreen::Smokescreen;
use worker_host::Places;

use crate::error::{boxed, Failure, NextError};
use crate::programs::image_programs;
use project::ProjectHere;

/// The instructions of the image that ctxloom brings: the base that every program is laid on when the project has no dev container.
pub(crate) fn own_base() -> &'static str {
    container_application::BASE
}

/// The runtimes that can be asked for by name.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum RuntimeName {
    Podman,
    Docker,
}

impl From<RuntimeName> for Runtime {
    fn from(name: RuntimeName) -> Runtime {
        match name {
            RuntimeName::Podman => Runtime::Podman,
            RuntimeName::Docker => Runtime::Docker,
        }
    }
}

#[derive(Subcommand)]
pub enum ContainerCommand {
    /// Makes the image that an agent's program runs in: the project's dev container (a Dockerfile, or the name of an image) when you
    /// trust the project, else the image that ctxloom brings, with the program laid on top. What the dev container asks of the runtime
    /// beyond content (mounts, rights, commands) is not taken over, and is said. The program's version is tried in a closed box. What a
    /// start uses is the image's id, which is printed.
    Build(BuildArgs),
    /// Tries the wall: a closed network and a box on it try to reach a service of its own on this machine, by every address, and the
    /// runtime's own; then the same attempts without the wall, where they must succeed, or the check proves nothing.
    Check(CheckArgs),
}

#[derive(Args)]
pub struct BuildArgs {
    /// The program to build the image for (`claude-code`, `opencode`); more than one may be named. Each when none is.
    #[arg(long = "program")]
    programs: Vec<String>,
    /// Build ctxloom's own image, whatever the project's dev container says.
    #[arg(long)]
    ctxloom_image: bool,
    /// The runtime to build for: podman when it can be used, else docker.
    #[arg(long, value_enum)]
    runtime: Option<RuntimeName>,
    /// Build the image of the proxy that the way out of an agent in a container goes through, and nothing else: its released program
    /// is fetched, compared with the checksum that ctxloom has for it (another file is refused), and put into an image with its
    /// licence. It is run only in a closed box of its own.
    #[arg(long)]
    proxy: bool,
}

#[derive(Args)]
pub struct CheckArgs {
    /// The runtime to try: every one that can be used when none is named.
    #[arg(long, value_enum)]
    runtime: Option<RuntimeName>,
}

pub(crate) use before::before_start;
pub(crate) use place::ContainerPlacing;

/// The commands' ports over this machine, for the project in `folder`: the runtimes on the `PATH` of `env`, the files that this data
/// directory keeps for them, the proxy that the person's settings name.
pub(crate) fn containers_of(
    (fs, places, env): (&Arc<dyn Fs>, &Places, &EnvSnapshot),
    folder: std::path::PathBuf,
) -> Result<Containers, Failure> {
    let root = places.root().join("container");
    let own = Arc::new(EnvSnapshot::from_parts(
        env.flavor(),
        env.cwd(),
        env.temp_dir().to_owned(),
        env.vars().map(|(k, v)| (k.to_owned(), v.to_owned())),
    ));
    let settings = worker_config::read_settings(fs.as_ref(), places.root()).map_err(boxed)?;
    let way = WayPorts {
        proxies: Proxies::new(vec![Arc::new(Smokescreen)], "smokescreen"),
        files: Arc::new(FileRunFiles::new(Arc::clone(fs), root.join("way"))),
        releases: Arc::new(HostReleases::new(
            Arc::clone(fs),
            root.join("scratch"),
            std::env::join_paths(own.search_path()).unwrap_or_default(),
        )),
        records: Arc::new(FileRecords::new(Arc::clone(fs), root.join("records"))),
        images: Arc::new(FileProxyImages::new(
            Arc::clone(fs),
            root.join("proxy-images"),
        )),
        image_prefix: "ctxloom-next-proxy".to_owned(),
        base_tag: container_app::OWN_BASE_TAG.to_owned(),
        settings: WaySettings {
            proxy: Some(settings.container_proxy.clone()).filter(|p| !p.is_empty()),
            own_public: settings.container_own_public.clone(),
            own: settings
                .container_proxies
                .get(if settings.container_proxy.is_empty() {
                    "smokescreen"
                } else {
                    settings.container_proxy.as_str()
                })
                .cloned()
                .unwrap_or_default(),
        },
    };
    let containers = Containers {
        runtimes: Arc::new(HostRuntimes::from_env(
            Arc::clone(fs),
            Arc::clone(&own),
            root.join("scratch"),
        )),
        owners: Arc::new(FileOwners::new(Arc::clone(fs), root.join("owners"))),
        project: Arc::new(ProjectHere::new(fs, places, own, folder)),
        addresses: Arc::new(HostAddresses::new(Arc::clone(fs))),
        beacons: Arc::new(HostBeacons),
        way,
    };
    Ok(containers)
}

/// Runs the command in the folder that `env` has.
pub fn run(
    command: ContainerCommand,
    json: bool,
    ports: (&Arc<dyn Fs>, &Places, &EnvSnapshot),
) -> Result<ExitCode, Failure> {
    let folder = ports.2.cwd().map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    let containers = containers_of(ports, folder)?;
    match command {
        ContainerCommand::Build(args) => build(&containers, &args, json),
        ContainerCommand::Check(args) => check(&containers, &args, json),
    }
}

fn build(containers: &Containers, args: &BuildArgs, json: bool) -> Result<ExitCode, Failure> {
    if args.proxy {
        return build_proxy(containers, args, json);
    }
    let known = image_programs();
    let programs = match args.programs.as_slice() {
        [] => known,
        asked => asked
            .iter()
            .map(|name| {
                known
                    .iter()
                    .find(|program| &program.name == name)
                    .cloned()
                    .ok_or_else(|| {
                        boxed(NextError::ContainerProgramUnknown {
                            program: name.clone(),
                            known: known
                                .iter()
                                .map(|p| p.name.clone())
                                .collect::<Vec<_>>()
                                .join(", "),
                        })
                    })
            })
            .collect::<Result<Vec<_>, Failure>>()?,
    };
    let request = BuildRequest {
        programs,
        own_base: own_base().to_owned(),
        own_image: args.ctxloom_image,
        runtime: args.runtime.map(Runtime::from),
        ctxloom_version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    // What the build says as it goes is for a person; a reader of the JSON has the report alone.
    let mut say = |line: &str| {
        if !json {
            println!("{line}");
        }
    };
    let report = containers.build(&request, &mut say, &mut |_| {})?;
    if json {
        print(&render::build_json(&report))?;
    } else {
        for line in render::build_text(&report) {
            println!("{line}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn build_proxy(containers: &Containers, args: &BuildArgs, json: bool) -> Result<ExitCode, Failure> {
    let mut say = |line: &str| {
        if !json {
            println!("{line}");
        }
    };
    let built =
        containers.build_proxy_image(args.runtime.map(Runtime::from), &mut say, &mut |_| {})?;
    if json {
        print(&render::proxy_json(&built))?;
    } else {
        for line in render::proxy_text(&built) {
            println!("{line}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn check(containers: &Containers, args: &CheckArgs, json: bool) -> Result<ExitCode, Failure> {
    let report = containers.check(args.runtime.map(Runtime::from))?;
    if json {
        print(&render::check_json(&report))?;
    } else {
        for line in render::check_text(&report) {
            println!("{line}");
        }
    }
    match report.holds() {
        true => Ok(ExitCode::SUCCESS),
        false => Err(boxed(NextError::ContainerWallNotHeld)),
    }
}

fn print(value: &serde_json::Value) -> Result<(), Failure> {
    writeln!(std::io::stdout().lock(), "{value}").map_err(|e| {
        boxed(NextError::OutputFailed {
            ext_err_txt: e.to_string(),
        })
    })
}
