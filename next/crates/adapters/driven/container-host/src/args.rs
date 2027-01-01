//! The command lines of the runtimes, one function for each thing asked of them. Pure: nothing is run here, so what is asked of a
//! runtime is judged by its words alone. podman and docker differ in a few switches, and the differences are here and nowhere else.

use std::path::Path;

use container_ports::{
    AgentBox, BoxNetwork, BoxRun, ImageBuild, NetworkKind, NetworkMake, Runtime, RuntimeError,
    ServiceBox, StreamBox,
};

/// The name by which a box of this runtime reaches the machine.
pub fn host_name(runtime: Runtime) -> &'static str {
    match runtime {
        Runtime::Podman => "host.containers.internal",
        Runtime::Docker => "host.docker.internal",
    }
}

#[cfg(any(test, feature = "test-support"))]
/// The default network's name.
pub fn default_network(runtime: Runtime) -> &'static str {
    match runtime {
        Runtime::Podman => "podman",
        Runtime::Docker => "bridge",
    }
}

/// A temporary directory: writable, of a size, and empty at the start whatever the image has there. Filling it from the image is the way in
/// of a fault that is open in a runtime (CVE-2026-133553); podman does it by default and is told not to, docker does not.
fn tmpfs(runtime: Runtime, at: &str, size: &str) -> String {
    match runtime {
        Runtime::Podman => format!("--tmpfs={at}:rw,size={size},notmpcopyup"),
        Runtime::Docker => format!("--tmpfs={at}:rw,size={size}"),
    }
}

/// The size of the agent's `/tmp`, in megabytes: it counts against the box's memory, so a fill of it is the limit's and not the disk's.
const AGENT_TMP_MB: u32 = 1024;

/// A box's memory and swap as one size, so that the limit is a real end: a box that may swap is slow where it could have been ended.
fn memory(megabytes: u32) -> [String; 2] {
    [
        format!("--memory={megabytes}m"),
        format!("--memory-swap={megabytes}m"),
    ]
}

