use std::ffi::CString;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use file_system::{Fs, Open, Perms};
use os::Mode;
use test_dir::TestDir;

use super::*;
use crate::tests::{real_fs, Second};
use crate::FileLocks;
use worker_ports::RunnerLock;

/// What a runner of the tests does: says what it was given on its output (the log), tells the test through a
/// pipe by name that it has, and goes on living.
const SAYS: &str = r#"#!/bin/sh
echo "args $*"
echo "pwd $(pwd)"
echo "stdin $(readlink /proc/$$/fd/0)"
echo "stdout $(readlink /proc/$$/fd/1)"
echo "descriptors:"
readlink /proc/$$/fd/*
echo "session $(cut -d' ' -f6 /proc/$$/stat) is-pid $$"
echo "data $CTXLOOM_NEXT_DATA_DIR passed $PASSED_VAR secret $SECRET_VAR"
echo ready > "$WORKER_HOST_TEST_FIFO"
exec sleep 100
"#;

const LIVES: &str = "#!/bin/sh\nexec sleep 100\n";

/// A runner process of a test, ended when this drops.
struct Alive(u32);

impl Drop for Alive {
    fn drop(&mut self) {
        // SAFETY: a signal to a process that we started.
        unsafe { libc::kill(self.0 as i32, libc::SIGKILL) };
    }
}

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

struct Rig {
    tmp: TestDir,
    places: Places,
    fs: Arc<dyn Fs>,
    worker: WorkerName,
    run: RunId,
}

fn rig() -> Rig {
    let tmp = TestDir::new("worker-host-spawn");
    let places = Places::at(tmp.path().join("data")).unwrap();
    Rig {
        tmp,
        places,
        fs: real_fs(),
        worker: WorkerName::from("brave-otter"),
        run: RunId::from("run-1"),
    }
}

impl Rig {
    fn program(&self, body: &str) -> PathBuf {
        let path = self.tmp.path().join("ctxloom-next");
        self.fs
            .write_atomic(&path, body.as_bytes(), Perms::Exact(Mode::from_bits(0o755)))
            .unwrap();
        path
    }

    fn fifo(&self) -> PathBuf {
        let path = self.tmp.path().join("ready");
        let c = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: a valid C string for the path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        path
    }

    /// Blocks until a runner has written to the pipe: what it said is in its log by then.
    fn ready(&self, fifo: &Path) {
        let mut said = String::new();
        self.fs
            .open(fifo, Open::Read)
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        assert_eq!(said.trim(), "ready");
    }

    fn log(&self) -> String {
        self.fs
            .read_to_string(&self.places.runner_log(&self.worker).unwrap())
            .unwrap()
    }

    fn spawner(
        &self,
        program: PathBuf,
        placement: Arc<dyn Placement>,
        env: EnvSnapshot,
    ) -> RunnerSpawner {
        RunnerSpawner::new(
            self.places.clone(),
            self.fs.clone(),
            program,
            placement,
            env,
        )
    }
}

/// A host with no process manager to place a runner in: it is started as it is.
fn in_place() -> Arc<dyn Placement> {
    Arc::new(InPlace)
}

/// A placement that wraps the command in a stand-in program (as a scope's `systemd-run` does), asks for a
/// variable the runner may lack, and says in the log what it did.
struct Wrapped {
    wrapper: PathBuf,
    runtime: PathBuf,
}

impl Placement for Wrapped {
    fn place(&self, program: &str, args: &[String], log: &mut dyn Write) -> Placed {
        let _ = writeln!(log, "placed by the stand-in");
        let mut wrapped = vec!["--".to_string(), program.to_string()];
        wrapped.extend(args.iter().cloned());
        Placed {
            program: self.wrapper.display().to_string(),
            args: wrapped,
            env_unless_set: vec![(
                "XDG_RUNTIME_DIR".into(),
                self.runtime.clone().into_os_string(),
            )],
        }
    }
}

/// A placement that leaves the command as it is and says why in the log, as a host with no user manager does.
struct Declines;

impl Placement for Declines {
    fn place(&self, program: &str, args: &[String], log: &mut dyn Write) -> Placed {
        let _ = writeln!(log, "no scope here: no manager");
        Placed::as_is(program, args)
    }
}

fn env(vars: &[(&str, &std::ffi::OsStr)]) -> EnvSnapshot {
    EnvSnapshot::of(vars.iter().copied())
}

/// What the runner was given, as it says: its arguments, its folder, a session of its own, null input, its
/// output in the log, none of the starter's descriptors (one is made here that nothing closes on a start),
/// and of the starter's variables only those allowed.
#[test]
fn the_runner_is_started_alone_in_a_session_of_its_own() {
    let rig = rig();
    let fifo = rig.fifo();
    // A descriptor that would cross a plain start: no close-on-exec.
    let mut ends = [0i32; 2];
    // SAFETY: two descriptors of our own, closed below.
    assert_eq!(unsafe { libc::pipe(ends.as_mut_ptr()) }, 0);
    let spawner = rig
        .spawner(
            rig.program(SAYS),
            in_place(),
            env(&[
                ("PATH", "/usr/bin:/bin".as_ref()),
                ("SECRET_VAR", "do-not-pass".as_ref()),
                ("PASSED_VAR", "pass-me".as_ref()),
                ("WORKER_HOST_TEST_FIFO", fifo.as_os_str()),
            ]),
        )
        .pass("PASSED_VAR")
        .pass("WORKER_HOST_TEST_FIFO");
    let spawned = spawner.spawn(&rig.worker, &rig.run).unwrap();
    let _ends = Alive(spawned.pid());
    rig.ready(&fifo);
    // SAFETY: closing what was opened above.
    unsafe {
        libc::close(ends[0]);
        libc::close(ends[1]);
    }
    let log = rig.log();
    let worker_dir = rig.places.worker_dir(&rig.worker).unwrap();
    assert!(log.contains("args runner brave-otter run-1\n"), "{log}");
    assert!(
        log.contains(&format!("pwd {}\n", worker_dir.display())),
        "{log}"
    );
    assert!(log.contains("stdin /dev/null\n"), "{log}");
    assert!(
        log.contains(&format!(
            "stdout {}\n",
            worker_dir.join("runner.log").display()
        )),
        "{log}"
    );
    assert!(!log.contains("pipe:"), "a descriptor crossed: {log}");
    assert!(!log.contains("runner.lock"), "{log}");
    let pid = spawned.pid();
    assert!(log.contains(&format!("is-pid {pid}")), "{log}");
    assert!(
        log.contains(&format!("session {pid} ")),
        "not a session leader: {log}"
    );
    let data = format!(
        "data {} passed pass-me secret \n",
        rig.places.root().display()
    );
    assert!(log.contains(&data), "{log}");
}

/// The runner is its starter's child until it exits and is reaped when it does: a daemon that starts many
/// leaves no zombie. The wait is for the exit itself, not for a look.
#[test]
fn an_exited_runner_is_reaped_and_leaves_no_zombie() {
    let rig = rig();
    let spawner = rig.spawner(
        rig.program("#!/bin/sh\nexit 3\n"),
        in_place(),
        env(&[("PATH", "/usr/bin:/bin".as_ref())]),
    );
    let spawned = spawner.spawn(&rig.worker, &rig.run).unwrap();
    let pid = spawned.pid();
    assert_eq!(spawned.wait().unwrap().code(), Some(3));
    assert!(!rig.fs.exists(Path::new(&format!("/proc/{pid}"))).unwrap());
}

/// RUN-LIFE-005: the runner outlives a starter that is killed outright, and the lock that starter held is free
/// at once, though the runner it started lives: it did not inherit it.
#[test]
fn the_runner_outlives_its_starter_and_does_not_hold_its_lock() {
    let rig = rig();
    let program = rig.program(LIVES);
    let mut starter = Second::start(
        "starter",
        &[
            ("WORKER_HOST_TEST_DATA", rig.places.root().as_os_str()),
            ("WORKER_HOST_TEST_WORKER", rig.worker.as_str().as_ref()),
            ("WORKER_HOST_TEST_PROGRAM", program.as_os_str()),
        ],
    );
    let said = starter.hear();
    let pid: u32 = said.strip_prefix("pid ").unwrap().parse().unwrap();
    let _runner = Alive(pid);
    let locks = FileLocks::new(rig.places.clone(), rig.fs.clone());
    assert!(locks.is_held(&rig.worker).unwrap());
    starter.kill();
    assert!(alive(pid));
    assert!(!locks.is_held(&rig.worker).unwrap());
    drop(locks.take(&rig.worker).unwrap());
}

/// RUN-LIFE-004's start of it: a starter that ends by itself leaves the runner living too.
#[test]
fn the_runner_lives_on_when_its_starter_exits() {
    let rig = rig();
    let program = rig.program(LIVES);
    let mut starter = Second::start(
        "starter",
        &[
            ("WORKER_HOST_TEST_DATA", rig.places.root().as_os_str()),
            ("WORKER_HOST_TEST_WORKER", rig.worker.as_str().as_ref()),
            ("WORKER_HOST_TEST_PROGRAM", program.as_os_str()),
        ],
    );
    let pid: u32 = starter
        .hear()
        .strip_prefix("pid ")
        .unwrap()
        .parse()
        .unwrap();
    let _runner = Alive(pid);
    assert!(starter.finish().success());
    assert!(alive(pid));
}

/// A placement's command is the one started, its variable is given where the runner lacks it, and what it said is in
/// the runner's log; here a stand-in wrapper that says what it was asked and runs the rest.
#[test]
fn the_runner_is_started_as_its_placement_says() {
    let rig = rig();
    let runtime = rig.tmp.path().join("runtime");
    let asked = rig.tmp.path().join("asked");
    let wrapper = rig.tmp.path().join("wrapper");
    let stand_in = format!(
        "#!/bin/sh\necho \"$*\" > {}\necho \"runtime $XDG_RUNTIME_DIR\"\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
        asked.display()
    );
    rig.fs
        .write_atomic(
            &wrapper,
            stand_in.as_bytes(),
            Perms::Exact(Mode::from_bits(0o755)),
        )
        .unwrap();
    let fifo = rig.fifo();
    let spawner = rig
        .spawner(
            rig.program(SAYS),
            Arc::new(Wrapped {
                wrapper,
                runtime: runtime.clone(),
            }),
            env(&[
                ("PATH", "/usr/bin:/bin".as_ref()),
                ("WORKER_HOST_TEST_FIFO", fifo.as_os_str()),
            ]),
        )
        .pass("WORKER_HOST_TEST_FIFO");
    let spawned = spawner.spawn(&rig.worker, &rig.run).unwrap();
    let _runner = Alive(spawned.pid());
    rig.ready(&fifo);
    let said = rig.fs.read_to_string(&asked).unwrap();
    assert!(said.contains("-- "), "{said}");
    assert!(said.contains("runner brave-otter run-1"), "{said}");
    let log = rig.log();
    assert!(log.contains("placed by the stand-in\n"), "{log}");
    assert!(log.contains("args runner brave-otter run-1\n"), "{log}");
    assert!(
        log.contains(&format!("runtime {}\n", runtime.display())),
        "{log}"
    );
}

/// A variable the placement asks for is given only where the runner's has none: the starter's own stays.
#[test]
fn a_variable_the_starter_has_is_not_replaced_by_the_placement() {
    let rig = rig();
    let wrapper = rig.tmp.path().join("wrapper");
    rig.fs
        .write_atomic(
            &wrapper,
            b"#!/bin/sh\necho \"runtime $XDG_RUNTIME_DIR\"\nshift\nexec \"$@\"\n",
            Perms::Exact(Mode::from_bits(0o755)),
        )
        .unwrap();
    let fifo = rig.fifo();
    let own = rig.tmp.path().join("own");
    let spawner = rig
        .spawner(
            rig.program(SAYS),
            Arc::new(Wrapped {
                wrapper,
                runtime: rig.tmp.path().join("placement-runtime"),
            }),
            env(&[
                ("PATH", "/usr/bin:/bin".as_ref()),
                ("XDG_RUNTIME_DIR", own.as_os_str()),
                ("WORKER_HOST_TEST_FIFO", fifo.as_os_str()),
            ]),
        )
        .pass("WORKER_HOST_TEST_FIFO");
    let spawned = spawner.spawn(&rig.worker, &rig.run).unwrap();
    let _runner = Alive(spawned.pid());
    rig.ready(&fifo);
    let log = rig.log();
    assert!(
        log.contains(&format!("runtime {}\n", own.display())),
        "{log}"
    );
}

/// A placement that declines leaves the runner started as it is, and what it said is in the log.
#[test]
fn a_placement_that_declines_leaves_the_runner_as_it_is_and_the_log_says_why() {
    let rig = rig();
    let fifo = rig.fifo();
    let spawner = rig
        .spawner(
            rig.program(SAYS),
            Arc::new(Declines),
            env(&[
                ("PATH", "/nonexistent".as_ref()),
                ("WORKER_HOST_TEST_FIFO", fifo.as_os_str()),
            ]),
        )
        .pass("WORKER_HOST_TEST_FIFO");
    let spawned = spawner.spawn(&rig.worker, &rig.run).unwrap();
    let _runner = Alive(spawned.pid());
    rig.ready(&fifo);
    let log = rig.log();
    assert!(log.contains("no scope here: no manager\n"), "{log}");
    assert!(log.contains("args runner brave-otter run-1\n"), "{log}");
}

/// A program that is not there is a refusal that names it, not a runner that was never started.
#[test]
fn a_program_that_is_not_there_is_refused() {
    let rig = rig();
    let spawner = rig.spawner(
        rig.tmp.path().join("missing"),
        in_place(),
        env(&[("PATH", "/usr/bin".as_ref())]),
    );
    let err = spawner.spawn(&rig.worker, &rig.run).unwrap_err();
    assert!(matches!(err, HostError::Spawn { .. }), "{err:?}");
}
