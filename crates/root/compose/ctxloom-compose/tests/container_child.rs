//! A child hosted in a rootless podman container, end to end through the
//! launcher: the mount plan, the validated spec, the engine CLI, the pipes.
//! The engine is opencode on the host's ollama, so the container is given
//! the host's network (a flag added after validation: the design's default
//! has none, and whether it becomes a setting is the owner's).
//!
//! Runs only when `CTXLOOM_LANE=container`; then the image
//! (`CTXLOOM_LANE_OPENCODE_IMAGE`, default
//! `localhost/ctxloom-lane-opencode:1`: debian with the opencode binary
//! copied in) and ollama on `localhost:11434` must be there, or it FAILS.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use container_runtime::{Cli, Ids, Ownership};
use ctxloom_compose::container_launcher::{ContainerHost, ContainerLauncher};
use ctxloom_compose::host_tree::FsHostTree;
use ctxloom_compose::mount_selection::{MountSelection, SensitiveNames};
use file_system::Fs;
use host_launcher::{HostLauncher, Stop};
use process_env::EnvSnapshot;
use run_ports::{Launch, LaunchAt, LaunchKind, RunnerLauncher, Stdio, TurnCommand};

const DEFAULT_IMAGE: &str = "localhost/ctxloom-lane-opencode:1";
const MODEL: &str = "ollama/qwen3.5:9b-16k-nothink";
const OLLAMA: &str = "http://localhost:11434/v1";

fn number(args: &[&str]) -> u32 {
    let out = Command::new("id").args(args).output().expect("id");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("a number")
}

fn host_fs() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).expect("the host filesystem"))
}

/// What a test adds to the container after the spec is judged: the host's
/// network, for the model server on this machine.
fn container_flags() -> Vec<String> {
    vec!["--network=host".to_string()]
}

/// The child's HOME and XDG bases: paths, which reach the container as
/// literals and never the engine CLI's own environment.
fn path_variables(lane_home: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("HOME".to_string(), lane_home.to_string()),
        ("XDG_DATA_HOME".to_string(), format!("{lane_home}/data")),
        ("XDG_CONFIG_HOME".to_string(), format!("{lane_home}/config")),
        ("XDG_STATE_HOME".to_string(), format!("{lane_home}/state")),
        ("XDG_CACHE_HOME".to_string(), format!("{lane_home}/cache")),
    ])
}

fn provider_config() -> String {
    format!(
        r#"{{"$schema":"https://opencode.ai/config.json","provider":{{"ollama":{{"npm":"@ai-sdk/openai-compatible","name":"ollama","options":{{"baseURL":"{OLLAMA}"}},"models":{{"qwen3.5:9b-16k-nothink":{{"name":"qwen"}}}}}}}}}}"#
    )
}

/// The launcher on this machine's rootless podman, over `home`.
fn launcher_on(process: &EnvSnapshot, home: &Path, image: String) -> ContainerLauncher {
    ContainerLauncher::new(
        Arc::new(HostLauncher::stopped_by(Stop::new())),
        MountSelection::new(
            home,
            SensitiveNames {
                store_file: "ctxloom.db",
                keys_dir: "keys",
            },
            Arc::new(FsHostTree::over(host_fs())),
        ),
        ContainerHost {
            cli: Cli::Podman,
            ownership: Ownership::Rootless,
            user: Ids {
                uid: number(&["-u"]),
                gid: number(&["-g"]),
            },
            selinux_enforcing: false,
            program: "podman".to_string(),
            env: BTreeMap::from([
                (
                    "PATH".to_string(),
                    process.utf8("PATH").unwrap_or_default().to_string(),
                ),
                (
                    "XDG_RUNTIME_DIR".to_string(),
                    process
                        .utf8("XDG_RUNTIME_DIR")
                        .unwrap_or_default()
                        .to_string(),
                ),
                (
                    "HOME".to_string(),
                    process.utf8("HOME").unwrap_or_default().to_string(),
                ),
            ]),
            image,
        },
        home,
    )
    .with_unvalidated_flags(container_flags())
}

/// A temporary project and ctxloom home on the host, as a contained child
/// needs them: its directory under a canonical base.
fn lane_project() -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let rooted = Box::leak(Box::new(
        file_system::Rooted::temp().expect("a temporary root"),
    ));
    let fs = host_fs();
    let base = fs.canonicalize(rooted.root()).expect("canonical");
    let project = base.join("work/proj");
    let home = base.join("home/.ctxloom");
    for dir in [
        ".git/hooks",
        ".ctxloom/cache",
        ".ctxloom/state",
        ".lane-home",
    ] {
        fs.create_dir_all(&project.join(dir), os::Mode::from_bits(0o755))
            .expect("dir");
    }
    fs.create_dir_all(&home, os::Mode::from_bits(0o755))
        .expect("home");
    fs.write_atomic(
        &project.join(".ctxloom/project-id"),
        b"calm-otter",
        file_system::Perms::Exact(os::Mode::from_bits(0o644)),
    )
    .expect("marker");
    (base, project, home)
}

