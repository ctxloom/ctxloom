use std::collections::BTreeMap;
use std::sync::Mutex;

use engine_ports::{
    Credentials, EngineError, HomeFile, TurnCommand, TurnOutcome, TurnOutput, TurnRequest,
};
use file_system::Fs;
use test_dir::TestDir;
use worker_ports::{DoorAddress, Place, Role, RunId, WorkerName};

use super::*;
use crate::tests::real_fs;

const LOGIN: &str = ".credentials.json";

/// An adapter that says what it is given to say, and keeps what it was asked.
struct Adapter {
    prepared: Prepared,
    merges: &'static [&'static str],
    asked: Mutex<Vec<PrepareRequest>>,
}

impl Adapter {
    fn saying(files: Vec<HomeFile>) -> Adapter {
        Adapter {
            prepared: Prepared {
                files,
                copy_in: Vec::new(),
                seeds: Vec::new(),
                context_path: "/ctx".to_owned(),
                left_out: Vec::new(),
                workspace_files: Vec::new(),
            },
            merges: &[],
            asked: Mutex::new(Vec::new()),
        }
    }

    fn asked(&self) -> PrepareRequest {
        self.asked.lock().unwrap().last().cloned().unwrap()
    }
}

impl Engine for Adapter {
    fn name(&self) -> &str {
        "fake"
    }
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        self.asked.lock().unwrap().push(request.clone());
        Ok(self.prepared.clone())
    }
    fn drive_turn(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unimplemented!()
    }
    fn drive_interactive(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unimplemented!()
    }
    fn finish_turn(&self, _: &TurnOutput) -> TurnOutcome {
        unimplemented!()
    }
    fn credentials(&self) -> Credentials {
        Credentials {
            user_dir: ".claude",
            login_file: Some(LOGIN),
            ..Credentials::default()
        }
    }
    fn merges(&self) -> &'static [&'static str] {
        self.merges
    }
}

fn file(rel: &str, text: &str) -> HomeFile {
    HomeFile {
        rel: rel.to_owned(),
        bytes: text.as_bytes().to_vec(),
        executable: false,
    }
}

struct Rig {
    tmp: TestDir,
    homes: WorkerHomes,
    places: Places,
    fs: Arc<dyn Fs>,
    user: PathBuf,
}

fn rig() -> Rig {
    let tmp = TestDir::new("worker-host-home");
    let fs = real_fs();
    let places = Places::at(tmp.path().join("data")).unwrap();
    let user = tmp.path().join("user");
    Rig {
        homes: WorkerHomes::new(places.clone(), fs.clone()),
        places,
        fs,
        user,
        tmp,
    }
}

