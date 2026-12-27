use std::net::TcpListener;
use std::time::Duration;

use test_dir::TestDir;

use super::*;
use crate::key::KeyFile;
use crate::{diagnostic_samples, EN_US};

fn real_fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// A program that answers `--version` as a nats-server does, or as the body says.
fn program(dir: &Path, name: &str, body: &str) -> PathBuf {
    fixture_program::install_program(real_fs().as_ref(), &dir.join(name), body).unwrap()
}

fn bus_with(dir: &Path, nats: &Path) -> Bus {
    let fs = real_fs();
    let keys = Arc::new(KeyFile::new(Arc::clone(&fs), &dir.join("bus").join("key")));
    Bus::new(fs, nats, &dir.join("bus"), keys, Pings::default())
}

const ANSWERS: &str = "echo 'nats-server: v2.14.10'";

/// A `nats-server` that is not there is named by its path, with what to do about it.
#[test]
fn a_missing_nats_server_is_named_with_what_to_do() {
    let dir = TestDir::new("seat-bus");
    let missing = dir.path().join("nats-server");
    let err = bus_with(dir.path(), &missing).prepare().unwrap_err();
    assert_eq!(
        err,
        BusError::BinaryMissing {
            path: missing.display().to_string()
        }
    );
    assert!(err.to_string().contains(&missing.display().to_string()));
    let message = EN_US
        .1
        .lines()
        .find(|l| l.starts_with("seat-bus-binary-missing"))
        .unwrap();
    assert!(message.contains("{ $path }") && message.contains("install ctxloom again"));
}

/// A program that does not answer `--version` at all (here for five seconds) is not waited for: the check ends at its
/// bound, kills it, and names the bound, so that the supervisor goes on trying instead of hanging in its own start.
#[test]
fn a_nats_server_that_does_not_answer_its_version_is_not_waited_for() {
    let dir = TestDir::new("seat-bus");
    let silent = program(dir.path(), "silent", "exec sleep 5");
    let bus = bus_with(dir.path(), &silent).asking_version_within(Duration::from_millis(200));
    let began = std::time::Instant::now();
    let err = bus.prepare().unwrap_err();
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    assert!(
        matches!(&err, BusError::BinaryUnusable { ext_err_txt, .. } if ext_err_txt.contains("did not answer")),
        "{err:?}"
    );
}

/// A file that cannot be run, and one that is not a nats-server, are named as unusable.
#[test]
fn a_nats_server_that_cannot_be_run_or_is_not_one_is_unusable() {
    let dir = TestDir::new("seat-bus");
    let plain = dir.path().join("plain");
    real_fs()
        .write_atomic(
            &plain,
            b"not a program",
            file_system::Perms::Exact(os::Mode::FILE),
        )
        .unwrap();
    for nats in [
        plain,
        program(dir.path(), "other", "echo hello"),
        program(dir.path(), "broken", "exit 3"),
    ] {
        let err = bus_with(dir.path(), &nats).prepare().unwrap_err();
        assert!(
            matches!(&err, BusError::BinaryUnusable { path, .. } if *path == nats.display().to_string()),
            "{err:?}"
        );
    }
}

/// Prepared: the key is made, the config holds it and is 0600, the command line has no key and the url is the loopback's.
#[test]
fn prepare_writes_the_config_with_the_key_and_the_command_holds_none() {
    let dir = TestDir::new("seat-bus");
    let nats = program(dir.path(), "nats-server", ANSWERS);
    let bus = bus_with(dir.path(), &nats);
    let launch = bus.prepare().unwrap();
    let key = bus.keys.shared().unwrap().to_text();
    let conf = dir.path().join("bus").join("nats.conf");
    let written = real_fs().read_to_string(&conf).unwrap();
    assert!(written.contains(&*key));
    assert_eq!(
        real_fs().metadata(&conf).unwrap().mode.unwrap().bits() & 0o777,
        0o600
    );
    assert_eq!(launch.program, nats);
    assert_eq!(launch.args, [OsString::from("-c"), conf.into_os_string()]);
    let shown = format!("{launch:?} {:?}", launch.args);
    assert!(!shown.contains(&*key));
    assert!(launch.url.starts_with("nats://127.0.0.1:"));
    assert_eq!(bus.endpoint().as_deref(), Some(launch.url.as_str()));
}

/// A bus started again comes back where it was, when that port is free: its clients reconnect to the address they have.
#[test]
fn a_bus_started_again_keeps_its_port_while_it_is_free() {
    let dir = TestDir::new("seat-bus");
    let nats = program(dir.path(), "nats-server", ANSWERS);
    let bus = bus_with(dir.path(), &nats);
    let first = bus.prepare().unwrap();
    assert_eq!(bus.prepare().unwrap().url, first.url);
}

/// When another has taken the port, the bus takes another and the record says so.
#[test]
fn a_bus_whose_port_was_taken_takes_another() {
    let dir = TestDir::new("seat-bus");
    let nats = program(dir.path(), "nats-server", ANSWERS);
    let bus = bus_with(dir.path(), &nats);
    let first = bus.prepare().unwrap();
    let port: u16 = first.url.rsplit(':').next().unwrap().parse().unwrap();
    let _taken = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let second = bus.prepare().unwrap();
    assert_ne!(second.url, first.url);
    assert_eq!(bus.endpoint().as_deref(), Some(second.url.as_str()));
}

/// A key file that others can read stops the start, naming the file.
#[test]
fn an_exposed_key_stops_the_start() {
    let dir = TestDir::new("seat-bus");
    let nats = program(dir.path(), "nats-server", ANSWERS);
    let bus = bus_with(dir.path(), &nats);
    bus.prepare().unwrap();
    let key = dir.path().join("bus").join("key");
    real_fs().set_permissions(&key, os::Mode::FILE).unwrap();
    assert!(matches!(bus.prepare(), Err(BusError::KeyExposed { .. })));
}

/// Every error has a message that uses exactly its args, and every message has an error.
#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    let problems = coded_diagnostic::catalog::check(EN_US.0, EN_US.1, &diagnostic_samples());
    assert_eq!(problems, vec![]);
}
