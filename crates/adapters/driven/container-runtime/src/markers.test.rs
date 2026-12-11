//! Ported from Go's `containerprobe_test.go` (release/0.7, f36e8dfb21).

use std::collections::BTreeMap;

use super::{markers_from, Machine};

#[derive(Default)]
struct Fake {
    files: Vec<&'static str>,
    contents: BTreeMap<&'static str, &'static str>,
    env: BTreeMap<&'static str, &'static str>,
}

impl Machine for Fake {
    fn exists(&self, path: &str) -> bool {
        self.files.contains(&path)
    }

    fn read(&self, path: &str) -> Option<String> {
        self.contents.get(path).map(|c| c.to_string())
    }

    fn var(&self, name: &str) -> String {
        self.env
            .get(name)
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}

/// A machine showing none of the container signals reports no markers.
#[test]
fn no_signal_means_not_in_a_container() {
    assert!(markers_from(&Fake::default()).is_empty());
}

/// Each container signal (docker file, podman file, devcontainer variable, Kubernetes
/// variable, cgroup name) alone yields its own marker, since a runtime usually exposes only
/// one.
#[test]
fn each_probe_answers_on_its_own() {
    let docker = Fake {
        files: vec!["/.dockerenv"],
        ..Fake::default()
    };
    assert_eq!(markers_from(&docker), vec!["/.dockerenv"]);

    let podman = Fake {
        files: vec!["/run/.containerenv"],
        ..Fake::default()
    };
    assert_eq!(markers_from(&podman), vec!["/run/.containerenv"]);

    let devcontainer = Fake {
        env: BTreeMap::from([("REMOTE_CONTAINERS", "true")]),
        ..Fake::default()
    };
    assert_eq!(markers_from(&devcontainer), vec!["$REMOTE_CONTAINERS"]);

    let pod = Fake {
        env: BTreeMap::from([("KUBERNETES_SERVICE_HOST", "10.0.0.1")]),
        ..Fake::default()
    };
    assert_eq!(markers_from(&pod), vec!["$KUBERNETES_SERVICE_HOST"]);

    let cgroup = Fake {
        contents: BTreeMap::from([("/proc/1/cgroup", "12:pids:/docker/abc123")]),
        ..Fake::default()
    };
    assert_eq!(markers_from(&cgroup), vec!["cgroup:docker"]);
}

/// cgroup v2's bare `0::/` line names no runtime and is not a container signal.
#[test]
fn a_bare_cgroup_v2_line_is_no_signal() {
    let v2 = Fake {
        contents: BTreeMap::from([("/proc/1/cgroup", "0::/")]),
        ..Fake::default()
    };
    assert!(markers_from(&v2).is_empty());
}

/// When several signals are present, every matching marker is reported, not only the first.
#[test]
fn every_matching_marker_is_reported() {
    let all = Fake {
        files: vec!["/.dockerenv", "/run/.containerenv"],
        env: BTreeMap::from([("CODESPACES", "true")]),
        contents: BTreeMap::from([("/proc/1/cgroup", "kubepods/containerd")]),
    };
    let markers = markers_from(&all);
    for expected in [
        "/.dockerenv",
        "/run/.containerenv",
        "$CODESPACES",
        "cgroup:containerd",
        "cgroup:kubepods",
    ] {
        assert!(
            markers.iter().any(|m| m == expected),
            "{expected} in {markers:?}"
        );
    }
}

/// The real machine reads files through the file-system seam and variables from the given
/// environment snapshot, with unset variables as empty.
#[test]
fn the_real_machine_reads_files_and_the_environment() {
    use std::sync::Arc;

    use file_system::{Fs, Perms, Rooted};
    use os::Mode;

    use super::Real;
    let fs = Arc::new(Rooted::temp().unwrap());
    let file = os::fixture("/marker");
    fs.write_atomic(&file, b"contents", Perms::Exact(Mode::FILE))
        .unwrap();
    let file = file.display().to_string();
    let missing = os::fixture("/missing").display().to_string();
    let env = process_env::EnvSnapshot::of([("PATH", "/bin"), ("EMPTY", "")]);
    let real = Real::new(fs, Arc::new(env));
    assert!(real.exists(&file));
    assert!(!real.exists(&missing));
    assert_eq!(real.read(&file).as_deref(), Some("contents"));
    assert_eq!(real.read(&missing), None);
    assert_eq!(real.var("PATH"), "/bin");
    assert_eq!(real.var("EMPTY"), "");
    assert_eq!(real.var("CTXLOOM_SURELY_UNSET_VARIABLE"), "");
}
