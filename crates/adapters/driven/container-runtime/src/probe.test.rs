//! The shared-filesystem probe over fake engines: scripts that log their
//! command line and, as a real engine's container would, write (or not) the
//! marker into the directory the probe mounted.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Perms, Rooted};
use isolation_ports::ContainerRuntimes;
use os::Mode;
use process_env::EnvSnapshot;

use super::{parse_ids, ProbeSite};
use crate::runtimes::HostRuntimes;
use crate::runtimes_tests::runs_scripts;
use crate::spec::Ids;

const IMAGE: &str = "ctxloom-agent-mock:abc";

struct Lab {
    fs: Arc<Rooted>,
    bin: PathBuf,
    log: PathBuf,
}

fn lab() -> Lab {
    let fs = Arc::new(Rooted::temp().unwrap());
    let bin = os::fixture("/bin");
    fs.create_dir_all(&bin, Mode::DIR).unwrap();
    let log = os::fixture("/engine.log");
    fs.write_atomic(&log, b"", Perms::Exact(Mode::from_bits(0o644)))
        .unwrap();
    Lab { fs, bin, log }
}

impl Lab {
    /// A runtime `name` that logs its command line, then runs `body`, with
    /// `$1` the subcommand and `$MOUNT` the host side of the `--mount` it was
    /// created with (kept in a file, since `start` is a later process).
    fn engine(&self, name: &str, body: &str) {
        let log = self.fs.real_path(&self.log).unwrap();
        let text = format!(
            "#!/bin/sh\necho \"$*\" >> '{log}'\nstate='{log}.mount'\n\
             if [ \"$1\" = create ]; then\n  for a in \"$@\"; do case \"$a\" in type=bind,src=*) m=${{a#type=bind,src=}}; echo \"${{m%%,*}}\" > \"$state\";; esac; done\nfi\n\
             MOUNT=$(cat \"$state\" 2>/dev/null)\n{body}\n",
            log = log.display()
        );
        fixture_program::install_program(&*self.fs, &self.bin.join(name), &text).unwrap();
    }

    fn runtimes(&self) -> HostRuntimes {
        HostRuntimes::new(
            self.fs.clone(),
            Arc::new(EnvSnapshot::of(Vec::<(&str, &str)>::new())),
            vec![self.bin.clone()],
            Duration::from_secs(5),
        )
        .probing(ProbeSite {
            home: os::fixture("/home/.ctxloom"),
            user: Ids {
                uid: 1000,
                gid: 1000,
            },
            selinux_enforcing: false,
        })
    }

    fn logged(&self) -> Vec<String> {
        String::from_utf8(self.fs.read(&self.log).unwrap())
            .unwrap()
            .lines()
            .map(ToString::to_string)
            .collect()
    }
}

/// When the probe container writes the marker the host then reads, the shared filesystem is
/// ok; the engine is asked to create without pulling, start, and force-remove the container.
#[test]
fn a_container_that_writes_the_marker_the_host_reads_is_ok() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "case \"$1\" in start) echo ok > \"$MOUNT/marker\";; esac",
    );
    assert_eq!(lab.runtimes().shared_fs("docker", IMAGE), "ok");
    let log = lab.logged();
    assert!(log[0].starts_with("create --pull=never"), "{log:?}");
    assert!(log.iter().any(|l| l.starts_with("start -a ctxloom-probe-")));
    assert!(log.last().unwrap().starts_with("rm -f ctxloom-probe-"));
}

/// A container that writes nothing the host can see is a mismatch, meaning the container and
/// host do not share the filesystem.
#[test]
fn a_container_whose_marker_the_host_cannot_see_is_a_mismatch() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("podman", "exit 0");
    let verdict = lab.runtimes().shared_fs("podman", IMAGE);
    assert!(verdict.starts_with("mismatch: "), "{verdict}");
}

/// A marker with the wrong content, such as a stale one, is a mismatch rather than ok.
#[test]
fn a_marker_that_does_not_say_ok_is_a_mismatch() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "case \"$1\" in start) echo stale > \"$MOUNT/marker\";; esac",
    );
    let verdict = lab.runtimes().shared_fs("docker", IMAGE);
    assert!(verdict.starts_with("mismatch: "), "{verdict}");
}

/// The probe's temporary directory is removed after the probe so none accumulate.
#[test]
fn a_probe_directory_is_removed_after_the_probe() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "case \"$1\" in start) echo ok > \"$MOUNT/marker\";; esac",
    );
    lab.runtimes().shared_fs("docker", IMAGE);
    let probes = os::fixture("/home/.ctxloom/daemon/probe");
    assert!(lab.fs.read_dir(&probes).unwrap().is_empty());
}

/// An engine that cannot create the container leaves the probe unprobed, not a mismatch.
#[test]
fn an_engine_that_cannot_create_the_container_leaves_the_probe_unrun() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("docker", "exit 1");
    let verdict = lab.runtimes().shared_fs("docker", IMAGE);
    assert!(verdict.starts_with("unprobed: "), "{verdict}");
}

/// A runtime that is not installed is unprobed.
#[test]
fn a_runtime_that_is_not_installed_is_unprobed() {
    let lab = lab();
    let verdict = lab.runtimes().shared_fs("docker", IMAGE);
    assert!(verdict.starts_with("unprobed: "), "{verdict}");
}

/// Without a probe site configured (home and user), the probe is unprobed and runs nothing.
#[test]
fn with_no_probe_home_the_probe_is_unprobed() {
    let lab = lab();
    let bare = HostRuntimes::new(
        lab.fs.clone(),
        Arc::new(EnvSnapshot::of(Vec::<(&str, &str)>::new())),
        vec![lab.bin.clone()],
        Duration::from_secs(5),
    );
    assert!(bare.shared_fs("docker", IMAGE).starts_with("unprobed: "));
}

/// For uid 0 with a rootful runtime the probe is refused before any engine is run, since
/// root's files would be created as root.
#[test]
fn a_rootful_runtime_for_root_is_refused_not_run() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("docker", "exit 0");
    let root = lab.runtimes().probing(ProbeSite {
        home: os::fixture("/home/.ctxloom"),
        user: Ids { uid: 0, gid: 0 },
        selinux_enforcing: false,
    });
    let verdict = root.shared_fs("docker", IMAGE);
    assert!(verdict.starts_with("unprobed: "), "{verdict}");
    assert!(lab.logged().is_empty(), "no engine was run");
}

/// The effective uid and gid are the second field of the status file's Uid and Gid lines;
/// missing or non-numeric lines give none.
#[test]
fn the_effective_ids_are_the_second_field_of_the_status_lines() {
    let status = "Name:\tx\nUid:\t1000\t1001\t1000\t1000\nGid:\t100\t101\t100\t100\n";
    assert_eq!(
        parse_ids(status),
        Some(Ids {
            uid: 1001,
            gid: 101
        })
    );
    assert_eq!(parse_ids("Name:\tx\n"), None);
    assert_eq!(parse_ids("Uid:\tx\ty\nGid:\t1\t1\n"), None);
}
