//! `container build` and `container check` against the real podman and docker of the machine, whichever are there and answer. They
//! build a real image (minutes, and fetch from the internet) and make real networks and boxes, so they run only when asked:
//!
//! `NEXT_REAL_CONTAINERS=1 just next-test -p ctxloom-next --run-ignored only --no-capture real_runtime`
//!
//! The home is the test's own, with the runtime's own variables handed on (`HOME`, `XDG_RUNTIME_DIR`) and nothing else of the
//! machine's environment: no login goes near a runtime or a box. What a test makes carries ctxloom's label, and what it leaves is
//! taken away by that label alone (`podman rmi` of its own tags): nothing of the machine's own containers, images or networks is
//! listed in what it prints, removed or pruned.

#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    reason = "a probe of real programs: its commands, waits and report are its own"
)]

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

mod containers_over;

use serde_json::Value;
use test_dir::TestDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");
const LABEL: &str = "io.ctxloom.next.owner";

fn asked() -> bool {
    std::env::var_os("NEXT_REAL_CONTAINERS").is_some()
}

/// The runtimes of the machine that answer and run without administrator's rights, by the program's own say.
fn runtimes() -> Vec<&'static str> {
    ["podman", "docker"]
        .into_iter()
        .filter(|runtime| {
            let info = match *runtime {
                "podman" => ["info", "--format", "{{.Host.Security.Rootless}}"],
                _ => ["info", "--format", "{{.SecurityOptions}}"],
            };
            Command::new(runtime).args(info).output().is_ok_and(|out| {
                out.status.success() && {
                    let said = String::from_utf8_lossy(&out.stdout);
                    said.contains("true") || said.contains("rootless")
                }
            })
        })
        .collect()
}

struct Place {
    dir: TestDir,
}

impl Place {
    fn new(name: &str) -> Place {
        let place = Place {
            dir: TestDir::new(name),
        };
        std::fs::create_dir_all(place.project()).expect("the project");
        place
    }

    fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .arg("--data")
            .arg(self.dir.path().join("data"))
            .current_dir(self.project())
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", std::env::var("HOME").unwrap_or_default())
            .stdin(Stdio::null());
        if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
            command.env("XDG_RUNTIME_DIR", dir);
        }
        command
    }

    /// The commands' ports over the runtimes of this machine, keeping what they make where the program's own commands keep it.
    fn containers(&self) -> container_app::Containers {
        let path = std::env::var("PATH").unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        let run = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
        containers_over::containers(
            &self.dir.path().join("data/container"),
            &self.project(),
            [
                ("PATH", path.as_str()),
                ("HOME", home.as_str()),
                ("XDG_RUNTIME_DIR", run.as_str()),
            ],
        )
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("the program runs")
    }
}

/// What carries ctxloom's label in `runtime`: its containers and its networks, by id.
fn left(runtime: &str) -> Vec<String> {
    let ask = |args: &[&str]| -> Vec<String> {
        let out = Command::new(runtime)
            .args(args)
            .output()
            .expect("the runtime");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_owned)
            .collect()
    };
    let filter = format!("label={LABEL}");
    let mut found = ask(&["ps", "--all", "--quiet", "--filter", &filter]);
    found.extend(ask(&["network", "ls", "--quiet", "--filter", &filter]));
    found
}

fn said(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
#[ignore = "builds a real image and makes real networks: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_runtime_image_is_built_and_the_wall_holds_on_each_runtime_that_is_there() {
    if !asked() {
        return;
    }
    let mut tried = 0;
    for runtime in runtimes() {
        let place = Place::new(&format!("real-containers-{runtime}"));
        let built = place.run(&[
            "container",
            "build",
            "--runtime",
            runtime,
            "--program",
            "claude-code",
            "--format",
            "json",
        ]);
        assert!(built.status.success(), "{runtime}: {}", said(&built));
        let report: Value = serde_json::from_slice(&built.stdout).expect("one JSON value");
        let image = &report["images"][0];
        assert_eq!(report["runtime"], runtime);
        assert!(
            image["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("sha256:")),
            "{report}"
        );
        assert!(
            image["version"]
                .as_str()
                .is_some_and(|v| v.contains("Claude Code")),
            "{report}"
        );
        println!(
            "{runtime}: {} bytes, {}, {}",
            image["size_bytes"], image["id"], image["version"]
        );

        // The attack suite: the wall tried from inside a box, with the wall and without it, by the library and no command.
        let report = place
            .containers()
            .check(
                Some(if runtime == "podman" {
                    container_ports::Runtime::Podman
                } else {
                    container_ports::Runtime::Docker
                }),
                &container_host::HostBeacons,
            )
            .expect("a report");
        let verdict = &report.runtimes[0].tried;
        println!("{runtime}: {verdict:?}");
        assert!(
            matches!(verdict, container_app::Tried::Verdict { verdict: container_app::Verdict::Holds { refused, .. }, .. } if *refused > 0),
            "{runtime}: {verdict:?}"
        );
        assert_eq!(
            left(runtime),
            Vec::<String>::new(),
            "{runtime}: the check left something"
        );
        tried += 1;
    }
    assert!(tried > 0, "no runtime that can be used is on this machine");
}

#[test]
#[ignore = "makes real networks and boxes: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_runtime_what_an_owner_that_is_gone_left_is_cleared_by_the_next_command_and_nothing_else_is()
{
    use container_ports::{Kind, NetworkKind, NetworkMake, Runtime, LABEL_OWNER};

    if !asked() {
        return;
    }
    for runtime in runtimes() {
        let kind = if runtime == "podman" {
            Runtime::Podman
        } else {
            Runtime::Docker
        };
        let place = Place::new(&format!("real-killed-{runtime}"));
        let containers = place.containers();
        let driven = containers.runtimes.open(kind);
        // What a command that was killed leaves: a network of ours, labelled with an owner that is gone.
        let dead = containers.owners.claim().expect("an owner").id;
        let name = format!("ctxloom-next-{dead}-left");
        driven
            .make_network(&NetworkMake {
                name: name.clone(),
                labels: vec![(LABEL_OWNER.to_owned(), dead.clone())],
                subnet: None,
                kind: NetworkKind::Closed,
            })
            .expect("a network of the test's own");
        assert!(
            driven
                .labelled(LABEL_OWNER)
                .expect("the labelled")
                .iter()
                .any(|l| l.kind == Kind::Network && l.name == name),
            "{runtime}: nothing was left to clear"
        );
        // Another network of a person, which carries no label, is not touched: it is made by hand and taken away by hand.
        let theirs = format!("ctxloom-test-theirs-{dead}");
        assert!(Command::new(runtime)
            .args(["network", "create", &theirs])
            .output()
            .expect("the runtime")
            .status
            .success());
        let report = containers
            .check(Some(kind), &container_host::HostBeacons)
            .expect("a report");
        let still = Command::new(runtime)
            .args([
                "network",
                "ls",
                "--quiet",
                "--filter",
                &format!("name={theirs}"),
            ])
            .output()
            .expect("the runtime");
        let _ = Command::new(runtime)
            .args(["network", "rm", &theirs])
            .output();
        assert!(report.cleared >= 1, "{runtime}: nothing was cleared");
        assert!(
            !String::from_utf8_lossy(&still.stdout).trim().is_empty(),
            "{runtime}: a network that carries no label of ours was removed"
        );
        assert_eq!(
            left(runtime),
            Vec::<String>::new(),
            "{runtime}: it was not cleared"
        );
    }
}
