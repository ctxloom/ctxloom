//! A child hosted in a rootless podman container, end to end through the
//! launcher: the mount plan, the validated spec, the engine CLI, the pipes.
//! The engine is opencode on the host's ollama, so the container is given
//! the host's network (a flag added after validation: the design's default
//! has none, and whether it becomes a setting is the owner's).
//!
//! Runs only when `CTXLOOM_LANE=container`; then the image
//! (`CTXLOOM_LANE_OPENCODE_IMAGE`, the opencode image `just lane-images`
//! builds) and ollama on `localhost:11434` must be there, or it FAILS.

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
fn launcher_on(
    process: &EnvSnapshot,
    home: &Path,
    image: String,
    flags: Vec<String>,
) -> ContainerLauncher {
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
    .with_unvalidated_flags(flags)
}

/// What one child is asked to do in the container.
struct Child<'a> {
    image: String,
    /// The engine CLI, as the image names it.
    program: &'a str,
    args: Vec<String>,
    /// Added to the child's environment after its path variables.
    env: BTreeMap<String, String>,
    /// Give the container the host's network (the model server is on this
    /// machine), a flag added after the spec is judged.
    host_network: bool,
    /// A variable whose whole value is a secret file on the host
    /// (`VARIABLE: ${file:PATH}`): the container shows it read-only at
    /// `/run/secrets/VARIABLE` and the engine reads it from there.
    secret_file: Option<(&'a str, &'a str)>,
    /// The answer the child must give.
    answer: &'a str,
}

/// Runs `child` in a rootless container on a throwaway project and returns
/// what it said, once it has said its answer; fails when it never does, or
/// when its container is left behind.
fn run_child(process: &EnvSnapshot, child: Child<'_>) -> String {
    let rooted = file_system::Rooted::temp().expect("a temporary root");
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
    let work = project.display().to_string();
    let lane_home = format!("{work}/.lane-home");
    let mut flags = Vec::new();
    if child.host_network {
        flags.extend(container_flags());
    }
    let launcher = launcher_on(process, &home, child.image, flags);
    let mut env = path_variables(&lane_home);
    env.extend(child.env);
    let mut launch = Launch::new(
        LaunchKind::Child,
        child.program,
        Stdio::Acp,
        TurnCommand {
            program: format!("/host/bin/{}", child.program),
            args: child.args,
            env,
            stdin: Vec::new(),
            cwd: Some(work),
        },
    );
    if let Some((variable, path)) = child.secret_file {
        launch.secret_files = vec![run_ports::SecretFile {
            variable: variable.to_string(),
            path: path.to_string(),
        }];
    }
    launch.at = LaunchAt {
        harp: "lane-kid".to_string(),
        run: std::process::id().to_string(),
        ..LaunchAt::default()
    };
    let name = format!("ctxloom-lane-kid-{}", std::process::id());
    let started = launcher.start_child(&launch);
    let mut piped = started.unwrap_or_else(|e| panic!("the container did not start: {}", e.detail));
    drop(piped.stdin);
    // The engine answers, then may linger at its exit: the answer is read as
    // it arrives, and the container removed after it.
    let mut said = String::new();
    let mut chunk = [0_u8; 4096];
    while !said.to_lowercase().contains(child.answer) {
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
    said
}

fn in_lane() -> Option<EnvSnapshot> {
    let process = EnvSnapshot::from_process();
    if process.utf8("CTXLOOM_LANE") != Some("container") {
        eprintln!("SKIP: CTXLOOM_LANE is not container");
        return None;
    }
    Some(process)
}

#[test]
fn a_child_runs_opencode_on_ollama_in_a_rootless_container() {
    let Some(process) = in_lane() else { return };
    let image = process
        .utf8("CTXLOOM_LANE_OPENCODE_IMAGE")
        .expect(
            "the container lane needs CTXLOOM_LANE_OPENCODE_IMAGE: run it as `just test-container`",
        )
        .to_string();
    let said = run_child(
        &process,
        Child {
            image,
            program: "opencode",
            args: vec![
                "run".to_string(),
                "--model".to_string(),
                MODEL.to_string(),
                "Reply with the single word: pong".to_string(),
            ],
            env: BTreeMap::from([("OPENCODE_CONFIG_CONTENT".to_string(), provider_config())]),
            host_network: true,
            secret_file: None,
            answer: "pong",
        },
    );
    eprintln!("opencode said: {said}");
    assert!(said.to_lowercase().contains("pong"), "{said}");
}

/// Where the claude token file is: `CTXLOOM_LANE_CLAUDE_TOKEN_FILE`, else
/// `~/.config/secrets/claude-oauth-token` (`~` the account's home).
fn claude_token_file(process: &EnvSnapshot) -> String {
    process
        .utf8("CTXLOOM_LANE_CLAUDE_TOKEN_FILE")
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            let home = process.utf8("HOME").expect("HOME names the account's home");
            format!("{home}/.config/secrets/claude-oauth-token")
        })
}