#[test]
fn a_child_runs_opencode_on_ollama_in_a_rootless_container() {
    let process = EnvSnapshot::from_process();
    if process.utf8("CTXLOOM_LANE") != Some("container") {
        eprintln!("SKIP: CTXLOOM_LANE is not container");
        return;
    }
    let image = process
        .utf8("CTXLOOM_LANE_OPENCODE_IMAGE")
        .unwrap_or(DEFAULT_IMAGE)
        .to_string();
    let (base, project, home) = lane_project();
    let work = project.display().to_string();
    let lane_home = format!("{work}/.lane-home");
    let launcher = launcher_on(&process, &home, image);
    let mut launch = Launch::new(
        LaunchKind::Child,
        "opencode",
        Stdio::Acp,
        TurnCommand {
            program: "/host/bin/opencode".to_string(),
            args: vec![
                "run".to_string(),
                "--model".to_string(),
                MODEL.to_string(),
                "Reply with the single word: pong".to_string(),
            ],
            env: {
                let mut env = path_variables(&lane_home);
                env.insert("OPENCODE_CONFIG_CONTENT".to_string(), provider_config());
                env
            },
            stdin: Vec::new(),
            cwd: Some(work),
        },
    );
    launch.at = LaunchAt {
        harp: "lane-kid".to_string(),
        run: std::process::id().to_string(),
        ..LaunchAt::default()
    };
    let name = format!("ctxloom-lane-kid-{}", std::process::id());
    let started = launcher.start_child(&launch);
    let mut piped = started.unwrap_or_else(|e| panic!("the container did not start: {}", e.detail));
    drop(piped.stdin);
    // opencode answers, then lingers at its exit with no `--print-logs`: the
    // answer is read as it arrives, and the container removed after it.
    let mut said = String::new();
    let mut chunk = [0_u8; 4096];
    while !said.to_lowercase().contains("pong") {
        match piped.stdout.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => said.push_str(&String::from_utf8_lossy(&chunk[..n])),
        }
    }
    // The child's handle let go removes its container: none is left to the
    // sweep.
    drop(piped.process);
    let left = Command::new("podman")
        .args(["container", "exists", &name])
        .status()
        .expect("podman");
    assert!(!left.success(), "{name} was left behind");
    eprintln!("opencode said: {said}");
    let err = String::new();
    assert!(said.to_lowercase().contains("pong"), "{said}\n{err}");
}

/// `${file:}` in a container: the variable's source file is bound read-only at
/// `/run/secrets/NAME` and the engine's environment holds what the file says,
/// though the launch's own value for it is something else (so the container
/// is shown to read the mount, not to be handed a value). A fake secret.
#[test]
fn a_container_sees_the_variable_from_its_secret_file_mount() {
    let process = EnvSnapshot::from_process();
    if process.utf8("CTXLOOM_LANE") != Some("container") {
        eprintln!("SKIP: CTXLOOM_LANE is not container");
        return;
    }
    let image = process
        .utf8("CTXLOOM_LANE_OPENCODE_IMAGE")
        .unwrap_or(DEFAULT_IMAGE)
        .to_string();
    let (base, project, home) = lane_project();
    let fs = host_fs();
    let secret = base.join("secrets/claude-token");
    fs.create_dir_all(&base.join("secrets"), os::Mode::from_bits(0o755))
        .expect("secrets dir");
    fs.write_atomic(
        &secret,
        b"fake-lane-secret-not-real\n",
        file_system::Perms::Exact(os::Mode::from_bits(0o644)),
    )
    .expect("secret");
    let work = project.display().to_string();
    let lane_home = format!("{work}/.lane-home");
    let mut env = path_variables(&lane_home);
    env.insert(
        "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
        "not-the-files-value".to_string(),
    );
    let mut launch = Launch::new(
        LaunchKind::Child,
        "opencode",
        Stdio::Acp,
        TurnCommand {
            program: "/host/bin/printenv".to_string(),
            args: vec!["CLAUDE_CODE_OAUTH_TOKEN".to_string()],
            env,
            stdin: Vec::new(),
            cwd: Some(work),
        },
    );
    launch.secret_files = vec![run_ports::SecretFile {
        variable: "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
        path: secret.display().to_string(),
    }];
    launch.at = LaunchAt {
        harp: "lane-secret".to_string(),
        run: std::process::id().to_string(),
        ..LaunchAt::default()
    };
    let mut piped = launcher_on(&process, &home, image)
        .start_child(&launch)
        .unwrap_or_else(|e| panic!("the container did not start: {}", e.detail));
    drop(piped.stdin);
    let mut said = String::new();
    piped
        .stdout
        .read_to_string(&mut said)
        .expect("the container's output");
    drop(piped.process);
    assert_eq!(said.trim(), "fake-lane-secret-not-real");
}
