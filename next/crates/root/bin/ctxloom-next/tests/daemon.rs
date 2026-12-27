//! The commands that need the daemon and the one that looks at it, as real processes of this crate's binary on a data directory
//! of the test's own. Every process a test starts is ended by the test, also when it fails.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;

use file_system::Fs;
use test_dir::TestDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// The nats-server the claims about NATS are made of: the pinned one, fetched by `just nats-server`.
fn real_nats() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/nats-server");
    let found = fs().read_dir(&root).ok().and_then(|entries| {
        entries
            .into_iter()
            .map(|e| root.join(e.name).join("nats-server"))
            .find(|p| fs().exists(p).unwrap_or(false))
    });
    found.unwrap_or_else(|| {
        panic!(
            "no nats-server under {}: run `just nats-server` first",
            root.display()
        )
    })
}

/// A home: a data directory, and whatever the test started in it, ended when this drops.
struct Home {
    dir: TestDir,
}

impl Home {
    fn new(name: &str) -> Home {
        Home {
            dir: TestDir::new(name),
        }
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .arg("--data")
            .arg(self.data())
            .stdin(Stdio::null())
            // What the person's own environment holds must not reach a test's program.
            .env_remove("CTXLOOM_DATA_DIR");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn start(&self, nats: &Path) -> Child {
        self.command(&["daemon", "start"])
            .arg("--nats-server")
            .arg(nats)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    /// The number of the supervisor that the home's record names.
    fn supervisor_pid(&self) -> Option<u32> {
        let text = fs()
            .read_to_string(&self.data().join("supervisor").join("supervisor.proc"))
            .ok()?;
        text.lines().next()?.parse().ok()
    }

    /// Blocks until a client of the bus is connected to it, or the time given is over: the client connects in the background
    /// and goes on trying, and a flush is answered by the server, so it returns when the bus is up.
    fn wait_for_the_bus(&self) {
        let fs = fs();
        let url =
            seat_bus::endpoint_in(fs.as_ref(), &self.data().join("bus")).expect("a bus address");
        let key = seat_bus::KeyFile::new(Arc::clone(&fs), &self.data().join("bus").join("key"))
            .existing()
            .unwrap()
            .expect("a key");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let client = seat_bus::client_options(&key).connect(&url).await.unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(20), client.flush())
                .await
                .expect("the bus came up in time")
                .unwrap();
        });
    }

    fn log(&self) -> String {
        fs().read_to_string(&self.data().join("supervisor").join("supervisor.log"))
            .unwrap_or_default()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // A stop that is already done finds nothing running; one that is not is the way to end what a failed test left.
        let _ = self.run(&["daemon", "stop"]);
        for name in ["daemon", "bus", "supervisor"] {
            let record = self.data().join("supervisor").join(format!("{name}.proc"));
            if let Some(pid) = fs()
                .read_to_string(&record)
                .ok()
                .and_then(|t| t.lines().next().and_then(|l| l.parse::<i32>().ok()))
            {
                // SAFETY: kill takes two integers and touches no memory of ours; a number that is gone is ESRCH.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The session a process is in, from its `/proc` entry.
fn session_of(pid: u32) -> u32 {
    let stat = fs()
        .read_to_string(Path::new(&format!("/proc/{pid}/stat")))
        .unwrap();
    stat[stat.rfind(')').unwrap() + 1..]
        .split_whitespace()
        .nth(3)
        .unwrap()
        .parse()
        .unwrap()
}

/// `daemon status` says what runs and starts nothing, makes no file and no key: of a home where nothing was ever run it says
/// so, and the data directory is still not there.
#[test]
fn status_of_a_home_where_nothing_runs_says_so_and_makes_nothing() {
    let home = Home::new("daemon-status-empty");
    let out = home.run(&["daemon", "status"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stdout);
    assert!(said.contains("supervisor: none runs"), "{said}");
    assert!(said.contains("daemon: not serving"), "{said}");
    assert!(said.contains("bus: not started"), "{said}");
    assert!(
        !fs().exists(&home.data()).unwrap(),
        "it made the data directory"
    );
}

/// A command that needs the daemon starts the supervisor by itself, apart from its terminal: the daemon serves when the
/// command returns, the supervisor lives on in a session of its own and its output is in a file. `daemon status` then says
/// what runs, since when and that the bus answers, and after a stop that nothing does.
#[test]
fn a_command_starts_the_daemon_apart_and_status_tells_what_runs() {
    let home = Home::new("daemon-start");
    let nats = real_nats();
    let started = home.start(&nats).wait_with_output().unwrap();
    assert!(started.status.success(), "{}", text(&started.stderr));
    assert!(text(&started.stdout).contains("the daemon serves at https://127.0.0.1:"));

    let supervisor = home.supervisor_pid().expect("a supervisor keeps the home");
    assert_ne!(session_of(supervisor), session_of(std::process::id()));
    // The session is the supervisor's and its waiter's alone: the process that made it ended at once, so it has no leader, and no
    // terminal can become its own.
    let leader = session_of(supervisor);
    assert_ne!(leader, supervisor, "the supervisor leads no session");
    assert!(
        !fs().exists(Path::new(&format!("/proc/{leader}"))).unwrap(),
        "the process between has ended"
    );
    assert!(
        home.log().contains("supervisor: daemon: started"),
        "{}",
        home.log()
    );

    // The bus is the supervisor's other program and may still be coming up when the daemon first serves: a client that
    // is connected to it is what is waited for (with a bound).
    home.wait_for_the_bus();
    let said = text(&home.run(&["daemon", "status"]).stdout);
    assert!(said.contains("daemon: serving"), "{said}");
    assert!(
        said.contains("bus: answering at nats://127.0.0.1:"),
        "{said}"
    );
    assert!(
        said.contains(&format!("supervisor: keeps this home (pid {supervisor})")),
        "{said}"
    );
    assert!(said.contains(" UTC"), "{said}");

    // A second command finds the daemon and starts nothing.
    let again = home.start(&nats).wait_with_output().unwrap();
    assert!(again.status.success());
    assert_eq!(home.supervisor_pid(), Some(supervisor));

    let stopped = home.run(&["daemon", "stop"]);
    assert!(text(&stopped.stdout).contains("the daemon has ended"));
    let said = text(&home.run(&["daemon", "status"]).stdout);
    assert!(said.contains("supervisor: none runs"), "{said}");
    assert!(said.contains("daemon: not serving"), "{said}");
}

/// Two commands at once start one daemon: both return, with the same daemon, and the daemon was started once.
#[test]
fn two_commands_at_once_start_one_daemon() {
    let home = Home::new("daemon-two-at-once");
    let nats = real_nats();
    let (first, second) = (home.start(&nats), home.start(&nats));
    let first = first.wait_with_output().unwrap();
    let second = second.wait_with_output().unwrap();
    assert!(first.status.success(), "{}", text(&first.stderr));
    assert!(second.status.success(), "{}", text(&second.stderr));
    assert_eq!(text(&first.stdout), text(&second.stdout), "one daemon");
    let log = home.log();
    assert_eq!(
        log.matches("supervisor: daemon: started").count(),
        1,
        "{log}"
    );
}

/// A build without `test-support` does not hold the name of the variable that names a test home, in any form: not in the
/// program, whatever the program does. With the feature it does.
#[test]
fn the_variable_of_a_test_home_is_in_the_program_only_with_the_feature() {
    let program = fs().read(Path::new(PROGRAM)).unwrap();
    let name = b"CTXLOOM_NEXT_TEST_HOME";
    let known = program.windows(name.len()).any(|window| window == name);
    assert_eq!(known, cfg!(feature = "test-support"));
}
