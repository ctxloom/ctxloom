//! The command lines of the runtimes, one function for each thing asked of them. Pure: nothing is run here, so what is asked of a
//! runtime is judged by its words alone. podman and docker differ in a few switches, and the differences are here and nowhere else.

use std::path::Path;

use container_ports::{BoxNetwork, BoxRun, ImageBuild, NetworkMake, Runtime};

/// The name by which a box of this runtime reaches the machine.
pub fn host_name(runtime: Runtime) -> &'static str {
    match runtime {
        Runtime::Podman => "host.containers.internal",
        Runtime::Docker => "host.docker.internal",
    }
}

/// The default network's name.
pub fn default_network(runtime: Runtime) -> &'static str {
    match runtime {
        Runtime::Podman => "podman",
        Runtime::Docker => "bridge",
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

/// What the runtime is asked about itself: whether it runs without administrator's rights.
pub fn info(runtime: Runtime) -> Vec<String> {
    match runtime {
        Runtime::Podman => words(&["info", "--format", "{{.Host.Security.Rootless}}"]),
        Runtime::Docker => words(&["info", "--format", "{{.SecurityOptions}}"]),
    }
}

/// Whether what [`info`] answered says that the runtime runs without administrator's rights.
pub fn rootless(runtime: Runtime, answer: &str) -> bool {
    match runtime {
        Runtime::Podman => answer.trim() == "true",
        Runtime::Docker => answer.contains("name=rootless"),
    }
}

/// `build`: the image under `build.tag`, from the instructions in `file`, reading `context`.
pub fn build(runtime: Runtime, build: &ImageBuild, file: &Path, context: &Path) -> Vec<String> {
    let mut args = words(&["build", "--tag", &build.tag]);
    if runtime == Runtime::Docker {
        args.push("--progress=plain".to_owned());
    }
    for (name, value) in &build.args {
        args.extend(["--build-arg".to_owned(), format!("{name}={value}")]);
    }
    for (name, value) in &build.labels {
        args.extend(["--label".to_owned(), format!("{name}={value}")]);
    }
    if let Some(target) = &build.target {
        args.extend(["--target".to_owned(), target.clone()]);
    }
    args.extend(["--file".to_owned(), file.display().to_string()]);
    args.push(context.display().to_string());
    args
}

/// `run`: a box that keeps the wall but for the network it is given: no right of an administrator, no new right, nothing writable but
/// a small scratch, a few processes and little memory, IPv6 off. Nothing of the machine is mounted and nothing of the environment is
/// given but the home, which is the scratch: what the box has is what its image says.
pub fn run(runtime: Runtime, run: &BoxRun) -> Vec<String> {
    let mut args = words(&["run", "--name", &run.name]);
    for (name, value) in &run.labels {
        args.extend(["--label".to_owned(), format!("{name}={value}")]);
    }
    args.extend(words(&[
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--read-only",
        "--tmpfs=/tmp:rw,size=64m",
        // A program that keeps its state in its home (OpenCode does) stops on a home that cannot be written to; this one is the scratch's.
        "--env=HOME=/tmp",
        "--pids-limit=256",
        "--memory=512m",
        "--sysctl=net.ipv6.conf.all.disable_ipv6=1",
    ]));
    if runtime == Runtime::Podman {
        // An ordinary user of the person's own number, as the design has it.
        args.push("--userns=keep-id".to_owned());
    }
    match &run.network {
        BoxNetwork::Nothing => args.push("--network=none".to_owned()),
        BoxNetwork::Closed(name) => args.push(format!("--network={name}")),
        BoxNetwork::Default => {}
    }
    if run.host_name && runtime == Runtime::Docker {
        args.push(format!("--add-host={}:host-gateway", host_name(runtime)));
    }
    args.push(run.image.clone());
    args.extend(run.command.iter().cloned());
    args
}

/// `network create`: a network that leads nowhere and has no address of the runtime's own on it. Docker takes the address away by
/// its gateway mode, podman by turning its name service off, which is what keeps its gateway answering.
pub fn network_create(runtime: Runtime, make: &NetworkMake) -> Vec<String> {
    let mut args = words(&["network", "create", "--internal"]);
    match (runtime, make.walled) {
        (_, false) => {}
        (Runtime::Docker, true) => args.extend(words(&[
            "--opt",
            "com.docker.network.bridge.gateway_mode_ipv4=isolated",
        ])),
        (Runtime::Podman, true) => args.push("--disable-dns".to_owned()),
    }
    for (name, value) in &make.labels {
        args.extend(["--label".to_owned(), format!("{name}={value}")]);
    }
    args.push(make.name.clone());
    args
}

/// The ids of the containers, running or not, that carry the label `label`.
pub fn containers_labelled(label: &str) -> Vec<String> {
    words(&[
        "ps",
        "--all",
        "--quiet",
        "--no-trunc",
        "--filter",
        &format!("label={label}"),
    ])
}

/// The ids of the networks that carry the label.
pub fn networks_labelled(label: &str) -> Vec<String> {
    words(&[
        "network",
        "ls",
        "--quiet",
        "--filter",
        &format!("label={label}"),
    ])
}

/// The ids of the images that carry the label.
pub fn images_labelled(label: &str) -> Vec<String> {
    words(&[
        "images",
        "--all",
        "--quiet",
        "--no-trunc",
        "--filter",
        &format!("label={label}"),
    ])
}

/// What a container says of itself that the commands read: its name and its labels, as one line of JSON.
pub fn inspect_container(id: &str) -> Vec<String> {
    words(&[
        "inspect",
        "--format",
        "{\"id\":{{json .Id}},\"name\":{{json .Name}},\"labels\":{{json .Config.Labels}}}",
        id,
    ])
}

/// The same for a network.
pub fn inspect_network(id: &str) -> Vec<String> {
    words(&[
        "network",
        "inspect",
        "--format",
        "{\"id\":{{json .ID}},\"name\":{{json .Name}},\"labels\":{{json .Labels}}}",
        id,
    ])
}

pub fn inspect_images(ids: &[String]) -> Vec<String> {
    let mut args = words(&["image", "inspect"]);
    args.extend(ids.iter().cloned());
    args
}

pub fn network_inspect_all(name: &str) -> Vec<String> {
    words(&["network", "inspect", name])
}

/// Removes a container, running or not. A container that is not there is no failure: docker's `--force` says so, and podman has to be
/// told.
pub fn remove_container(runtime: Runtime, id: &str) -> Vec<String> {
    match runtime {
        Runtime::Podman => words(&["rm", "--force", "--ignore", id]),
        Runtime::Docker => words(&["rm", "--force", id]),
    }
}

pub fn remove_network(id: &str) -> Vec<String> {
    words(&["network", "rm", id])
}

pub fn remove_image(reference: &str) -> Vec<String> {
    words(&["rmi", reference])
}

#[cfg(test)]
#[path = "args.test.rs"]
mod tests;
