//! What a killed request left is cleared by the next start by its label and by whether its owner lives; a living request's is never
//! touched. Real git in a temporary project, fake runtime and owners.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use container_app::{Containers, WayPorts, WaySettings};
use container_ports::fakes::{
    leftover_container, leftover_network, FakeAddresses, FakeOwners, FakeProject,
    FakeRecordedImages, FakeRecords, FakeReleases, FakeRunFiles, FakeRuntime, FakeRuntimes,
};
use container_ports::{Proxies, Runtime};
use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::{IgnoredRule, WorkerSite, WorkerTrees};

use super::{record_path, write, Clearing};
use crate::container::tree::OneOffTree;

struct Rig {
    root: TestDir,
    fs: Arc<dyn Fs>,
    git: Runner,
    trees: Arc<dyn WorkerTrees + Send + Sync>,
    owners: Arc<FakeOwners>,
    runtime: Arc<FakeRuntime>,
    containers: Containers,
    project: PathBuf,
}

fn rig() -> Rig {
    let root = TestDir::new("left");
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
        ("GIT_AUTHOR_NAME".into(), "t".into()),
        ("GIT_AUTHOR_EMAIL".into(), "t@example.invalid".into()),
        ("GIT_COMMITTER_NAME".into(), "t".into()),
        ("GIT_COMMITTER_EMAIL".into(), "t@example.invalid".into()),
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
    git.run(&Invocation::new(
        Some(&project),
        &["init", "-q", "-b", "main"],
    ))
    .unwrap();
    fs.write_atomic(&project.join("a"), b"a", Perms::Exact(Mode::FILE))
        .unwrap();
    for args in [vec!["add", "."], vec!["commit", "-q", "-m", "first"]] {
        git.run(&Invocation::new(Some(&project), &args)).unwrap();
    }
    let trees: Arc<dyn WorkerTrees + Send + Sync> =
        Arc::new(worker_tree::GitWorkerTrees::new(git.clone(), fs.clone()));
    let owners = Arc::new(FakeOwners::default());
    let runtimes = Arc::new(FakeRuntimes::podman());
    let runtime = runtimes.fake(Runtime::Podman);
    let containers = Containers {
        runtimes,
        owners: owners.clone(),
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
    Rig {
        root,
        fs,
        git,
        trees,
        owners,
        runtime,
        containers,
        project,
    }
}

impl Rig {
    fn trees_dir(&self) -> PathBuf {
        self.root.path().join("trees")
    }

    /// A request of `owner` as a killed one leaves it: a tree, a home, its record, and a box and a network that carry its label.
    fn killed(&self, owner: &str, name: &str) -> (OneOffTree, PathBuf) {
        let site = WorkerSite {
            worker: name.to_owned(),
            orchestrator_dir: self.project.clone(),
            trees_dir: self.trees_dir(),
        };
        let tree = OneOffTree::make(&*self.trees, &self.fs, &self.git, &site).unwrap();
        let home = self.root.path().join(format!("home-of-{owner}"));
        self.fs.create_dir_all(&home, Mode::DIR).unwrap();
        write(&self.fs, &self.trees_dir(), owner, &home, Some(&tree)).unwrap();
        let mut state = self.runtime.state();
        state.leftovers.push(leftover_container(owner));
        state.leftovers.push(leftover_network(owner));
        (tree, home)
    }

    fn clear(&self) -> Vec<String> {
        let rule = IgnoredRule::default();
        Clearing {
            containers: &self.containers,
            runtime: &*self.runtime,
            fs: &self.fs,
            trees: &*self.trees,
            git: &self.git,
            rule: &rule,
            trees_dir: &self.trees_dir(),
        }
        .clear()
    }

    fn branches(&self) -> String {
        let ran = self
            .git
            .run(&Invocation::new(
                Some(&self.project),
                &["branch", "--list", "ctxloom/*"],
            ))
            .unwrap();
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    }
}

#[test]
fn a_killed_request_with_nothing_changed_is_cleared_whole_and_a_living_one_is_not_touched() {
    let rig = rig();
    let (_dead_tree, dead_home) = rig.killed("dead", "swift-otter");
    let (living_tree, living_home) = rig.killed("living", "calm-heron");
    rig.owners.gone.lock().unwrap().insert("dead".to_owned());

    let said = rig.clear();

    // The dead one's box and network, its tree with its branch, its home and its record are gone.
    assert!(said.iter().any(|l| l.contains("cleared")), "{said:?}");
    assert!(!rig.fs.exists(&rig.trees_dir().join("swift-otter")).unwrap());
    assert!(!rig.fs.exists(&dead_home).unwrap());
    assert!(!rig
        .fs
        .exists(&record_path(&rig.trees_dir(), "dead"))
        .unwrap());
    assert!(
        !rig.branches().contains("swift-otter"),
        "{}",
        rig.branches()
    );
    let left: Vec<String> = rig
        .runtime
        .state()
        .leftovers
        .iter()
        .map(|t| t.owner.clone())
        .collect();
    assert_eq!(left, ["living", "living"]);
    // The living one's tree, branch, home and record are as they were.
    assert!(rig.fs.exists(living_tree.work_dir()).unwrap());
    assert!(rig.fs.exists(&living_home).unwrap());
    assert!(rig
        .fs
        .exists(&record_path(&rig.trees_dir(), "living"))
        .unwrap());
    assert!(rig.branches().contains("calm-heron"), "{}", rig.branches());
}

#[test]
fn a_killed_request_that_committed_keeps_its_tree_and_branch_and_the_next_start_names_them() {
    let rig = rig();
    let (tree, home) = rig.killed("dead", "swift-otter");
    rig.owners.gone.lock().unwrap().insert("dead".to_owned());
    rig.fs
        .write_atomic(&tree.work_dir().join("b"), b"b", Perms::Exact(Mode::FILE))
        .unwrap();
    for args in [vec!["add", "b"], vec!["commit", "-q", "-m", "second"]] {
        rig.git
            .run(&Invocation::new(Some(tree.work_dir()), &args))
            .unwrap();
    }

    let said = rig.clear();

    assert!(
        said.iter()
            .any(|l| l.contains("kept: branch ctxloom/swift-otter") && l.contains("1 commit")),
        "{said:?}"
    );
    assert!(
        rig.fs.exists(tree.work_dir()).unwrap(),
        "nothing committed is lost"
    );
    assert!(rig.branches().contains("swift-otter"));
    assert!(!rig.fs.exists(&home).unwrap());
    assert!(!rig
        .fs
        .exists(&record_path(&rig.trees_dir(), "dead"))
        .unwrap());
    // A later start does not name it again.
    assert!(rig.clear().iter().all(|l| !l.contains("swift-otter")));
}

#[test]
fn what_another_data_directory_made_is_not_cleared_though_no_lock_here_says_it_lives() {
    let rig = rig();
    let (tree, home) = rig.killed("theirs", "swift-otter");
    rig.owners.gone.lock().unwrap().insert("theirs".to_owned());
    rig.owners
        .foreign
        .lock()
        .unwrap()
        .insert("theirs".to_owned());

    rig.clear();

    assert!(rig.fs.exists(tree.work_dir()).unwrap());
    assert!(rig.fs.exists(&home).unwrap());
    assert_eq!(rig.runtime.state().leftovers.len(), 2);
}
