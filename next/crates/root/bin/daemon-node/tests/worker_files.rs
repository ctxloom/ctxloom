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

    fn git_out(&self, dir: &Path, args: &[&str]) -> String {
        let ran = self
            .git
            .run(&Invocation::new(Some(dir), args))
            .unwrap_or_else(|e| panic!("git {args:?}: {e:?}"));
        String::from_utf8_lossy(&ran.stdout).into_owned()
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
        self.dir.path().join("data/workers/brisk-copper-moth/runs")
    }

    fn places(&self) -> worker_host::Places {
        worker_host::Places::at(self.dir.path().join("data")).expect("places")
    }

    fn files(&self) -> TreeFiles {
        TreeFiles::new(
            Arc::new(GitWorkerTrees::new(self.git.clone(), Arc::clone(&self.fs))),
            Arc::clone(&self.fs),
            self.dir.path().join("trees"),
            worker_host::aside::setter(Arc::clone(&self.fs), self.places()),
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
fn the_file_that_is_named_is_moved_aside_unchanged_and_nothing_else() {
    let world = world("files-aside");
    let damaged = world.records().join("brisk-copper-moth.2.1.db");
    let healthy = world.records().join("brisk-copper-moth.1.1.db");
    world.put(&damaged, "this is not a database");
    world.put(&healthy, "SQLite format 3\0 healthy");
    let aside = world
        .files()
        .set_aside(
            "brisk-copper-moth",
            "brisk-copper-moth.2",
            &damaged.display().to_string(),
        )
        .expect("moved");
    assert!(aside.contains("set-aside"), "{aside}");
    assert_eq!(
        world.fs.read_to_string(Path::new(&aside)).unwrap(),
        "this is not a database"
    );
    assert!(!world.fs.exists(&damaged).unwrap());
    assert!(
        world.fs.exists(&healthy).unwrap(),
        "a healthy record is not the damaged one"
    );
}

#[test]
fn a_repeat_of_setting_aside_says_where_it_lies_and_never_moves_a_healthy_record() {
    let world = world("files-aside-twice");
    let damaged = world.records().join("brisk-copper-moth.1.db");
    let healthy = world.records().join("brisk-copper-moth.2.db");
    world.put(&damaged, "this is not a database");
    world.put(&healthy, "SQLite format 3\0 healthy");
    let files = world.files();
    let file = damaged.display().to_string();
    let first = files
        .set_aside("brisk-copper-moth", "brisk-copper-moth.1", &file)
        .expect("moved");
    // The daemon was killed after the move and before the fact: the same is asked again, and says where the file lies.
    let again = files
        .set_aside("brisk-copper-moth", "brisk-copper-moth.1", &file)
        .expect("found");
    assert_eq!(first, again);
    assert!(world.fs.exists(&healthy).unwrap());
}

#[test]
fn a_record_is_not_moved_while_a_runner_of_the_worker_holds_its_lock_and_the_reason_is_told() {
    use worker_ports::RunnerLock as _;
    let world = world("files-aside-held");
    let damaged = world.records().join("brisk-copper-moth.1.db");
    world.put(&damaged, "this is not a database");
    let locks = worker_host::FileLocks::new(world.places(), Arc::clone(&world.fs));
    let _runner = locks
        // The lock that a runner holds is the one of its session's place, as the runner of the run takes it.
        .take(&daemon_node::held::place_of("brisk-copper-moth.1"))
        .expect("the lock");
    let why = world
        .files()
        .set_aside(
            "brisk-copper-moth",
            "brisk-copper-moth.1",
            &damaged.display().to_string(),
        )
        .expect_err("not moved");
    assert!(why.contains("lock"), "{why}");
    assert!(world.fs.exists(&damaged).unwrap());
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
        file: file.display().to_string(),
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
            ways: Vec::new(),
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
                ask: 60,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
            trusted: false,
            leave_out: vec![],
            library_home: String::new(),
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
        runner_wait: Duration::from_secs(30),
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
            place: 0,
        })
        .has_message(true)
        .directory(String::new())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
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
#[allow(clippy::too_many_lines, reason = "one flow, told step by step")]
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
            runner_wait: Duration::from_secs(30),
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
            place: 0,
        })
        .has_message(true)
        .directory(String::new())
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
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

