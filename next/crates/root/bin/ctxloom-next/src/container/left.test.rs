//! What a killed request left is cleared by the next start by its label and by whether its owner lives; a living request's is never
//! touched. Real git in a temporary project, fake runtime and owners.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use container_app::{Containers, WayPorts, WaySettings};
use container_ports::fakes::{
    leftover_container, leftover_network, FakeAddresses, FakeOwners, FakeProject,
    FakeRecordedImages, FakeReleases, FakeRunFiles, FakeRuntime, FakeRuntimes,
};
use container_ports::{Proxies, Runtime};
use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::{IgnoredRule, WorkerSite, WorkerTrees};

use super::{record_path, write, Clearing};
use crate::container::test_world::host_second_box;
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
    host_second_box(&runtime, root.path().join("scratch"), Arc::default());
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
        tree.repository()
            .write_record(&self.fs, &tree.record(owner, "sha256:image"))
            .unwrap();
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
            owner: "cleaner",
        }
        .clear()
    }

    /// A commit inside the box, in the box's own repository: the project has nothing of it until it is brought in.
    fn commit_inside(&self, tree: &OneOffTree, name: &str) {
        self.fs
            .write_atomic(
                &tree.work_dir().join(name),
                name.as_bytes(),
                Perms::Exact(Mode::FILE),
            )
            .unwrap();
        let extra: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
            ("GIT_DIR".into(), tree.repository().path().into_os_string()),
            ("GIT_WORK_TREE".into(), tree.folder().as_os_str().to_owned()),
        ];
        for args in [vec!["add", name], vec!["commit", "-q", "-m", name]] {
            self.git
                .run(&Invocation {
                    extra_env: &extra,
                    ..Invocation::new(Some(tree.work_dir()), &args)
                })
                .unwrap();
        }
    }

    fn boxes_left(&self) -> usize {
        self.fs
            .read_dir(&crate::container::repository::boxes_dir(&self.trees_dir()))
            .map_or(0, |entries| entries.len())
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
    rig.commit_inside(&tree, "b");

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

/// What the box committed comes in at the next start, before the tree is judged: the branch has it, the repository and the ref of ours
/// go, and the record goes with them.
#[test]
fn the_next_start_brings_in_what_a_killed_request_committed_and_its_repository_goes() {
    let rig = rig();
    let (tree, _home) = rig.killed("dead", "swift-otter");
    rig.owners.gone.lock().unwrap().insert("dead".to_owned());
    rig.commit_inside(&tree, "b");
    assert_eq!(rig.branches(), "+ ctxloom/swift-otter");
    let said = rig.clear();
    assert!(
        said.iter().any(|l| l.contains("1 commit")),
        "the tree is judged with what came in: {said:?}"
    );
    assert_eq!(
        rig.git
            .run(&Invocation::new(
                Some(&rig.project),
                &["show", "ctxloom/swift-otter:b"]
            ))
            .map(|r| String::from_utf8_lossy(&r.stdout).into_owned())
            .unwrap(),
        "b"
    );
    assert_eq!(
        rig.boxes_left(),
        0,
        "the repository and its record are gone"
    );
    let refs = rig
        .git
        .run(&Invocation::new(
            Some(&rig.project),
            &["for-each-ref", "refs/ctxloom/"],
        ))
        .unwrap();
    assert!(refs.stdout.is_empty(), "the ref of ours is gone");
}

/// A repository that cannot be read (the image is gone, the runtime does not answer) stays with its tree, is named with the reason, and
/// the next start tries again and brings it in.
#[test]
fn a_repository_that_cannot_be_read_stays_with_the_tree_is_named_and_the_next_start_tries_again() {
    let rig = rig();
    let (tree, _home) = rig.killed("dead", "swift-otter");
    rig.owners.gone.lock().unwrap().insert("dead".to_owned());
    rig.commit_inside(&tree, "b");
    let working = rig.runtime.state().on_stream.take();
    rig.runtime.state().on_stream = Some(Box::new(|_, _| {
        Err(container_ports::RuntimeError::Refused {
            runtime: "podman".to_owned(),
            asked: "make a box".to_owned(),
            last: "Error: no such image".to_owned(),
        })
    }));
    let said = rig.clear();
    let repository = tree.repository().path().display().to_string();
    assert!(
        said.iter()
            .any(|l| l.contains(&repository) && l.contains("no such image")),
        "names where it is and why: {said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("kept: branch ctxloom/swift-otter")),
        "the tree stays with it: {said:?}"
    );
    assert!(rig.fs.exists(&tree.repository().path()).unwrap());
    assert!(rig.fs.exists(tree.work_dir()).unwrap());
    assert!(
        rig.branches().contains("swift-otter"),
        "the branch is not deleted: {}",
        rig.branches()
    );
    // The image is there again.
    rig.runtime.state().on_stream = working;
    // A later start with no one holding it: the owner of the killed request is gone still.
    let said = rig.clear();
    assert!(
        said.iter().all(|l| !l.contains("no such image")),
        "{said:?}"
    );
    assert_eq!(rig.boxes_left(), 0);
    assert_eq!(
        rig.git
            .run(&Invocation::new(
                Some(&rig.project),
                &["show", "ctxloom/swift-otter:b"]
            ))
            .map(|r| String::from_utf8_lossy(&r.stdout).into_owned())
            .unwrap(),
        "b"
    );
}

/// A request that lives keeps its repository: the next start of another command does not read it, and neither does it read one of
/// another data directory.
#[test]
fn a_living_requests_repository_and_another_data_directorys_are_not_read() {
    let rig = rig();
    let (living, _) = rig.killed("living", "calm-heron");
    rig.commit_inside(&living, "l");
    let (theirs, _) = rig.killed("theirs", "brisk-moth");
    rig.commit_inside(&theirs, "t");
    rig.owners.gone.lock().unwrap().insert("theirs".to_owned());
    rig.owners
        .foreign
        .lock()
        .unwrap()
        .insert("theirs".to_owned());
    rig.clear();
    assert!(
        rig.runtime.state().streams.is_empty(),
        "no second box was made"
    );
    assert!(rig.fs.exists(&living.repository().path()).unwrap());
    assert!(rig.fs.exists(&theirs.repository().path()).unwrap());
}

/// A repository whose lock another command holds is not read by this one, and is named.
#[test]
fn a_repository_that_another_command_is_bringing_in_is_left_to_it() {
    use os::LockKind;
    let rig = rig();
    let (tree, _) = rig.killed("dead", "swift-otter");
    rig.owners.gone.lock().unwrap().insert("dead".to_owned());
    rig.commit_inside(&tree, "b");
    let lock = rig
        .fs
        .open(
            &tree.repository().dir().join("bring.lock"),
            file_system::Open::Create(Mode::PRIVATE_FILE),
        )
        .unwrap();
    assert!(rig.fs.os().try_lock(&lock, LockKind::Exclusive).unwrap());
    let said = rig.clear();
    assert!(
        said.iter().any(|l| l.contains("another command")),
        "{said:?}"
    );
    assert!(rig.runtime.state().streams.is_empty());
    assert!(rig.fs.exists(&tree.repository().path()).unwrap());
}