/// `args`, the words of a `create` (or of a `build`), with the list of system calls named: Docker's, by the file that holds it, so that
/// no configuration of the runtime chooses another.
pub fn secured(mut args: Vec<String>, seccomp: &Path) -> Vec<String> {
    args.insert(1, format!("--security-opt=seccomp={}", seccomp.display()));
    args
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

/// `create`: a box that keeps the wall but for the network it is given: no right of an administrator, no new right, nothing writable but
/// a small scratch, a few processes and little memory, IPv6 off. Nothing of the machine is mounted and nothing of the environment is
/// given but the home, which is the scratch: what the box has is what its image says. `limit_memory` is whether the runtime can hold a
/// limit on memory at all: where it cannot, the box is made with none.
pub fn create_box(runtime: Runtime, run: &BoxRun, limit_memory: bool) -> Vec<String> {
    let mut args = words(&["create", "--name", &run.name]);
    for (name, value) in &run.labels {
        args.extend(["--label".to_owned(), format!("{name}={value}")]);
    }
    args.extend(words(&[
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--read-only",
        // A program that keeps its state in its home (OpenCode does) stops on a home that cannot be written to; this one is the scratch's.
        "--env=HOME=/tmp",
        "--pids-limit=256",
        "--sysctl=net.ipv6.conf.all.disable_ipv6=1",
    ]));
    args.push(tmpfs(runtime, "/tmp", "64m"));
    if limit_memory {
        args.extend(memory(512));
    }
    if runtime == Runtime::Podman {
        // An ordinary user of the person's own number, as the design has it.
        args.push("--userns=keep-id".to_owned());
        // Podman's own configuration (`containers.conf`) may put the proxy variables and the whole environment of the person's shell
        // into every box; not into this one, whatever that file says.
        args.extend(words(&["--http-proxy=false", "--env-host=false"]));
    }
    match &run.network {
        BoxNetwork::Nothing => args.push("--network=none".to_owned()),
        BoxNetwork::Closed(network) => args.push(format!("--network={}", network.name())),
        #[cfg(any(test, feature = "test-support"))]
        BoxNetwork::Hole(network) => args.push(format!("--network={}", network.name())),
        #[cfg(any(test, feature = "test-support"))]
        BoxNetwork::Outward(network) => args.push(format!("--network={}", network.name())),
        #[cfg(any(test, feature = "test-support"))]
        BoxNetwork::Default => {}
    }
    if run.host_name && runtime == Runtime::Docker {
        args.push(format!("--add-host={}:host-gateway", host_name(runtime)));
    }
    args.push(run.image.clone());
    args.extend(run.command.iter().cloned());
    args
}

/// `create` for an agent's box: the wall of every box, the closed network, what it is given to see (a directory read-only unless it says
/// write) and to be (its working directory), and its environment by name only: the values are in the environment of the runtime's
/// own program, where nobody reads them from a command line. Its memory is limited to what the box is given, with no swap, and its
/// temporary directories are empty at the start. The processes are as many as the runtime allows. `user` is the person's own user and group.
pub fn create_agent(runtime: Runtime, agent: &AgentBox, user: (u32, u32)) -> Vec<String> {
    let mut args = words(&["create", "--name", &agent.name]);
    for (name, value) in &agent.labels {
        args.push(format!("--label={name}={value}"));
    }
    args.extend(words(&[
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--read-only",
        "--sysctl=net.ipv6.conf.all.disable_ipv6=1",
        "--interactive",
        // What the agent says goes to the runner on the attached streams and nowhere else: the runtime keeps no copy of it on a disk.
        "--log-driver=none",
    ]));
    // Its memory, as its runner was told to give it, with no swap; and the temporary directories, each empty at the start.
    if agent.memory_mb > 0 {
        args.extend(memory(agent.memory_mb));
    }
    args.push(tmpfs(runtime, "/tmp", &format!("{AGENT_TMP_MB}m")));
    args.push(tmpfs(runtime, "/var/tmp", "256m"));
    args.push(tmpfs(runtime, "/run", "64m"));
    if runtime == Runtime::Podman {
        // Podman makes its own `/dev/shm` from the image's; this one is empty like the rest.
        args.push(tmpfs(runtime, "/dev/shm", "64m"));
    }
    args.push(format!("--network={}", agent.network.name()));
    match runtime {
        Runtime::Podman => {
            // An ordinary user of the person's own number, and nothing of the person's environment that podman's own configuration
            // (`containers.conf`) would put into every box: the box has what ctxloom, its image and its role name.
            args.push("--userns=keep-id".to_owned());
            args.extend(words(&["--http-proxy=false", "--env-host=false"]));
        }
        Runtime::Docker => args.push(format!("--user={}:{}", user.0, user.1)),
    }
    for mount in &agent.mounts {
        args.push(format!(
            "--volume={}:{}:{}",
            mount.outside.display(),
            mount.inside.display(),
            if mount.write { "rw" } else { "ro" }
        ));
    }
    args.push(format!("--workdir={}", agent.work_dir.display()));
    args.push(agent.image.clone());
    // The box's first process takes its variables from the first lines of the input and becomes the program: the values are in no
    // command line, no setting of the runtime (which keeps them on a disk and shows them in `inspect`), no layer and no log.
    args.extend(words(&["sh", "-c", ENV_FIRST, "sh"]));
    args.extend(agent.command.iter().cloned());
    args
}

/// `create` for a box that writes a stream (the second box): the wall of every box, no network at all, what it is given to see read-only
/// and nothing else of the machine, no environment but a home in its scratch, and a small memory and few processes, which are the same
/// whatever the agent's box has. What it says is carried by the attached streams and kept by the runtime nowhere. `user` is the person's
/// own user and group.
pub fn create_stream(
    runtime: Runtime,
    run: &StreamBox,
    user: (u32, u32),
    limit_memory: bool,
) -> Vec<String> {
    let mut args = words(&["create", "--name", &run.name]);
    for (name, value) in &run.labels {
        args.push(format!("--label={name}={value}"));
    }
    args.extend(words(&[
        "--network=none",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--read-only",
        "--env=HOME=/tmp",
        "--pids-limit=256",
        "--sysctl=net.ipv6.conf.all.disable_ipv6=1",
        "--interactive",
        "--log-driver=none",
    ]));
    args.push(tmpfs(runtime, "/tmp", "64m"));
    if limit_memory {
        args.extend(memory(512));
    }
    match runtime {
        Runtime::Podman => {
            args.push("--userns=keep-id".to_owned());
            args.extend(words(&["--http-proxy=false", "--env-host=false"]));
        }
        Runtime::Docker => args.push(format!("--user={}:{}", user.0, user.1)),
    }
    for path in &run.read_only {
        args.push(format!("--volume={0}:{0}:ro", path.display()));
    }
    args.push(run.image.clone());
    args.extend(run.command.iter().cloned());
    args
}

/// What the first process of an agent's box does, as a script of the shell that every image has: it reads `NAME=value` lines from its
/// input up to an empty line, puts each in its own environment, and then becomes the program, which finds the rest of the input (the
/// request) as it would have had it. An input that ends before the empty line, or a line that is not a variable, ends the box at once
/// with 125 and the program is never started. The shell reads a pipe a byte at a time, so it takes nothing of the request.
pub const ENV_FIRST: &str = "ok=; while IFS= read -r l; do if [ -z \"$l\" ]; then ok=1; break; fi; export \"$l\" || exit 125; done; \
[ -n \"$ok\" ] || { echo 'ctxloom: the box was given no environment' >&2; exit 125; }; exec \"$@\"";

/// The environment of an agent's box as what its first process reads from the input before the request: `NAME=value`, a line each, and
/// an empty line after them. A variable that a line cannot hold is refused by its name.
///
/// # Errors
/// [`RuntimeError::VariableNotAllowed`] for a name that is not letters, digits and underscores (not beginning with a digit), and for a
/// value with a line's end or a NUL in it.
pub fn env_file(env: &[(String, String)]) -> Result<Vec<u8>, RuntimeError> {
    let mut out = String::new();
    for (name, value) in env {
        let bad_name = name.is_empty()
            || name.starts_with(|c: char| c.is_ascii_digit())
            || name
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let bad_value = value.chars().any(|c| c == '\n' || c == '\r' || c == '\0');
        if bad_name || bad_value {
            return Err(RuntimeError::VariableNotAllowed { name: name.clone() });
        }
        out.push_str(&format!("{name}={value}\n"));
    }
    out.push('\n');
    Ok(out.into_bytes())
}

/// Whether a path can stand in `--volume=outside:inside:mode` and `--workdir=` as it is: absolute, and with no colon (which would split
/// the option elsewhere: a name could make itself writable or land elsewhere), no comma (which another form of the option splits at),
/// and no control character.
pub fn mount_path_is_plain(path: &Path) -> bool {
    path.is_absolute()
        && path
            .to_str()
            .is_some_and(|text| !text.chars().any(|c| c == ':' || c == ',' || c.is_control()))
}

/// `start` of an agent's box: attached, with its input open.
pub fn start_agent(name: &str) -> Vec<String> {
    words(&["start", "--attach", "--interactive", name])
}

/// `start`: a box that was made, started and waited for, and what it said is read.
pub fn start_attached(name: &str) -> Vec<String> {
    words(&["start", "--attach", name])
}

/// `network create`: a network that leads nowhere and has no address of the runtime's own on it. Docker takes the address away by
/// its gateway mode, podman by turning its name service off, which is what keeps its gateway answering.
pub fn network_create(runtime: Runtime, make: &NetworkMake) -> Vec<String> {
    let mut args = words(&["network", "create"]);
    if make.kind != NetworkKind::Outward {
        args.push("--internal".to_owned());
    }
    match (runtime, make.kind == NetworkKind::Closed) {
        (_, false) => {}
        (Runtime::Docker, true) => args.extend(words(&[
            "--opt",
            "com.docker.network.bridge.gateway_mode_ipv4=isolated",
        ])),
        (Runtime::Podman, true) => args.push("--disable-dns".to_owned()),
    }
    if let Some(subnet) = &make.subnet {
        args.extend(["--subnet".to_owned(), subnet.clone()]);
    }
    for (name, value) in &make.labels {
        args.extend(["--label".to_owned(), format!("{name}={value}")]);
    }
    args.push(make.name.clone());
    args
}

/// What it takes to start a box that stays, in the order that it is run: made, joined to its other networks (docker joins them one by
/// one, podman names them all when it makes the box), started. It has the wall of every box and no environment at all; what it sees of
/// the machine is the folders that it is given, read-only.
pub fn service_commands(
    runtime: Runtime,
    service: &ServiceBox,
    limit_memory: bool,
) -> Vec<Vec<String>> {
    let mut create = words(&["create", "--name", &service.name]);
    for (name, value) in &service.labels {
        create.extend(["--label".to_owned(), format!("{name}={value}")]);
    }
    create.extend(words(&[
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--read-only",
        "--sysctl=net.ipv6.conf.all.disable_ipv6=1",
        // What the box says is kept to a size: an agent that makes the proxy say a great deal fills no disk with it, and what a read of
        // the log takes stays below what a call keeps.
        "--log-opt=max-size=16m",
    ]));
    create.push(
        match runtime {
            Runtime::Podman => "--log-driver=k8s-file",
            Runtime::Docker => "--log-driver=json-file",
        }
        .to_owned(),
    );
    if runtime == Runtime::Docker {
        create.push("--log-opt=max-file=2".to_owned());
    }
    if limit_memory {
        create.extend(memory(service.memory_mb));
    }
    create.push(tmpfs(runtime, "/tmp", "32m"));
    create.push(format!("--cpus={}", service.cpus));
    create.push(format!("--pids-limit={}", service.pids));
    if runtime == Runtime::Podman {
        create.push("--userns=keep-id".to_owned());
        // Podman's own configuration (`containers.conf`) may put the proxy variables and the environment of the person's shell into every
        // box; not into this one, whatever that file says.
        create.extend(words(&["--http-proxy=false", "--env-host=false"]));
    }
    if service.host_name && runtime == Runtime::Docker {
        create.push(format!("--add-host={}:host-gateway", host_name(runtime)));
    }
    for (outside, inside) in &service.read_only {
        create.push(format!("--volume={}:{inside}:ro", outside.display()));
    }
    let mut more: Vec<Vec<String>> = Vec::new();
    match runtime {
        Runtime::Podman => {
            for network in &service.networks {
                create.push(match network.ip {
                    Some(ip) => format!("--network={}:ip={ip}", network.name),
                    None => format!("--network={}", network.name),
                });
            }
        }
        Runtime::Docker => {
            for (index, network) in service.networks.iter().enumerate() {
                if index == 0 {
                    create.push(format!("--network={}", network.name));
                    create.extend(network.ip.map(|ip| format!("--ip={ip}")));
                } else {
                    let mut join = words(&["network", "connect"]);
                    if let Some(ip) = network.ip {
                        join.extend(["--ip".to_owned(), ip.to_string()]);
                    }
                    join.extend([network.name.clone(), service.name.clone()]);
                    more.push(join);
                }
            }
        }
    }
    create.push(service.image.clone());
    create.extend(service.command.iter().cloned());
    let mut commands = vec![create];
    commands.extend(more);
    commands.push(words(&["start", &service.name]));
    commands
}

/// What a box has said.
pub fn logs(name: &str) -> Vec<String> {
    words(&["logs", name])
}

/// Whether a box is running: `true` or `false`, and a failure that says "no such container" where there is no such box.
pub fn running(name: &str) -> Vec<String> {
    words(&[
        "container",
        "inspect",
        "--format",
        "{{.State.Running}}",
        name,
    ])
}

/// Waits until a box has ended; it says its exit code, and fails where there is no such box.
pub fn wait_ended(name: &str) -> Vec<String> {
    words(&["wait", name])
}

/// What podman is asked for the controllers that its user has: `memory` must be among them for a limit on memory to hold.
pub fn cgroup_controllers() -> Vec<String> {
    words(&["info", "--format", "{{.Host.CgroupControllers}}"])
}

/// Whether the runtime ended a program of the box because its memory ran out: `true` or `false`.
pub fn oom_killed(name: &str) -> Vec<String> {
    words(&[
        "container",
        "inspect",
        "--format",
        "{{.State.OOMKilled}}",
        name,
    ])
}

/// Ends a box at once.
pub fn kill(name: &str) -> Vec<String> {
    words(&["kill", name])
}

/// The ids of every network, whoever made it.
pub fn networks_all() -> Vec<String> {
    words(&["network", "ls", "--quiet"])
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
        "container",
        "inspect",
        "--format",
        "{\"id\":{{json .ID}},\"name\":{{json .Name}},\"labels\":{{json .Config.Labels}}}",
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