/// A record that cannot be moved is told with its reason, as a fact, and does not stop the worker's stream; the person asks again, and it
/// is moved.
#[allow(clippy::too_many_lines, reason = "one flow, told step by step")]
#[tokio::test(flavor = "multi_thread")]
async fn a_record_that_cannot_be_moved_is_told_with_its_reason_and_the_person_can_ask_again() {
    use worker_ports::{CallId, RunnerLock as _, WorkerCall};
    let world = world("files-aside-fact");
    let home = world.dir.path().to_owned();
    let clock = worker_test_support::SharedClock::open(&home).expect("a clock");
    clock
        .set(worker_ports::At::from_unix(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time"),
        ))
        .expect("the clock is set");
    let next = std::sync::atomic::AtomicU8::new(1);
    let core = NewCore::start(NewCoreSettings {
        file: home.join("sessions.db"),
        doors: home.join("session-doors"),
        fs: Arc::clone(&world.fs),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: Arc::new(Fake),
        clock: Arc::new(clock),
        moments: Arc::new(worker_test_support::TestMoments::open(&home).expect("moments")),
        files: Arc::new(world.files()),
        runner_wait: Duration::from_secs(30),
        held_retry: Backoff {
            initial: SignedDuration::from_millis(50),
            multiplier: 1.6,
            max: SignedDuration::from_millis(200),
            jitter: 0.0,
        },
    })
    .await
    .expect("the new core");
    let keeper = core.worker_keeper();
    let worker = keeper
        .call(
            CallId::from("call-1"),
            worker_ports::WorkerCall::Open {
                role: "default".into(),
                title: String::new(),
                directory: "/work".into(),
                may_miss: false,
            },
        )
        .await
        .expect("opened")
        .worker;
    let runs = world
        .dir
        .path()
        .join("data/workers")
        .join(&worker)
        .join("runs");
    let damaged = runs.join(format!("{worker}.1.1.db"));
    world.put(&damaged, "this is not a database");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.role == "default"))
        .await
        .expect("the workers");
    // The session says that the record cannot be read.
    WorkerClient::new(core.app())
        .record_store_damaged(WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(
            &worker,
        ))))
        .run(format!("{worker}.1.1"))
        .unreadable(damaged.display().to_string())
        .problem(String::new())
        .send_with(angzarr_embedded::SendOptions::new("damaged-1").within(LIMIT))
        .await
        .expect("recorded");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "damaged"))
        .await
        .expect("the workers");
    // The list says that it is damaged, not idle or stopped.
    let listed = keeper
        .call(CallId::from("list-1"), WorkerCall::List)
        .await
        .expect("the list");
    assert_eq!(
        listed
            .lines
            .iter()
            .find(|l| l.name == worker)
            .map(|l| l.state.as_str()),
        Some("damaged")
    );
    // A runner holds the lock of the worker: the record is not moved, and the reason is told.
    let locks = worker_host::FileLocks::new(world.places(), Arc::clone(&world.fs));
    let runner = locks
        .take(&daemon_node::held::place_of(&format!("{worker}.1")))
        .expect("the lock");
    // A record that could not be moved is an answer with a code and the reason, not a success.
    let refused = keeper
        .call(
            CallId::from("call-2"),
            WorkerCall::SetStoreAside {
                worker: worker.clone(),
            },
        )
        .await
        .expect_err("it could not be moved");
    let worker_ports::WorkerFailure::Refused(refused) = refused else {
        panic!("a refusal: {refused:?}");
    };
    assert_eq!(refused.code, "set-aside-failed");
    assert!(refused.detail.contains("lock"), "{}", refused.detail);
    let told = core
        .views()
        .until_workers(|ws| {
            ws.iter()
                .any(|w| w.name == worker && w.why.contains("lock"))
        })
        .await
        .expect("the workers");
    assert_eq!(told[0].state, "damaged");
    assert!(world.fs.exists(&damaged).unwrap());
    // The runner is gone; the person asks again.
    drop(runner);
    keeper
        .call(
            CallId::from("call-3"),
            WorkerCall::SetStoreAside {
                worker: worker.clone(),
            },
        )
        .await
        .expect("asked again");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "resting"))
        .await
        .expect("the workers");
    assert!(!world.fs.exists(&damaged).unwrap());
    core.shutdown(Duration::ZERO).await;
}

