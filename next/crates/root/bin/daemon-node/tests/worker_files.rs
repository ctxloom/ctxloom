//! The reactor `worker-files`, on real git in temporary repositories and a temporary home, and never on this repository: a worktree is made
//! and asked for twice, a directory in the way is refused and not forced, work that is not saved keeps the directory at a close, a damaged
//! record is moved aside, and the agreed text is written only where the file is still the one that was seen. And the whole way over the
//! application: a child that needs a worktree has it made, and is set up.
#![allow(
    clippy::disallowed_methods,
    reason = "a test makes repositories and reads files in a directory of its own"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::SignedDuration;
use daemon_node::new_core::{NewCore, NewCoreSettings};
use daemon_node::tree_files::TreeFiles;
use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use tree_ports::IgnoredRule;
use words_v2::domain::{Kind, Message, Place, Urgency, Waits};
use worker_app::{Ended, Files, Written};
use worker_tree::GitWorkerTrees;
use worker_v2::domain::{Change, WorkerClient, WorkerRoot};

const LIMIT: Duration = Duration::from_secs(10);

struct World {
    dir: TestDir,
    git: Runner,
    fs: Arc<dyn Fs>,
}

fn world(name: &str) -> World {
    let dir = TestDir::new(name);
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), Path::new(os::host().flavor().top())).unwrap());
    let home = dir.path().join("home");
    fs.create_dir_all(&home, Mode::DIR).unwrap();
    fs.create_dir_all(&dir.path().join("templates"), Mode::DIR)
        .unwrap();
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
        (
            "GIT_TEMPLATE_DIR".into(),
            dir.path().join("templates").into_os_string(),
        ),
        ("GIT_AUTHOR_NAME".into(), "t".into()),
        ("GIT_AUTHOR_EMAIL".into(), "t@example.invalid".into()),
        ("GIT_COMMITTER_NAME".into(), "t".into()),
        ("GIT_COMMITTER_EMAIL".into(), "t@example.invalid".into()),
    ];
    let env = Arc::new(EnvSnapshot::from_parts(
        os::Flavor::Unix,
        Ok(dir.path().to_path_buf()),
        dir.path().to_path_buf(),
        vars,
    ));
    let git = Runner::new("git", Duration::from_secs(30), env);
    World { dir, git, fs }
}

impl World {
    fn run(&self, dir: &Path, args: &[&str]) {
        self.git
            .run(&Invocation::new(Some(dir), args))
            .unwrap_or_else(|e| panic!("git {args:?}: {e:?}"));
    }

    fn put(&self, path: &Path, text: &str) {
        self.fs
            .create_dir_all(path.parent().unwrap(), Mode::DIR)
            .unwrap();
        self.fs
            .write_atomic(path, text.as_bytes(), Perms::Exact(Mode::FILE))
            .unwrap();
    }

    /// A repository with one commit holding "a.txt".
    fn project(&self) -> PathBuf {
        let p = self.dir.path().join("proj");
        self.fs.create_dir_all(&p, Mode::DIR).unwrap();
        self.run(&p, &["init", "-q", "-b", "main"]);
        self.put(&p.join("a.txt"), "a\n");
        self.run(&p, &["add", "a.txt"]);
        self.run(&p, &["commit", "-q", "-m", "first"]);
        p
    }

    fn records(&self) -> PathBuf {
        self.dir.path().join("records")
    }

    fn files(&self) -> TreeFiles {
        let records = self.records();
        TreeFiles::new(
            Arc::new(GitWorkerTrees::new(self.git.clone(), Arc::clone(&self.fs))),
            Arc::clone(&self.fs),
            self.dir.path().join("trees"),
            Arc::new(move |_: &str| records.clone()),
            IgnoredRule::default(),
        )
    }
}

#[test]
fn a_worktree_is_made_and_asked_for_again_it_is_the_same() {
    let world = world("files-made");
    let project = world.project();
    let files = world.files();
    let first = files
        .make_tree("brisk-copper-moth", &project.display().to_string(), "")
        .expect("made");
    assert!(Path::new(&first.directory).join("a.txt").exists_in(&world));
    // What a kill between the making and its record leaves: the same asked again finds it.
    let again = files
        .make_tree("brisk-copper-moth", &project.display().to_string(), "")
        .expect("found");
    assert_eq!(first, again);
}

/// `exists` through the file system of the test, since the std call is not one the lints allow.
trait ExistsIn {
    fn exists_in(&self, world: &World) -> bool;
}

impl ExistsIn for Path {
    fn exists_in(&self, world: &World) -> bool {
        world.fs.exists(self).unwrap()
    }
}

