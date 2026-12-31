//! ISO-WALL-003 for the command: what a one-off request in a container finds missing is said together, before a daemon is asked.

#![allow(
    clippy::disallowed_methods,
    reason = "a test writes a library and a data directory to its own directory"
)]

use std::path::Path;
use std::sync::Arc;

use container_app::{Containers, WayPorts, WaySettings};
use container_ports::fakes::{
    FakeAddresses, FakeBeacons, FakeOwners, FakeProject, FakeRecordedImages, FakeRecords,
    FakeReleases, FakeRunFiles, FakeRuntimes,
};
use container_ports::Proxies;
use file_system::Fs;
use process_env::EnvSnapshot;
use proxy_smokescreen::Smokescreen;
use test_dir::TestDir;

use super::*;

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

/// A project with the role `boxed`, which runs in a container, and the role `plain`, which runs on the host.
fn project(root: &Path) -> std::path::PathBuf {
    let project = root.join("project");
    let app = project.join(".ctxloom");
    let bundle = app.join("content/bundles/v2/project");
    let role = |runtime: &str| {
        format!("    engine: claude-code\n    profiles: [writing]\n    runtime: {runtime}\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n")
    };
    put(
        &app.join("config.yaml"),
        &format!(
            "schema_version: 10\nagents:\n  boxed:\n{}  plain:\n{}",
            role("\n      use: container-rootless"),
            role("host")
        ),
    );
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(&bundle.join("fragments/tone.md"), "TONE\n");
    project
}

fn containers(runtimes: FakeRuntimes) -> Containers {
    Containers {
        runtimes: Arc::new(runtimes),
        owners: Arc::new(FakeOwners::default()),
        project: Arc::new(FakeProject {
            folder: "/work".into(),
            devcontainer: None,
            trusted: true,
        }),
        addresses: Arc::new(FakeAddresses(vec![])),
        beacons: Arc::new(FakeBeacons::default()),
        way: WayPorts {
            proxies: Proxies::new(vec![Arc::new(Smokescreen)], "smokescreen"),
            files: Arc::new(FakeRunFiles::default()),
            releases: Arc::new(FakeReleases::default()),
            records: Arc::new(FakeRecords::default()),
            images: Arc::new(FakeRecordedImages::default()),
            settings: WaySettings::default(),
            image_prefix: "ctxloom-next-test-proxy".into(),
            base_tag: container_app::OWN_BASE_TAG.into(),
        },
    }
}

fn lacks(dir: &Path, role: &str, runtimes: FakeRuntimes, token: bool) -> Vec<String> {
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    let project = project(dir);
    std::fs::create_dir_all(dir.join("data")).unwrap();
    lacks_of(
        role,
        &project,
        (&fs, &dir.join("data"), &env),
        &containers(runtimes),
        token,
    )
}

#[test]
fn what_a_container_needs_and_is_missing_is_named_all_at_once() {
    let dir = TestDir::new("before-all");
    let said = lacks(dir.path(), "boxed", FakeRuntimes::podman(), false);
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(
        said[0].contains("claude-code") && said[0].contains("container build"),
        "{said:?}"
    );
    assert!(said[1].contains("smokescreen"), "{said:?}");
    assert!(said[2].contains("CLAUDE_CODE_OAUTH_TOKEN"), "{said:?}");
}

#[test]
fn a_role_on_the_host_or_one_that_is_not_there_is_not_this_checks_to_judge() {
    let dir = TestDir::new("before-host");
    assert!(lacks(dir.path(), "plain", FakeRuntimes::podman(), false).is_empty());
    assert!(lacks(dir.path(), "nobody", FakeRuntimes::podman(), false).is_empty());
}

#[test]
fn the_token_is_looked_for_by_the_name_the_program_gives_and_never_its_value() {
    let dir = TestDir::new("before-token");
    let said = lacks(dir.path(), "boxed", FakeRuntimes::podman(), true);
    assert_eq!(said.len(), 2, "no token is missing: {said:?}");
}