/// The person's command to set the record aside is answered when the worker is free of the damage, so that her next resume is not
/// refused for it: what the reactor does after the command is on record when the answer comes.
#[allow(clippy::too_many_lines, reason = "one flow, told step by step")]
#[tokio::test(flavor = "multi_thread")]
async fn a_set_aside_is_answered_when_the_worker_is_free_of_the_damage() {
    use worker_ports::{CallId, WorkerCall};
    let world = world("files-aside-answered");
    let home = world.dir.path().to_owned();
    let clock = worker_test_support::SharedClock::open(&home).expect("a clock");
    clock
        .set(worker_ports::At::from_unix(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a time"),
        ))
        .expect("the clock is set");
    let next = std::sync::atomic::AtomicU8::new(1);
    let core = NewCore::start(NewCoreSettings {
        file: home.join("sessions.db"),
        doors: home.join("session-doors"),
        fs: Arc::clone(&world.fs),
        entropy: Arc::new(move || Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])),
        making: Arc::new(Fake),
        clock: Arc::new(clock),
        moments: Arc::new(worker_test_support::TestMoments::open(&home).expect("moments")),
        files: Arc::new(world.files()),
        runner_wait: Duration::from_secs(30),
        held_retry: Backoff {
            initial: SignedDuration::from_millis(50),
            multiplier: 1.6,
            max: SignedDuration::from_millis(200),
            jitter: 0.0,
        },
    })
    .await
    .expect("the new core");
    let keeper = core.worker_keeper();
    let worker = keeper
        .call(
            CallId::from("call-1"),
            worker_ports::WorkerCall::Open {
                role: "default".into(),
                title: String::new(),
                directory: home.clone(),
                may_miss: false,
            },
        )
        .await
        .expect("opened")
        .worker;
    let runs = world
        .dir
        .path()
        .join("data/workers")
        .join(&worker)
        .join("runs");
    let damaged = runs.join(format!("{worker}.1.1.db"));
    world.put(&damaged, "this is not a database");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.role == "default"))
        .await
        .expect("the workers");
    // The session says that the record cannot be read.
    WorkerClient::new(core.app())
        .record_store_damaged(WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(
            &worker,
        ))))
        .run(format!("{worker}.1.1"))
        .unreadable(damaged.display().to_string())
        .problem(String::new())
        .send_with(angzarr_embedded::SendOptions::new("damaged-1").within(LIMIT))
        .await
        .expect("recorded");
    core.views()
        .until_workers(|ws| ws.iter().any(|w| w.name == worker && w.state == "damaged"))
        .await
        .expect("the workers");
    let keeper_call = keeper
        .call(
            CallId::from("call-2"),
            WorkerCall::SetStoreAside {
                worker: worker.clone(),
            },
        )
        .await
        .expect("asked");
    assert!(!keeper_call.worker.is_empty());
    let cover = angzarr_embedded::v1::Cover {
        aggregate: "worker".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::worker_root(&worker))),
        edition: None,
    };
    let set_aside = core
        .app()
        .events(&cover)
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter(|a| a.type_url.ends_with("StoreSetAside"))
        .count();
    assert_eq!(set_aside, 1, "the answer comes after the record is moved");
    assert!(!world.fs.exists(&damaged).unwrap());
    // The resume that she types next is not refused for the damage: the worker takes it.
    let resumed = WorkerClient::new(core.app())
        .resume_worker(WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(
            &worker,
        ))))
        .may_miss(false)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([77; 16])).within(LIMIT))
        .await
        .expect("the worker answers");
    assert!(
        matches!(resumed, angzarr_embedded::Answer::Accepted(_)),
        "{resumed:?}"
    );
    core.shutdown(Duration::ZERO).await;
}

