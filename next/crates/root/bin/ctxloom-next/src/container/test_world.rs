//! A real project in a temporary directory, a temporary HOME and no user configuration, and the tree and the box's own repository that
//! a request makes beside it: what the tests of the repository and of the bring-in stand on.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests plant files and read directories as the box could, with the system's own calls"
)]

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use tree_ports::WorkerSite;

use super::tree::OneOffTree;

pub(super) struct World {
    pub root: TestDir,
    pub git: Runner,
    pub fs: Arc<dyn Fs>,
    pub trees: worker_tree::GitWorkerTrees,
}

pub(super) fn world() -> World {
    world_with_global(None)
}

/// The same, with a file of the person's own settings of git that new repositories are made under.
pub(super) fn world_with_global(global: Option<&str>) -> World {
    world_of(global, None)
}

/// The same, with a git that is older than 2.45: one that knows no `--ref-format` (it answers as git does to an option it has not got,
/// and is otherwise the git of the machine). The directory that holds it, which the test keeps for as long as it uses the git, is the first
/// of the second box's search path as well.
pub(super) fn world_with_old_git() -> (World, TestDir) {
    let dir = TestDir::new("old-git");
    let real = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join("git"))
        .find(|p| p.is_file())
        .expect("a git on the path");
    let stub = dir.path().join("git");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in --ref-format*) echo \"error: unknown option \\`ref-format'\" >&2; exit 129;; esac; done\nexec {} \"$@\"\n",
            real.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&stub, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    (world_of(None, Some(stub)), dir)
}

fn world_of(global: Option<&str>, program: Option<PathBuf>) -> World {
    let root = TestDir::new("box-repository");
    let os = os::host();
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os, Path::new(os::host().flavor().top())).unwrap());
    let home = root.path().join("home");
    fs.create_dir_all(&home, Mode::DIR).unwrap();
    let process = EnvSnapshot::from_process();
    let path = process.var("PATH").unwrap_or_default().to_os_string();
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("PATH".into(), path),
        ("HOME".into(), home.into_os_string()),
        (
            "GIT_CONFIG_GLOBAL".into(),
            global.map_or_else(
                || "/dev/null".into(),
                |text| {
                    let at = root.path().join("global-gitconfig");
                    std::fs::write(&at, text).unwrap();
                    at.into_os_string()
                },
            ),
        ),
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
    let git = Runner::new(
        program.unwrap_or_else(|| PathBuf::from("git")),
        Duration::from_secs(30),
        env,
    );
    let trees = worker_tree::GitWorkerTrees::new(git.clone(), fs.clone());
    World {
        root,
        git,
        fs,
        trees,
    }
}

impl World {
    pub fn run(&self, dir: &Path, args: &[&str]) -> String {
        match self.git.run(&Invocation::new(Some(dir), args)) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_string(),
            Err(e) => panic!("git {args:?} in {}: {e:?}", dir.display()),
        }
    }

    /// Git as the box runs it: the repository is the git directory, the tree is its worktree.
    pub fn inside(&self, tree: &OneOffTree, args: &[&str]) -> String {
        let extra: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
            ("GIT_DIR".into(), tree.repository().path().into_os_string()),
            ("GIT_WORK_TREE".into(), tree.folder().as_os_str().to_owned()),
        ];
        let invocation = Invocation {
            extra_env: &extra,
            ..Invocation::new(Some(tree.folder()), args)
        };
        match self.git.run(&invocation) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_string(),
            Err(e) => panic!("git {args:?} inside: {e:?}"),
        }
    }

    pub fn put(&self, path: &Path, text: &str) {
        self.fs
            .create_dir_all(path.parent().unwrap(), Mode::DIR)
            .unwrap();
        self.fs
            .write_atomic(path, text.as_bytes(), Perms::Exact(Mode::FILE))
            .unwrap();
    }

    /// A project with two commits, a branch, a tag, an annotated tag and a stash entry of the person's.
    pub fn project(&self, extra: &[&str]) -> PathBuf {
        let p = self.root.path().join("proj");
        self.fs.create_dir_all(&p, Mode::DIR).unwrap();
        let mut init = vec!["init", "-q", "-b", "main"];
        init.extend(extra);
        self.run(&p, &init);
        self.run(&p, &["config", "user.name", "Ada Lovelace"]);
        self.run(&p, &["config", "user.email", "ada@example.invalid"]);
        self.put(&p.join("a.txt"), "a\n");
        self.run(&p, &["add", "."]);
        self.run(&p, &["commit", "-q", "-m", "first"]);
        self.run(&p, &["branch", "old"]);
        self.run(&p, &["tag", "light"]);
        self.run(&p, &["tag", "-a", "-m", "annotated", "heavy"]);
        self.put(&p.join("b.txt"), "b\n");
        self.run(&p, &["add", "."]);
        self.run(&p, &["commit", "-q", "-m", "second"]);
        self.put(&p.join("b.txt"), "changed\n");
        self.run(&p, &["stash", "-q"]);
        p
    }

    pub fn site(&self, project: &Path) -> WorkerSite {
        WorkerSite {
            worker: "swift-otter".to_owned(),
            orchestrator_dir: project.to_path_buf(),
            trees_dir: self.root.path().join("data").join("trees"),
        }
    }

    pub fn make(&self, project: &Path) -> OneOffTree {
        OneOffTree::make(&self.trees, &self.fs, &self.git, &self.site(project))
            .expect("a tree for the request")
    }
}

/// What a mode of the second box says on its output in place of what it wrote.
pub(super) type Overrides = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// A second box that runs its command on this machine, in a repository that ctxloom made in the test (so that nothing of an agent
/// runs here), and writes what the command wrote; a test can put other bytes in its place.
pub(super) fn host_second_box(
    fake: &container_ports::fakes::FakeRuntime,
    scratch: PathBuf,
    says: Overrides,
) {
    host_second_box_on(fake, scratch, says, "/usr/bin:/bin".to_owned());
}

/// The same, with the search path of the box's own commands given.
pub(super) fn host_second_box_on(
    fake: &container_ports::fakes::FakeRuntime,
    scratch: PathBuf,
    says: Overrides,
    path: String,
) {
    // What the box keeps in its scratch (a private place in a box) is kept in a place of the test's own.
    std::fs::create_dir_all(&scratch).unwrap();
    fake.state().on_stream = Some(Box::new(move |run, sink| {
        let mode = run.command[4].clone();
        let mut child = Command::new(&run.command[0])
            .args(&run.command[1..])
            .env_clear()
            .env("PATH", &path)
            .env("TMPDIR", &scratch)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the box's command");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&run.input)
            .expect("its input");
        let out = child.wait_with_output().expect("its end");
        let bytes = says
            .lock()
            .unwrap()
            .get(&mode)
            .cloned()
            .unwrap_or(out.stdout);
        sink.write_all(&bytes).expect("the sink");
        Ok(container_ports::StreamOutcome {
            exit: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            bytes: bytes.len() as u64,
            cut: None,
        })
    }));
}
