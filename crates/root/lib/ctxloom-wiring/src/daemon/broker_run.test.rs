//! The broker over real processes: the pinned nats-server (fetched by `just
//! nats-server`, found under `target/nats-server/<version>/` above the
//! crate), a fake server script, and the real supervisor between them on the
//! machine's clock. What a signal does to a process, what the server says
//! of its token and what it leaves on disk are real.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coded_diagnostic::Diagnostic;
use ctxloom_compose::daemon::files::DaemonFiles;
use ctxloom_compose::fixtures;

use super::super::broker_error::BrokerError;
use super::super::pid;
use super::super::supervise::{Ended, Phase, Seen};
use super::super::supervise_run::{machine_time, machine_wall, supervise, Start, Time};
use super::{config_text, jetstream_answers, pinned_version, sibling_of, Real};
use ctxloom_compose::daemon::Health;

fn is_file(path: &Path) -> bool {
    fixtures::fs()
        .metadata(path)
        .is_ok_and(|meta| meta.kind == file_system::Kind::File)
}

/// How long a test waits for something the machine does.
const PATIENCE: Duration = Duration::from_secs(40);

/// The pinned nats-server: under `target/nats-server/<version>/` of the
/// first directory above the crate that holds it, fetched by the tree's
/// own `scripts/nats-server.sh` when none does (a staged tree).
fn pinned_binary() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let under = |root: &Path| {
        root.join("target/nats-server")
            .join(pinned_version())
            .join("nats-server")
    };
    if let Some(found) = manifest.ancestors().map(under).find(|path| is_file(path)) {
        return found;
    }
    let root = manifest
        .ancestors()
        .find(|dir| is_file(&dir.join("scripts/nats-server.sh")))
        .expect("the tree has scripts/nats-server.sh");
    let fetched = std::process::Command::new(root.join("scripts/nats-server.sh"))
        .status()
        .expect("scripts/nats-server.sh runs");
    assert!(fetched.success(), "run `just nats-server` to fetch the pin");
    under(root)
}

/// What the fake server does at each start: counts itself, writes its pid,
/// and notes whether the broker's record was there when it started.
const SERVER: &str = r#"#!/bin/sh
d=$1
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1))
echo "$n" > "$d/count"
echo $$ > "$d/server.$n.pid"
if [ -e "$d/home/.ctxloom/daemon/broker" ]; then echo yes > "$d/saw.$n"; else echo no > "$d/saw.$n"; fi
exec sleep 600
"#;

/// A sibling that is not the pinned version.
const OLD_SIBLING: &str = "#!/bin/sh\necho 'nats-server: v0.0.1'\n";

/// Raises the supervisor's stop when dropped, so a test that fails (and
/// unwinds) still ends it.
struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct World {
    _root: file_system::Rooted,
    dir: PathBuf,
    server: PathBuf,
    files: DaemonFiles,
}

impl World {
    fn new() -> World {
        let root = fixtures::root();
        let dir = root.root().join("fake");
        fixtures::mkdirs(&dir);
        let server =
            fixture_program::install_program(&*fixtures::fs(), &dir.join("server"), SERVER)
                .expect("a fake server");
        let files = DaemonFiles::new(fixtures::fs(), &dir.join("home/.ctxloom"));
        World {
            _root: root,
            dir,
            server,
            files,
        }
    }

    fn daemon_dir(&self) -> PathBuf {
        self.dir.join("home/.ctxloom/daemon")
    }

    fn read(&self, name: &str) -> Option<String> {
        fixtures::fs().read_to_string(&self.dir.join(name)).ok()
    }

    fn server_starts(&self) -> u32 {
        self.read("count")
            .map_or(0, |n| n.trim().parse().unwrap_or(0))
    }

    fn server_pid(&self, nth: u32) -> Option<u32> {
        self.read(&format!("server.{nth}.pid"))?.trim().parse().ok()
    }

    /// Supervise the fake server with the broker `sibling` makes, while
    /// `during` runs; then stop the supervisor and say how it ended.
    fn supervised<R>(&self, sibling: &Path, during: impl FnOnce(&World) -> R) -> (Ended, R) {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let supervisor = scope.spawn(|| {
                let real = Real::new(&self.files, sibling.to_path_buf());
                let asked = || stop.load(Ordering::SeqCst);
                let now = machine_time(Instant::now());
                let look = |_: u32| Seen {
                    health: Health::Ready,
                    phase: Some(Phase::Serving),
                };
                let wait = |span: Duration| std::thread::sleep(span);
                broker_means!(real, &asked => broker);
                supervise(
                    &self.files,
                    &Start {
                        program: self.server.clone(),
                        args: vec![self.dir.display().to_string()],
                        stamp: "v0.0.0-test".to_string(),
                    },
                    &stop,
                    &Time {
                        wait: &wait,
                        now: &now,
                        wall: &machine_wall,
                        look: &look,
                        capture: &|_| Vec::new(),
                        broker: Some(&broker),
                    },
                    Duration::ZERO,
                    None,
                    &|| Ok(()),
                )
                .expect("the supervisor began")
            });
            let result = {
                let _stops = StopOnDrop(&stop);
                during(self)
            };
            (supervisor.join().expect("the supervisor ran"), result)
        })
    }
}