#[test]
fn a_directory_in_the_way_is_refused_and_not_forced() {
    let world = world("files-in-the-way");
    let project = world.project();
    world.put(
        &world
            .dir
            .path()
            .join("trees")
            .join("brisk-copper-moth")
            .join("mine.txt"),
        "not a worktree\n",
    );
    let refused = world
        .files()
        .make_tree("brisk-copper-moth", &project.display().to_string(), "")
        .expect_err("refused");
    assert!(
        !refused.why.is_empty() && !refused.todo.is_empty(),
        "{refused:?}"
    );
    assert!(world
        .fs
        .exists(&world.dir.path().join("trees/brisk-copper-moth/mine.txt"))
        .unwrap());
}

#[test]
fn work_that_is_not_saved_keeps_the_directory_and_saved_work_lets_it_go() {
    let world = world("files-unsaved");
    let project = world.project();
    let files = world.files();
    let tree = files
        .make_tree("brisk-copper-moth", &project.display().to_string(), "")
        .expect("made");
    let directory = PathBuf::from(&tree.directory);
    world.put(&directory.join("new.txt"), "work\n");
    let kept = files.end_tree("brisk-copper-moth", "", &tree.directory, &tree.branch);
    let Ended::Kept { keeps } = kept else {
        panic!("kept: {kept:?}");
    };
    assert!(keeps.contains("new.txt"), "{keeps}");
    assert!(world.fs.exists(&directory).unwrap(), "the directory stays");
    world.run(&directory, &["add", "-A"]);
    world.run(&directory, &["commit", "-q", "-m", "saved"]);
    assert_eq!(
        files.end_tree("brisk-copper-moth", "", &tree.directory, &tree.branch),
        Ended::Removed
    );
    assert!(!world.fs.exists(&directory).unwrap());
    // Asked twice: it is gone already, and that is said.
    assert!(matches!(
        files.end_tree("brisk-copper-moth", "", &tree.directory, &tree.branch),
        Ended::AlreadyGone
    ));
}

#[test]
fn a_damaged_record_is_moved_aside_unchanged_and_what_is_started_after_finds_none() {
    let world = world("files-aside");
    world.put(
        &world.records().join("brisk-copper-moth.1.db"),
        "this is not a database",
    );
    let files = world.files();
    let aside = files.set_aside("brisk-copper-moth").expect("moved");
    assert!(aside.contains("aside"), "{aside}");
    assert_eq!(
        world.fs.read_to_string(Path::new(&aside)).unwrap(),
        "this is not a database"
    );
    assert!(!world
        .fs
        .exists(&world.records().join("brisk-copper-moth.1.db"))
        .unwrap());
}

#[test]
fn the_agreed_text_is_written_only_where_the_file_is_still_the_one_that_was_seen() {
    let world = world("files-change");
    let dir = world.dir.path().join("proj");
    let file = dir.join("guard.md");
    world.put(&file, "old text\n");
    let id = |text: &str| -> String {
        use sha2::{Digest as _, Sha256};
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let change = Change {
        file: "guard.md".into(),
        old_id: id("old text\n"),
        new_text: "new text\n".into(),
        reason: "agreed".into(),
    };
    let files = world.files();
    let here = dir.display().to_string();
    assert_eq!(files.write_change(&here, &change), Written::Yes);
    assert_eq!(world.fs.read_to_string(&file).unwrap(), "new text\n");
    // Asked again: the file has the agreed text already, which counts as written.
    assert_eq!(files.write_change(&here, &change), Written::Yes);
    // A file that has neither the old text nor the new is left alone.
    world.put(&file, "somebody else's text\n");
    assert_eq!(files.write_change(&here, &change), Written::Changed);
    assert_eq!(
        world.fs.read_to_string(&file).unwrap(),
        "somebody else's text\n"
    );
}

// ---- the whole way over the application

struct Fake;

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        Ok(Admission {
            program: "claude".into(),
            model: "haiku".into(),
            effort: String::new(),
            permissions: String::new(),
            guidance: vec![],
            commands: vec![],
            skills: vec![],
            hooks: vec![],
            denied: vec![],
            servers: vec![],
            place: Place::default(),
            waits: Waits {
                start: 120,
                stop: 10,
                settle: 60,
                first_retry: 5,
                longest_retry: 300,
                give_up_after: 3600,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
            trusted: false,
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_needs_a_worktree_has_it_made_and_is_set_up() {
    let world = world("files-flow");
    let project = world.project();
    let next = std::sync::atomic::AtomicU8::new(1);
    let home = world.dir.path().to_owned();
    let clock = worker_test_support::SharedClock::open(&home).expect("a clock");
    clock
        .set(worker_ports::At::from_unix(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time"),
        ))
        .expect("the clock is set");
    let core = NewCore::start(NewCoreSettings {
        file: home.join("sessions.db"),
        doors: home.join("session-doors"),
        fs: Arc::clone(&world.fs),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: Arc::new(Fake),
        clock: Arc::new(clock),
        moments: Arc::new(worker_test_support::TestMoments::open(&home).expect("moments")),
        files: Arc::new(world.files()),
        held_retry: Backoff {
            initial: SignedDuration::from_millis(50),
            multiplier: 1.6,
            max: SignedDuration::from_millis(200),
            jitter: 0.0,
        },
    })
    .await
    .expect("the new core");
    WorkerClient::new(core.app())
        .open_worker(WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(
            "brisk-copper-moth",
        ))))
        .name("brisk-copper-moth".to_owned())
        .kind(Kind::Child)
        .role("default".to_owned())
        .orchestrator("amber-quiet-heron".to_owned())
        .orchestrator_in_container(false)
        .project(project.display().to_string())
        .title(String::new())
        .message(Message {
            id: "m1".into(),
            text: "check the tests".into(),
            urgency: Urgency::Wake,
            from: "amber-quiet-heron".into(),
            accepted: angzarr_embedded::Timestamp::constant(1, 0),
            may_wake: true,
        })
        .has_message(true)
        .directory(String::new())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send(Uuid::from_bytes([1; 16]), LIMIT)
        .await
        .expect("opened");
    // The worktree is wanted, made by the reactor, recorded; the session follows; the list says the worker is set up.
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.state == "set up"))
        .await
        .expect("the workers");
    assert!(world
        .fs
        .exists(&world.dir.path().join("trees/brisk-copper-moth/a.txt"))
        .unwrap());
    core.shutdown(Duration::ZERO).await;
}

