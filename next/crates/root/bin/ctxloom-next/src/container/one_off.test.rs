//! What a box is given of the machine: by name, from the command's environment, and what ctxloom gives it, which wins; the home and the
//! companions' programs it has. Over fake runtimes and a real git of a temporary project.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use container_app::{Containers, WayPorts, WaySettings};
use container_ports::fakes::{
    FakeAddresses, FakeOwners, FakeProject, FakeRecordedImages, FakeRecords, FakeReleases,
    FakeRunFiles, FakeRuntimes,
};
use container_ports::{Proxies, Runtime};
use engine_ports::TurnCommand;
use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::{IgnoredRule, WorkerSite};

use super::OneOffBox;

struct Rig {
    root: TestDir,
    start: OneOffBox,
}

fn rig() -> Rig {
    let root = TestDir::new("one-off-box");
    let os = os::host();
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os, Path::new(os::host().flavor().top())).unwrap());
    let home = root.path().join("home");
    fs.create_dir_all(&home, Mode::DIR).unwrap();
    let process = EnvSnapshot::from_process();
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        (
            "PATH".into(),
            process.var("PATH").unwrap_or_default().to_os_string(),
        ),
        ("HOME".into(), home.into_os_string()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_CONFIG_SYSTEM".into(), "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
    ];
    let env = Arc::new(EnvSnapshot::from_parts(
        os::Flavor::Unix,
        Ok(root.path().to_path_buf()),
        root.path().to_path_buf(),
        vars,
    ));
    let git = Runner::new("git", Duration::from_secs(30), env);
    let project = root.path().join("proj");
    fs.create_dir_all(&project, Mode::DIR).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Ada Lovelace"],
        vec!["config", "user.email", "ada@example.invalid"],
    ] {
        git.run(&Invocation::new(Some(&project), &args)).unwrap();
    }
    fs.write_atomic(&project.join("a"), b"a", Perms::Exact(Mode::FILE))
        .unwrap();
    let trees: Arc<dyn tree_ports::WorkerTrees + Send + Sync> =
        Arc::new(worker_tree::GitWorkerTrees::new(git.clone(), fs.clone()));
    let containers = Containers {
        runtimes: Arc::new(FakeRuntimes::podman()),
        owners: Arc::new(FakeOwners::default()),
        project: Arc::new(FakeProject {
            folder: project.clone(),
            devcontainer: None,
            trusted: true,
        }),
        addresses: Arc::new(FakeAddresses(vec![])),
        way: WayPorts {
            proxies: Proxies::new(vec![], "none"),
            files: Arc::new(FakeRunFiles::default()),
            releases: Arc::new(FakeReleases::default()),
            records: Arc::new(FakeRecords::default()),
            images: Arc::new(FakeRecordedImages::default()),
            image_prefix: "p".to_owned(),
            base_tag: "b".to_owned(),
            settings: WaySettings::default(),
        },
    };
    let runtime = containers.runtimes.open(Runtime::Podman);
    let start = OneOffBox::new(
        Arc::new(containers),
        runtime,
        "sha256:image".to_owned(),
        (fs, trees, git),
        (
            WorkerSite {
                worker: "swift-otter".to_owned(),
                orchestrator_dir: project,
                trees_dir: root.path().join("trees"),
            },
            IgnoredRule::default(),
        ),
        root.path().join("agent-home"),
        vec![("taskloom".to_owned(), PathBuf::from("/opt/bin/taskloom"))],
    )
    .expect("a start");
    Rig { root, start }
}

fn command() -> TurnCommand {
    let mut command = TurnCommand::new("claude");
    command.env = BTreeMap::from([
        (
            "CLAUDE_CODE_OAUTH_TOKEN".to_owned(),
            "token-by-name".to_owned(),
        ),
        ("HOME".to_owned(), "/agent/home".to_owned()),
        ("ROLE_VARIABLE".to_owned(), "from-the-role".to_owned()),
        ("PATH".to_owned(), "/host/bin".to_owned()),
        ("CTXLOOM_DOOR".to_owned(), "/host/door".to_owned()),
        ("HTTPS_PROXY".to_owned(), "http://outside:1".to_owned()),
    ]);
    command
}

fn value<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

#[test]
fn the_box_is_lent_the_login_and_what_the_role_names_and_nothing_of_the_machine_s_own() {
    let rig = rig();
    let env = rig.start.environment(
        &command(),
        "http://10.9.0.2:4750",
        vec![("GIT_CONFIG_COUNT".to_owned(), "1".to_owned())],
    );
    assert_eq!(
        value(&env, "CLAUDE_CODE_OAUTH_TOKEN"),
        Some("token-by-name")
    );
    assert_eq!(value(&env, "ROLE_VARIABLE"), Some("from-the-role"));
    assert_eq!(value(&env, "HOME"), Some("/agent/home"));
    // The machine's path and ctxloom's door are not in it.
    assert_eq!(value(&env, "PATH"), None);
    assert_eq!(value(&env, "CTXLOOM_DOOR"), None);
    assert_eq!(value(&env, "GIT_CONFIG_COUNT"), Some("1"));
}

#[test]
fn what_ctxloom_gives_wins_over_the_same_name_and_is_there_once() {
    let rig = rig();
    let env = rig
        .start
        .environment(&command(), "http://10.9.0.2:4750", Vec::new());
    for name in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
        assert_eq!(value(&env, name), Some("http://10.9.0.2:4750"), "{name}");
        assert_eq!(env.iter().filter(|(n, _)| n == name).count(), 1, "{name}");
    }
}

#[test]
fn commits_inside_are_made_with_the_name_and_the_e_mail_of_the_project() {
    let rig = rig();
    let env = rig.start.environment(&command(), "http://p:1", Vec::new());
    for who in ["GIT_AUTHOR", "GIT_COMMITTER"] {
        assert_eq!(value(&env, &format!("{who}_NAME")), Some("Ada Lovelace"));
        assert_eq!(
            value(&env, &format!("{who}_EMAIL")),
            Some("ada@example.invalid")
        );
    }
}

#[test]
fn the_home_is_writable_and_the_companions_programs_are_read_only_where_the_box_finds_them() {
    let rig = rig();
    let mounts = rig.start.more_mounts();
    let home = rig.root.path().join("agent-home");
    let of_home = mounts.iter().find(|m| m.inside == home).expect("a home");
    assert!(of_home.write);
    let program = mounts
        .iter()
        .find(|m| m.inside == Path::new("/usr/local/bin/taskloom"))
        .expect("a program");
    assert!(!program.write);
    assert_eq!(program.outside, PathBuf::from("/opt/bin/taskloom"));
}

#[test]
fn the_start_names_the_role_the_runtime_the_login_and_the_way_out_and_a_path_under_the_home_is_told_with_a_tilde(
) {
    let mut rig = rig();
    rig.start.role = "developer-container".to_owned();
    assert_eq!(
        rig.start.header(),
        "developer-container: podman, plan token, whole internet"
    );
    rig.start.user_home = Some(PathBuf::from("/home/ada"));
    assert_eq!(
        rig.start.told("kept: branch ctxloom/swift-otter in /home/ada/.ctxloom-next/trees/swift-otter, 1 commit"),
        "kept: branch ctxloom/swift-otter in ~/.ctxloom-next/trees/swift-otter, 1 commit"
    );
    assert_eq!(rig.start.told("in /elsewhere/x"), "in /elsewhere/x");
}