/// Wait until `what` holds, or fail naming it.
fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = found() {
            return value;
        }
        assert!(started.elapsed() < PATIENCE, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn mode_of(path: &std::path::Path) -> u32 {
    fixtures::fs()
        .metadata(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .mode
        .expect("unix modes")
        .bits()
        & 0o777
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

// The broker is up and answering JetStream before the server is spawned:
// when the fake server started, the broker's record was there.
#[test]
fn test_the_broker_is_ready_before_the_server_is_spawned() {
    let world = World::new();
    let sibling = pinned_binary();
    let (ended, ()) = world.supervised(&sibling, |world| {
        until("the server started", || world.read("saw.1"));
        assert_eq!(world.read("saw.1").as_deref(), Some("yes\n"));
        let record = world.files.broker_record().expect("a record");
        assert!(runtime().block_on(jetstream_answers(&record.url, &record.token)));
        assert_eq!(record.version, pinned_version());
        assert!(
            record.url.starts_with("nats://127.0.0.1:"),
            "{}",
            record.url
        );
    });
    assert_eq!(ended, Ended::Stopped);
}

// The record and the config hold the token: 0600 in a 0700 directory, never
// on the command line; both gone once the supervisor ends.
#[test]
fn test_the_broker_record_is_private_and_absent_after_the_stop() {
    let world = World::new();
    let sibling = pinned_binary();
    let daemon = world.daemon_dir();
    let (_, pid) = world.supervised(&sibling, |world| {
        let record = until("the record", || world.files.broker_record());
        assert_eq!(mode_of(&daemon.join("broker")), 0o600);
        assert_eq!(mode_of(&daemon.join("broker.conf")), 0o600);
        assert_eq!(mode_of(&daemon), 0o700);
        let pid = world.files.broker_pid().expect("its pid");
        let cmdline = fixtures::fs()
            .read(Path::new(&format!("/proc/{pid}/cmdline")))
            .expect("its cmdline");
        assert!(
            !String::from_utf8_lossy(&cmdline).contains(&record.token),
            "the token is on the command line"
        );
        world.files.broker_pid().expect("its pid")
    });
    assert!(world.files.broker_record().is_none(), "the record is gone");
    assert!(!fixtures::exists(daemon.join("broker")));
    assert!(!fixtures::exists(daemon.join("broker.conf")));
    assert!(!fixtures::exists(daemon.join("broker.pid")));
    assert!(pid::exited(pid), "no nats-server is left");
}

// A client that brings no token, or the wrong one, is refused; the right
// one is served.
#[test]
fn test_a_client_without_the_token_is_refused() {
    let world = World::new();
    let sibling = pinned_binary();
    world.supervised(&sibling, |world| {
        let record = until("the record", || world.files.broker_record());
        let rt = runtime();
        assert!(rt.block_on(async_nats::connect(&record.url)).is_err());
        assert!(!rt.block_on(jetstream_answers(&record.url, "not-the-token")));
        assert!(rt.block_on(jetstream_answers(&record.url, &record.token)));
    });
}

/// A broker killed outright is restarted on the SAME port with the SAME
/// token, and its record is unchanged: a client's reconnect retries the
/// address and credentials it first had. Its store is kept, not wiped.
#[test]
fn test_a_killed_broker_restarts_on_the_same_port_and_token_with_its_store_kept() {
    let world = World::new();
    let sibling = pinned_binary();
    world.supervised(&sibling, |world| {
        let before = until("the first record", || world.files.broker_record());
        let first = world.files.broker_pid().expect("its pid");
        let kept = world.files.broker_store_dir().join("kept-across-restarts");
        fixtures::put_mode(&kept, "cache", 0o600);
        pid::signal("-KILL", first).expect("killed");
        let second = until("a new broker", || {
            world.files.broker_pid().filter(|pid| *pid != first)
        });
        until("it answers on the old address", || {
            runtime()
                .block_on(jetstream_answers(&before.url, &before.token))
                .then_some(())
        });
        assert_ne!(second, first);
        assert_eq!(world.files.broker_record(), Some(before));
        assert!(fixtures::exists(&kept), "a restart does not wipe the store");
        assert!(pid::exited(first));
    });
}

// A server killed outright is restarted, and the broker is never touched:
// the same process, the same record.
#[test]
fn test_a_killed_server_leaves_the_broker_alone() {
    let world = World::new();
    let sibling = pinned_binary();
    world.supervised(&sibling, |world| {
        let before = until("the record", || world.files.broker_record());
        let first = until("the server", || world.server_pid(1));
        pid::signal("-KILL", first).expect("killed");
        until("the server restarted", || world.server_pid(2));
        assert_eq!(world.files.broker_record(), Some(before));
    });
    assert_eq!(world.server_starts(), 2);
}

// A supervisor that is stopped ends the server and then the broker: no
// nats-server is left, and a store the broker made is not kept for the next.
#[test]
fn test_a_stopped_supervisor_leaves_no_broker() {
    let world = World::new();
    let sibling = pinned_binary();
    let (ended, pid) = world.supervised(&sibling, |world| {
        until("the record", || world.files.broker_record());
        world.files.broker_pid().expect("its pid")
    });
    assert_eq!(ended, Ended::Stopped);
    assert!(pid::exited(pid));
    assert_eq!(world.files.broker_pid(), None);
}

// No sibling: the broker is given up on at once, with its coded reason
// recorded, and the server is started and supervised all the same.
#[test]
fn test_a_missing_sibling_is_given_up_and_the_server_runs() {
    let world = World::new();
    let absent = world.dir.join("nowhere/nats-server");
    world.supervised(&absent, |world| {
        let gave_up = until("the give-up", || world.files.broker_gave_up());
        assert_eq!(
            gave_up.code,
            BrokerError::Missing {
                path: String::new()
            }
            .code()
        );
        until("the server", || world.read("saw.1"));
        assert_eq!(world.read("saw.1").as_deref(), Some("no\n"));
        assert!(world.files.broker_record().is_none());
    });
}

// A sibling that is not the pinned version is refused, with its coded
// reason, and never run as a broker.
#[test]
fn test_a_sibling_of_another_version_is_refused() {
    let world = World::new();
    let old = fixture_program::install_program(
        &*fixtures::fs(),
        &world.dir.join("old-nats-server"),
        OLD_SIBLING,
    )
    .expect("a fake sibling");
    world.supervised(&old, |world| {
        let gave_up = until("the give-up", || world.files.broker_gave_up());
        assert_eq!(
            gave_up.code,
            BrokerError::Version {
                path: String::new(),
                found: String::new(),
                expected: String::new()
            }
            .code()
        );
        assert!(gave_up.why.contains("v0.0.1"), "{}", gave_up.why);
        assert!(gave_up.why.contains(pinned_version()), "{}", gave_up.why);
    });
}

// A broker an earlier supervisor left (killed outright, its pid recorded) is
// killed by the next, and the store it left is wiped, before anything starts.
#[test]
fn test_an_orphaned_broker_is_killed_and_its_store_wiped_at_the_next_start() {
    let world = World::new();
    let mut orphan = std::process::Command::new("sleep")
        .arg("600")
        .spawn()
        .expect("an orphan");
    world
        .files
        .record_broker_pid(orphan.id())
        .expect("recorded");
    world.files.make_broker_dirs().expect("dirs");
    let stale = world.files.broker_store_dir().join("stale-stream");
    fixtures::put_mode(&stale, "left over", 0o600);
    let absent = world.dir.join("nowhere/nats-server");
    world.supervised(&absent, |world| {
        until("the give-up", || world.files.broker_gave_up());
        assert!(!fixtures::exists(&stale), "the old store is wiped");
    });
    assert!(
        orphan.try_wait().expect("waited").is_some(),
        "the orphan was killed"
    );
    let _ = orphan.kill();
}

// The sibling is looked for beside the executable, never on PATH.
#[test]
fn test_the_sibling_is_beside_the_executable() {
    let exe = Path::new("/home/u/.local/lib/ctxloom/ctxloom");
    assert_eq!(
        sibling_of(exe),
        Path::new("/home/u/.local/lib/ctxloom").join(super::sibling_name())
    );
}

// The config says loopback, a port the server picks, the token, the store
// and log in the daemon directory, and bounded stores.
#[test]
fn test_the_config_binds_loopback_and_keeps_its_files_in_the_daemon_directory() {
    let world = World::new();
    let text = config_text(&world.files, "tok", None);
    assert!(text.contains("host: 127.0.0.1\n"), "{text}");
    assert!(text.contains("port: -1\n"), "{text}");
    assert!(
        config_text(&world.files, "tok", Some(4222)).contains("port: 4222\n"),
        "a restart keeps its port"
    );
    assert!(text.contains("token: \"tok\""), "{text}");
    assert!(text.contains(&world.files.broker_store_dir().display().to_string()));
    assert!(text.contains(&world.files.broker_log_path().display().to_string()));
    assert!(text.contains("max_file_store: 1GB"), "{text}");
    assert!(text.contains("max_memory_store: 64MB"), "{text}");
    assert!(!text.contains("0.0.0.0"));
}

// The pin names a version, and it is the one the sibling is held to.
#[test]
fn test_the_pin_names_a_version() {
    assert!(pinned_version().starts_with('v'), "{}", pinned_version());
}
