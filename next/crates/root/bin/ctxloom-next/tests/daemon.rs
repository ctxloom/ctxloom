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
            .env_remove("CTXLOOM_DATA_DIR")
            .env_remove("CTXLOOM_NEXT_DATA_DIR");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn start(&self) -> Child {
        self.command(&["daemon", "start"])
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

    fn log(&self) -> String {
        fs().read_to_string(&self.data().join("supervisor").join("supervisor.log"))
            .unwrap_or_default()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // A stop that is already done finds nothing running; one that is not is the way to end what a failed test left.
        let _ = self.run(&["daemon", "stop"]);
        for name in ["daemon", "supervisor"] {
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
    assert!(!said.contains("bus"), "{said}");
    assert!(
        !fs().exists(&home.data()).unwrap(),
        "it made the data directory"
    );
}

/// A program with no `--data` finds its data directory by `CTXLOOM_NEXT_DATA_DIR`, else under `HOME`; today's `CTXLOOM_DATA_DIR`
/// is not read, so nothing is written there: the daemon of this test keeps `HOME/.ctxloom-next` and the directory that the old
/// name points at is not even made.
#[test]
fn today_s_data_directory_variable_is_not_read_and_nothing_is_written_there() {
    let dir = TestDir::new("daemon-old-variable");
    let (home, old) = (dir.path().to_path_buf(), dir.path().join("old"));
    let command = |args: &[&str]| {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .env("HOME", &home)
            .env("CTXLOOM_DATA_DIR", &old)
            .env_remove("CTXLOOM_NEXT_DATA_DIR")
            .stdin(Stdio::null());
        command
    };
    let started = command(&["daemon", "start"]).output().unwrap();
    // End what was started, also when an assertion fails.
    struct Ends<'a>(&'a dyn Fn(&[&str]) -> Command);
    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            let _ = (self.0)(&["daemon", "stop"]).output();
        }
    }
    let _ends = Ends(&command);
    assert!(started.status.success(), "{}", text(&started.stderr));
    assert!(
        fs().exists(&home.join(".ctxloom-next")).unwrap(),
        "the home's own data directory is used"
    );
    assert!(
        !fs().exists(&old).unwrap(),
        "something was written where CTXLOOM_DATA_DIR points"
    );
}

/// A command that needs the daemon starts the supervisor by itself, apart from its terminal: the daemon serves when the
/// command returns, the supervisor lives on in a session of its own and its output is in a file. `daemon status` then says
/// what runs and since when, and after a stop that nothing does.
#[test]
fn a_command_starts_the_daemon_apart_and_status_tells_what_runs() {
    let home = Home::new("daemon-start");
    let started = home.start().wait_with_output().unwrap();
    assert!(started.status.success(), "{}", text(&started.stderr));
    assert!(text(&started.stdout).contains("the daemon serves at https://127.0.0.1:"));

    let supervisor = home.supervisor_pid().expect("a supervisor keeps the home");
    assert_ne!(session_of(supervisor), session_of(std::process::id()));
    assert_eq!(session_of(supervisor), supervisor, "its own session");
    assert!(
        home.log().contains("supervisor: daemon: started"),
        "{}",
        home.log()
    );

    let said = text(&home.run(&["daemon", "status"]).stdout);
    assert!(said.contains("daemon: serving"), "{said}");
    assert!(!said.contains("bus"), "{said}");
    assert!(
        said.contains(&format!("supervisor: keeps this home (pid {supervisor})")),
        "{said}"
    );
    assert!(said.contains(" UTC"), "{said}");

    // A second command finds the daemon and starts nothing.
    let again = home.start().wait_with_output().unwrap();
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
    let (first, second) = (home.start(), home.start());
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

/// DAEMON-STORE-001: a record that a newer build wrote (its ledger is ahead of this build's) is refused, and the daemon says so in plain
/// words: a newer build wrote it and going back is not supported. Nothing of angzarr's own code is shown.
#[test]
fn a_record_of_a_newer_build_is_refused_in_plain_words() {
    let home = Home::new("daemon-newer-store");
    let file = home.data().join("daemon").join("sessions.db");
    fs().create_dir_all(file.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        use angzarr_store_sqlite::sqlx::Connection as _;
        drop(
            angzarr_store_sqlite::connect::to_write(
                &file,
                &angzarr_store_sqlite::connect::Settings::default(),
            )
            .await
            .expect("a store"),
        );
        let mut conn = angzarr_store_sqlite::sqlx::SqliteConnection::connect_with(
            &angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions::new().filename(&file),
        )
        .await
        .unwrap();
        angzarr_store_sqlite::sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES (999999, 'later', 1, x'00', 0)",
        )
        .execute(&mut conn)
        .await
        .expect("a ledger that is ahead");
        conn.close().await.unwrap();
    });
    // What the supervisor starts: it serves on the terminal, and its words are what the supervisor's log keeps of it.
    let started = home.run(&["daemon", "serve"]);
    assert!(!started.status.success());
    let said = format!("{}{}", text(&started.stdout), text(&started.stderr));
    assert!(
        said.contains("newer build") && said.contains("going back is not supported"),
        "{said}"
    );
    assert!(
        !said.contains("angzarr-ports-store-newer-than-build"),
        "{said}"
    );
}