fn change_for(file: &Path, old: &str, new: &str) -> Change {
    use sha2::{Digest as _, Sha256};
    Change {
        file: file.display().to_string(),
        old_id: Sha256::digest(old.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        new_text: new.into(),
        reason: "agreed".into(),
    }
}

/// The directory of the worker has a link `docs` that goes outside it (put there between the yes and the writing): nothing is written
/// through it.
#[test]
fn the_agreed_text_is_never_written_through_a_link_that_leaves_the_worktree() {
    let world = world("files-link-parent");
    let tree = world.dir.path().join("tree");
    let outside = world.dir.path().join("outside");
    world.put(&tree.join("a.txt"), "a\n");
    world.put(&outside.join("new"), "outside\n");
    // The yes was given for a file in a directory of the tree; the directory is then made a link.
    std::os::unix::fs::symlink(&outside, tree.join("docs")).unwrap();
    let written = world.files().write_change(
        &tree.display().to_string(),
        &change_for(&tree.join("docs/new"), "outside\n", "changed\n"),
    );
    assert!(matches!(written, Written::Failed(_)), "{written:?}");
    assert_eq!(
        world.fs.read_to_string(&outside.join("new")).unwrap(),
        "outside\n"
    );
}

#[test]
fn a_file_that_is_a_link_is_not_replaced_and_one_that_is_not_there_counts_as_empty() {
    let world = world("files-link-file");
    let tree = world.dir.path().join("tree");
    let elsewhere = world.dir.path().join("elsewhere.txt");
    world.put(&tree.join("a.txt"), "a\n");
    world.put(&elsewhere, "target\n");
    std::os::unix::fs::symlink(&elsewhere, tree.join("link.txt")).unwrap();
    let here = tree.display().to_string();
    let written = world.files().write_change(
        &here,
        &change_for(&tree.join("link.txt"), "target\n", "x\n"),
    );
    assert!(matches!(written, Written::Failed(_)), "{written:?}");
    assert_eq!(world.fs.read_to_string(&elsewhere).unwrap(), "target\n");
    // A file that is not there is empty: the agreed text is written to it, beside it and renamed.
    let new = tree.join("fresh.txt");
    assert_eq!(
        world
            .files()
            .write_change(&here, &change_for(&new, "", "hello\n")),
        Written::Yes
    );
    assert_eq!(world.fs.read_to_string(&new).unwrap(), "hello\n");
}

impl World {
    fn head(&self, dir: &Path) -> String {
        let ran = self
            .git
            .run(&Invocation::new(Some(dir), &["rev-parse", "HEAD"]))
            .expect("a head");
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    }
}

/// A child starts at the commit it is told, and without one at the commit of the directory its orchestrator works in: a worktree of its
/// own is not the main directory.
#[test]
fn a_child_starts_at_the_commit_it_is_given_and_else_at_the_commit_of_its_orchestrators_directory()
{
    let world = world("files-commit");
    let project = world.project();
    let first = world.head(&project);
    world.put(&project.join("b.txt"), "b\n");
    world.run(&project, &["add", "b.txt"]);
    world.run(&project, &["commit", "-q", "-m", "second"]);
    let files = world.files();
    // Told the first commit: the tree has a.txt and not b.txt, though the project is on the second.
    let told = files
        .make_tree("brisk-copper-moth", &project.display().to_string(), &first)
        .expect("made");
    assert!(world
        .fs
        .exists(&Path::new(&told.directory).join("a.txt"))
        .unwrap());
    assert!(
        !world
            .fs
            .exists(&Path::new(&told.directory).join("b.txt"))
            .unwrap(),
        "at the commit it was told"
    );
    // An orchestrator in a worktree of its own, with a commit that the main directory lacks: its child starts from that directory.
    let orchestrator = files
        .make_tree("amber-quiet-heron", &project.display().to_string(), "")
        .expect("made");
    let orchestrator_dir = PathBuf::from(&orchestrator.directory);
    world.put(&orchestrator_dir.join("c.txt"), "c\n");
    world.run(&orchestrator_dir, &["add", "c.txt"]);
    world.run(&orchestrator_dir, &["commit", "-q", "-m", "third"]);
    let child = files
        .make_tree("calm-silver-newt", &orchestrator.directory, "")
        .expect("made");
    assert!(
        world
            .fs
            .exists(&Path::new(&child.directory).join("c.txt"))
            .unwrap(),
        "the orchestrator's commit is in it"
    );
}

/// A directory that somebody deleted by hand leaves no entry in version control behind when the worker is ended: the entry of that very
/// directory goes, and no other.
#[test]
fn a_directory_deleted_by_hand_leaves_no_entry_behind_when_the_tree_is_ended() {
    let world = world("files-end-deleted");
    let project = world.project();
    let files = world.files();
    let here = project.display().to_string();
    let tree = files
        .make_tree("brisk-copper-moth", &here, "")
        .expect("made");
    let other = files
        .make_tree("amber-quiet-heron", &here, "")
        .expect("made");
    let before = world.git_out(&project, &["worktree", "list", "--porcelain"]);
    assert!(
        before.contains(tree.directory.trim_end_matches('/')),
        "{before} {}",
        tree.directory
    );
    world.fs.remove_dir_all(Path::new(&tree.directory)).unwrap();
    let ended = files.end_tree("brisk-copper-moth", &here, &tree.directory, &tree.branch);
    assert!(matches!(ended, Ended::AlreadyGone), "{ended:?}");
    let listed = world.git_out(&project, &["worktree", "list", "--porcelain"]);
    assert!(
        !listed.contains(tree.directory.trim_end_matches('/')),
        "{listed}"
    );
    assert!(
        listed.contains(other.directory.trim_end_matches('/')),
        "the other worker's entry stays: {listed}"
    );
}