/// The haiku model on the owner's long-lived OAuth token, which a
/// `CLAUDE_CODE_OAUTH_TOKEN: ${file:<path>}` mapping names: the file is bound
/// READ-ONLY at `/run/secrets/CLAUDE_CODE_OAUTH_TOKEN` and the engine reads it
/// from there, so nothing of it is copied into an image, a layer, an argument
/// or a log, and the container's own network reaches the API. FAILS, never
/// skips, when the file is absent or readable by others.
#[test]
fn a_child_runs_claude_haiku_in_a_rootless_container_on_a_file_source_token() {
    let Some(process) = in_lane() else { return };
    let image = process
        .utf8("CTXLOOM_LANE_CLAUDE_IMAGE")
        .expect(
            "the container lane needs CTXLOOM_LANE_CLAUDE_IMAGE: run it as `just test-container`",
        )
        .to_string();
    let token = claude_token_file(&process);
    let meta = std::fs::metadata(&token).unwrap_or_else(|e| {
        panic!(
            "the container lane needs the claude token file {token} ({e}): run `claude setup-token` \
             and save the token in that file with mode 0600 (`install -m 600 /dev/null {token}` \
             first), or name another with CTXLOOM_LANE_CLAUDE_TOKEN_FILE"
        )
    });
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            meta.permissions().mode() & 0o077,
            0,
            "the claude token file {token} must be mode 0600: chmod 600 {token}"
        );
    }
    let said = run_child(
        &process,
        Child {
            image,
            program: "claude",
            args: vec![
                "-p".to_string(),
                "--model".to_string(),
                "haiku".to_string(),
                "Reply with the single word: pong".to_string(),
            ],
            env: BTreeMap::new(),
            host_network: false,
            secret_file: Some(("CLAUDE_CODE_OAUTH_TOKEN", &token)),
            answer: "pong",
        },
    );
    eprintln!("claude said: {said}");
    assert!(said.to_lowercase().contains("pong"), "{said}");
}

/// `${file:}` in a container, with a FAKE secret: the variable's source file is
/// bound read-only at `/run/secrets/NAME` and the engine's environment holds
/// what the file says. The launch carries no value for it, so the container
/// is shown to read the mount.
#[test]
fn a_container_sees_the_variable_from_its_secret_file_mount() {
    let Some(process) = in_lane() else { return };
    let image = process
        .utf8("CTXLOOM_LANE_OPENCODE_IMAGE")
        .expect(
            "the container lane needs CTXLOOM_LANE_OPENCODE_IMAGE: run it as `just test-container`",
        )
        .to_string();
    let rooted = file_system::Rooted::temp().expect("a temporary root");
    let fs = host_fs();
    let secrets = fs
        .canonicalize(rooted.root())
        .expect("canonical")
        .join("secrets");
    fs.create_dir_all(&secrets, os::Mode::from_bits(0o755))
        .expect("secrets dir");
    let secret = secrets.join("token");
    fs.write_atomic(
        &secret,
        b"fake-lane-secret-not-real\n",
        file_system::Perms::Exact(os::Mode::from_bits(0o644)),
    )
    .expect("secret");
    let said = run_child(
        &process,
        Child {
            image,
            program: "printenv",
            args: vec!["FAKE_LANE_TOKEN".to_string()],
            env: BTreeMap::new(),
            host_network: false,
            secret_file: Some(("FAKE_LANE_TOKEN", &secret.display().to_string())),
            answer: "fake-lane-secret-not-real",
        },
    );
    assert_eq!(said.trim(), "fake-lane-secret-not-real");
}