fn order(at: WorkerAt, directory: &Path) -> StartOrder {
    StartOrder {
        run: RunId::from("run-1"),
        worker: WorkerName::from("brave-otter"),
        role: Role {
            name: "reviewer".into(),
            program: "claude".into(),
            model: "m".into(),
            effort: "high".into(),
            settings: Some(r#"{"allow":["Read"]}"#.into()),
            same_folder: false,
            place: Place::Host,
        },
        guidance: "be careful".into(),
        resume: None,
        directory: directory.to_path_buf(),
        at,
        door: DoorAddress::new("http://127.0.0.1:1", "r.key"),
        goes_on: false,
        ask_wait: std::time::Duration::ZERO,
        trusted: true,
        started_empty: false,
        waits_out_limit: true,
        read: None,
    }
}

impl Rig {
    /// The person's own login file, which nothing may read: its mode lets nobody.
    fn login(&self) -> PathBuf {
        let path = self.user.join(".claude").join(LOGIN);
        self.fs
            .create_dir_all(path.parent().unwrap(), os::Mode::from_bits(0o755))
            .unwrap();
        self.fs
            .write_atomic(
                &path,
                b"the-real-login-secret",
                file_system::Perms::Exact(os::Mode::from_bits(0o000)),
            )
            .unwrap();
        path
    }

    fn home(&self) -> PathBuf {
        self.places
            .worker_home(&WorkerName::from("brave-otter"))
            .unwrap()
    }
}

/// The adapter is asked for this worker's home with this worker's words: the guidance, the role's own permission
/// settings as the role gave them, the folder it works in, a program that has a terminal; nothing of the
/// person's own configuration is offered.
#[test]
fn the_adapter_is_asked_for_this_workers_home() {
    let rig = rig();
    let adapter = Adapter::saying(vec![]);
    let work = rig.tmp.path().join("work");
    rig.homes
        .make(&adapter, &order(WorkerAt::Terminal, &work), &rig.user)
        .unwrap();
    let asked = adapter.asked();
    assert_eq!(asked.home, rig.home().display().to_string());
    assert_eq!(asked.context, "be careful");
    assert_eq!(asked.permissions.as_deref(), Some(r#"{"allow":["Read"]}"#));
    assert_eq!(asked.cwd, Some(work.display().to_string()));
    assert!(asked.interactive);
    assert!(asked.offered.is_empty());
    assert_eq!(asked.session_home, SessionHome::Session);
    // A worker at pipes has no terminal of its own.
    adapter.asked.lock().unwrap().clear();
    rig.homes
        .make(&adapter, &order(WorkerAt::Pipes, &work), &rig.user)
        .unwrap();
    assert!(!adapter.asked().interactive);
}

/// What a role brings besides its guidance reaches the adapter with the home it is asked for, and a start that brings nothing asks for
/// none.
#[test]
fn what_the_role_brings_is_handed_to_the_adapter_with_the_home() {
    let rig = rig();
    let adapter = Adapter::saying(vec![]);
    let work = rig.tmp.path().join("work");
    rig.homes
        .make(&adapter, &order(WorkerAt::Pipes, &work), &rig.user)
        .unwrap();
    assert_eq!(adapter.asked().surfaces, LaunchSurfaces::default());
    let mut brought = surface_ports::Inputs::default();
    brought.mcp.push(surface_ports::McpServer {
        name: "search".to_owned(),
        command: "search".to_owned(),
        ..surface_ports::McpServer::default()
    });
    brought.commands.push(surface_ports::Command {
        name: "project/build".to_owned(),
        description: String::new(),
        body: "BUILD".to_owned(),
    });
    rig.homes
        .make_with(
            &adapter,
            &order(WorkerAt::Pipes, &work),
            &rig.user,
            LaunchSurfaces(brought.clone()),
        )
        .unwrap();
    assert_eq!(adapter.asked().surfaces, LaunchSurfaces(brought));
}

/// What the adapter says is written under the home, nested, and private: it may hold the person's own settings.
#[test]
fn the_files_are_written_under_the_home_and_private() {
    let rig = rig();
    let mut script = file("skills/a/run.sh", "#!/bin/sh");
    script.executable = true;
    let adapter = Adapter::saying(vec![file("settings.json", "{}"), script]);
    let made = rig
        .homes
        .make(&adapter, &order(WorkerAt::Pipes, rig.tmp.path()), &rig.user)
        .unwrap();
    assert_eq!(made.home, rig.home());
    assert_eq!(made.context_path, PathBuf::from("/ctx"));
    let mode = |rel: &str| {
        rig.fs
            .metadata(&rig.home().join(rel))
            .unwrap()
            .mode
            .unwrap()
            .bits()
    };
    assert_eq!(
        rig.fs.read(&rig.home().join("settings.json")).unwrap(),
        b"{}"
    );
    assert_eq!(mode("settings.json"), 0o600);
    assert_eq!(mode("skills/a/run.sh"), 0o700);
    assert_eq!(mode("skills/a"), 0o700);
    assert_eq!(mode(""), 0o700);
}

/// What the adapter merges into is given what the home holds, so the program's own state survives a restart.
#[test]
fn what_the_adapter_merges_into_is_given_what_the_home_holds() {
    let rig = rig();
    let mut adapter = Adapter::saying(vec![]);
    adapter.merges = &[".claude.json"];
    rig.homes
        .make(&adapter, &order(WorkerAt::Pipes, rig.tmp.path()), &rig.user)
        .unwrap();
    assert_eq!(adapter.asked().existing, BTreeMap::new());
    rig.fs
        .write_atomic(
            &rig.home().join(".claude.json"),
            b"{\"a\":1}",
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        )
        .unwrap();
    rig.homes
        .make(&adapter, &order(WorkerAt::Pipes, rig.tmp.path()), &rig.user)
        .unwrap();
    assert_eq!(
        adapter.asked().existing.get(".claude.json").unwrap(),
        b"{\"a\":1}"
    );
}

/// A seed is written once, then left, whatever the program made of it.
#[test]
fn a_seed_is_written_only_where_there_is_none() {
    let rig = rig();
    let mut adapter = Adapter::saying(vec![]);
    adapter.prepared.seeds = vec![file(".gitconfig", "seed")];
    let make = || {
        rig.homes
            .make(&adapter, &order(WorkerAt::Pipes, rig.tmp.path()), &rig.user)
            .unwrap()
    };
    make();
    let path = rig.home().join(".gitconfig");
    assert_eq!(rig.fs.read(&path).unwrap(), b"seed");
    rig.fs
        .write_atomic(
            &path,
            b"changed",
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        )
        .unwrap();
    make();
    assert_eq!(rig.fs.read(&path).unwrap(), b"changed");
}

/// Whatever the adapter writes, nothing lands outside the home.
#[test]
fn a_file_that_would_leave_the_home_is_refused() {
    let rig = rig();
    for rel in ["../escape", "/etc/escape", "a/../../escape"] {
        let adapter = Adapter::saying(vec![file(rel, "x")]);
        let err = rig
            .homes
            .make(&adapter, &order(WorkerAt::Pipes, rig.tmp.path()), &rig.user)
            .unwrap_err();
        assert_eq!(err, HostError::Outside { path: rel.into() });
    }
    assert!(!rig
        .fs
        .exists(&rig.home().parent().unwrap().join("escape"))
        .unwrap());
}

/// A worker with a terminal is given a link to the person's login, which is never read: this one's mode lets nobody.
#[test]
fn a_terminal_worker_is_linked_to_the_login_which_is_never_read() {
    let rig = rig();
    let source = rig.login();
    let adapter = Adapter::saying(vec![]);
    let made = rig
        .homes
        .make(
            &adapter,
            &order(WorkerAt::Terminal, rig.tmp.path()),
            &rig.user,
        )
        .unwrap();
    assert_eq!(made.login, Login::Linked);
    assert_eq!(rig.fs.read_link(&rig.home().join(LOGIN)).unwrap(), source);
    // Again: what is there is left as it is.
    let again = rig
        .homes
        .make(
            &adapter,
            &order(WorkerAt::Terminal, rig.tmp.path()),
            &rig.user,
        )
        .unwrap();
    assert_eq!(again.login, Login::AlreadyThere);
}

/// A worker without a terminal is given no login: its credentials come another way. A person without a login is told so.
#[test]
fn no_login_is_given_where_none_is_to_be() {
    let rig = rig();
    let adapter = Adapter::saying(vec![]);
    let none = rig
        .homes
        .make(
            &adapter,
            &order(WorkerAt::Terminal, rig.tmp.path()),
            &rig.user,
        )
        .unwrap();
    assert_eq!(none.login, Login::NoSource);
    rig.login();
    let pipes = rig
        .homes
        .make(&adapter, &order(WorkerAt::Pipes, rig.tmp.path()), &rig.user)
        .unwrap();
    assert_eq!(pipes.login, Login::NotShared);
    assert!(rig.fs.symlink_metadata(&rig.home().join(LOGIN)).is_err());
}
