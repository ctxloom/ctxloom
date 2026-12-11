//! The container verbs run in the daemon, under the daemon's environment: a
//! check or a build finds the engine on the DAEMON's `PATH` and never on the
//! caller's, so the image it speaks of is the one a launch starts from.

use std::path::PathBuf;
use std::sync::Arc;

use daemon_api::{ApiError, ContainerSite, ContainerWork};
use daemon_proto::v1;
use file_system::{Fs, Rooted};
use os::Mode;
use process_env::EnvSnapshot;

use super::ContainerWorkers;

/// A machine of fake engines: each is a script that appends its name and
/// command line to one log, then answers by `body`.
struct Lab {
    fs: Rooted,
    dir: PathBuf,
}

fn lab() -> Lab {
    Lab {
        fs: Rooted::temp().expect("a root"),
        dir: os::fixture("/engines"),
    }
}

impl Lab {
    fn real(&self, path: &std::path::Path) -> PathBuf {
        self.fs.real_path(path).expect("a real path")
    }

    /// A directory holding the engine `name`, logging as `who`.
    fn engines(&self, who: &str, name: &str, body: &str) -> String {
        let bin = self.dir.join(who);
        self.fs.create_dir_all(&bin, Mode::DIR).unwrap();
        let log = self.real(&self.dir).join("calls.log");
        let script = format!(
            "#!/bin/sh\necho \"{who} $*\" >> '{}'\n{body}\n",
            log.display()
        );
        fixture_program::install_program(&self.fs, &bin.join(name), &script).unwrap();
        self.real(&bin).display().to_string()
    }

    fn calls(&self) -> String {
        self.fs
            .read_to_string(&self.dir.join("calls.log"))
            .unwrap_or_default()
    }

    fn workers(&self, path: &str) -> ContainerWorkers {
        let home = self.real(&self.dir).join("home");
        self.fs.create_dir_all(&home, Mode::DIR).unwrap();
        ContainerWorkers {
            home,
            temp: self.real(&self.dir),
            env: Arc::new(EnvSnapshot::of([("PATH", path)])),
        }
    }

    /// The caller's site: a project directory and an environment of its own.
    fn site(&self, caller_path: &str) -> ContainerSite {
        let project = self.real(&self.dir).join("project");
        self.fs.create_dir_all(&project, Mode::DIR).unwrap();
        ContainerSite {
            at: project.display().to_string(),
            env: vec![("PATH".to_string(), caller_path.to_string())],
            flags: client_args::Flags::default(),
        }
    }
}

const PODMAN_ABSENT_IMAGE: &str = "[ \"$1\" = image ] && exit 1; exit 0";

/// A container check finds the engine on the daemon's PATH and never the caller's, so the image it
/// speaks of is the one a launch starts from.
#[test]
fn a_check_finds_the_engine_on_the_daemons_path_not_the_callers() {
    if !ctxloom_compose::fixtures::runs_scripts() {
        return;
    }
    let lab = lab();
    let daemons = lab.engines("daemon", "podman", PODMAN_ABSENT_IMAGE);
    let callers = lab.engines("caller", "docker", "exit 0");
    let report = lab
        .workers(&daemons)
        .check(&lab.site(&callers), Some("mock"))
        .expect("a report");
    assert_eq!(report.runtime, "podman", "{report:?}");
    let calls = lab.calls();
    assert!(calls.contains("daemon "), "calls: {calls:?}");
    assert!(
        !calls.contains("caller "),
        "the caller's engine ran: {calls}"
    );
}

/// A build streams the engine's stdout and stderr lines as events and ends with the built-image
/// result as the last event.
#[test]
fn a_build_tells_the_engines_output_then_the_image_it_built() {
    if !ctxloom_compose::fixtures::runs_scripts() {
        return;
    }
    let lab = lab();
    let daemons = lab.engines(
        "daemon",
        "podman",
        "[ \"$1\" = image ] && exit 1\n[ \"$1\" = build ] && { echo 'STEP out'; echo 'STEP err' >&2; }\nexit 0",
    );
    let mut told = Vec::new();
    lab.workers(&daemons)
        .build(&lab.site(""), Some("mock"), None, &mut |event| {
            told.push(event)
        })
        .expect("built");
    let lines: Vec<&str> = told
        .iter()
        .filter_map(|e| match &e.event {
            Some(v1::image_build_event::Event::OutputLine(line)) => Some(line.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        lines.contains(&"STEP out") && lines.contains(&"STEP err"),
        "{lines:?}"
    );
    let last = told.last().and_then(|e| e.event.clone());
    match last {
        Some(v1::image_build_event::Event::Built(built)) => {
            assert_eq!(built.runtime, "podman");
            assert_eq!(built.outcome, v1::image_built::Outcome::Built as i32);
        }
        other => panic!("the result is last: {other:?}"),
    }
}

/// A failed build is reported as a coded diagnostic carrying the tail of the engine's stderr, so
/// the cause is visible to the caller.
#[test]
fn a_failed_build_is_said_with_the_tail_of_the_engines_stderr() {
    if !ctxloom_compose::fixtures::runs_scripts() {
        return;
    }
    let lab = lab();
    let daemons = lab.engines(
        "daemon",
        "podman",
        "[ \"$1\" = image ] && exit 1\n[ \"$1\" = build ] && { echo 'short-name resolution enforced' >&2; exit 125; }\nexit 0",
    );
    let failed = lab
        .workers(&daemons)
        .build(&lab.site(""), Some("mock"), None, &mut |_| {})
        .expect_err("failed");
    match failed {
        ApiError::Diagnosed { code, args } => {
            assert_eq!(code, "container-runtime-image-build-failed");
            let tail = args
                .iter()
                .find(|arg| arg.name == "stderr_tail")
                .expect("a stderr_tail");
            assert!(
                tail.value.contains("short-name resolution enforced"),
                "{tail:?}"
            );
        }
        other => panic!("diagnosed: {other:?}"),
    }
}

/// A machine with no container engine refuses the build instead of failing it.
#[test]
fn a_machine_with_no_engine_is_a_refusal_not_a_failure() {
    let lab = lab();
    let empty = lab.real(&lab.dir).display().to_string();
    let refused = lab
        .workers(&empty)
        .build(&lab.site(""), Some("mock"), None, &mut |_| {})
        .expect_err("no runtime");
    assert!(matches!(refused, ApiError::Refused(_)), "{refused:?}");
}

/// A prune plan (not applied) names each stale image as a would-remove event and runs no image
/// removal.
#[test]
fn a_prune_plan_names_each_image_and_removes_none() {
    if !ctxloom_compose::fixtures::runs_scripts() {
        return;
    }
    let lab = lab();
    let daemons = lab.engines(
        "daemon",
        "podman",
        "[ \"$1\" = images ] && echo 'ctxloom-agent-old:1'\nexit 0",
    );
    let mut told = Vec::new();
    lab.workers(&daemons)
        .prune(&lab.site(""), None, false, None, &mut |event| {
            told.push(event)
        })
        .expect("a plan");
    assert_eq!(told.len(), 1);
    match told[0].event.clone() {
        Some(v1::image_prune_event::Event::Removed(removed)) => {
            assert_eq!(removed.image, "ctxloom-agent-old:1");
            assert!(!removed.applied);
        }
        other => panic!("{other:?}"),
    }
    assert!(!lab.calls().contains("image rm"), "{}", lab.calls());
}