/// The daemon ends while the worktree is made and not yet recorded (the moment is held there), and is started again on the same file: what
/// it recorded and had not handled is handled, the reactor asks again, finds the tree it made, and the worker has one worktree and one record
/// of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_ends_between_making_a_worktree_and_recording_it_finds_it_when_it_is_back() {
    let world = world("files-killed");
    let project = world.project();
    let home = world.dir.path().to_owned();
    let clock = worker_test_support::SharedClock::open(&home).expect("a clock");
    clock
        .set(worker_ports::At::from_unix(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time"),
        ))
        .expect("the clock is set");
    let moments = worker_test_support::TestMoments::open(&home).expect("moments");
    moments
        .hold(daemon_node::new_core::WORKTREE_MADE.name())
        .expect("held");
    let settings = || {
        let next = std::sync::atomic::AtomicU8::new(1);
        NewCoreSettings {
            file: home.join("sessions.db"),
            doors: home.join("session-doors"),
            fs: Arc::clone(&world.fs),
            entropy: Arc::new(move || {
                Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])
            }),
            making: Arc::new(Fake),
            clock: Arc::new(worker_test_support::SharedClock::open(&home).expect("a clock")),
            moments: Arc::new(worker_test_support::TestMoments::open(&home).expect("moments")),
            files: Arc::new(world.files()),
            held_retry: Backoff {
                initial: SignedDuration::from_millis(50),
                multiplier: 1.6,
                max: SignedDuration::from_millis(200),
                jitter: 0.0,
            },
        }
    };
    let core = NewCore::start(settings()).await.expect("the new core");
    WorkerClient::new(core.app())
        .open_worker(WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(
            "brisk-copper-moth",
        ))))
        .name("brisk-copper-moth".to_owned())
        .kind(Kind::Child)
        .role("default".to_owned())
        .orchestrator("amber-quiet-heron".to_owned())
        .orchestrator_in_container(false)
        .project(project.display().to_string())
        .title(String::new())
        .message(Message {
            id: "m1".into(),
            text: "check the tests".into(),
            urgency: Urgency::Wake,
            from: "amber-quiet-heron".into(),
            accepted: angzarr_embedded::Timestamp::constant(1, 0),
            may_wake: true,
        })
        .has_message(true)
        .directory(String::new())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send(Uuid::from_bytes([1; 16]), LIMIT)
        .await
        .expect("opened");
    // The reactor has made the tree and waits at the moment, before it says so.
    let held = {
        let moments = worker_test_support::TestMoments::open(&home).expect("moments");
        tokio::task::spawn_blocking(move || {
            moments
                .wait_held(daemon_node::new_core::WORKTREE_MADE.name(), 1)
                .expect("held")
        })
    };
    held.await.expect("held");
    assert!(world
        .fs
        .exists(&world.dir.path().join("trees/brisk-copper-moth/a.txt"))
        .unwrap());
    core.shutdown(Duration::ZERO).await;
    moments
        .release(daemon_node::new_core::WORKTREE_MADE.name())
        .expect("released");
    let core = NewCore::start(settings()).await.expect("started again");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.state == "set up"))
        .await
        .expect("the workers");
    let cover = angzarr_embedded::v1::Cover {
        aggregate: "worker".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::worker_root(
            "brisk-copper-moth",
        ))),
        edition: None,
    };
    let made = core
        .app()
        .events(&cover)
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter(|a| a.type_url.ends_with("WorktreeMade"))
        .count();
    assert_eq!(made, 1, "recorded once");
    core.shutdown(Duration::ZERO).await;
}
