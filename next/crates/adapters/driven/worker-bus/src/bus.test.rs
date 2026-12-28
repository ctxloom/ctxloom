use std::net::TcpListener;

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

const VERSION: &str = "v2.14.10";

fn bus_expecting(dir: &Path, nats: &Path, sha256: Option<String>) -> Bus {
    let fs = real_fs();
    let keys = Arc::new(KeyFile::new(Arc::clone(&fs), &dir.join("bus").join("key")));
    let expected = Expected {
        version: VERSION.to_string(),
        sha256,
    };
    Bus::new(fs, nats, &dir.join("bus"), keys, Pings::default(), expected)
}

fn bus_with(dir: &Path, nats: &Path) -> Bus {
    bus_expecting(dir, nats, None)
}

const ANSWERS: &str = "echo 'nats-server: v2.14.10'";

/// A `nats-server` that is not there is named by its path, with what to do about it.
#[test]
fn a_missing_nats_server_is_named_with_what_to_do() {
    let dir = TestDir::new("worker-bus");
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
        .find(|l| l.starts_with("worker-bus-binary-missing"))
        .unwrap();
    assert!(message.contains("{ $path }") && message.contains("install ctxloom again"));
}

/// A file that cannot be run, and one that says no version, are named as unusable.
#[test]
fn a_nats_server_that_cannot_be_run_or_says_no_version_is_unusable() {
    let dir = TestDir::new("worker-bus");
    let plain = dir.path().join("plain");
    real_fs()
        .write_atomic(
            &plain,
            b"not a program",
            file_system::Perms::Exact(os::Mode::FILE),
        )
        .unwrap();
    for nats in [plain, program(dir.path(), "broken", "exit 3")] {
        let err = bus_with(dir.path(), &nats).prepare().unwrap_err();
        assert!(
            matches!(&err, BusError::BinaryUnusable { path, .. } if *path == nats.display().to_string()),
            "{err:?}"
        );
    }
}

/// A nats-server of another version is named with the version it says and the one wanted, and with what to do.
#[test]
fn a_nats_server_of_another_version_is_named_with_both_versions() {
    let dir = TestDir::new("worker-bus");
    let other = program(dir.path(), "other", "echo hello");
    let err = bus_with(dir.path(), &other).prepare().unwrap_err();
    assert_eq!(
        err,
        BusError::BinaryVersion {
            path: other.display().to_string(),
            found: "hello".to_string(),
            expected: VERSION.to_string()
        }
    );
    let message = EN_US
        .1
        .lines()
        .find(|l| l.starts_with("worker-bus-binary-version"))
        .unwrap();
    assert!(message.contains("{ $found }") && message.contains("{ $expected }"));
    assert!(message.contains("install ctxloom again"), "{message}");
}

/// A nats-server of the wanted version whose file is not the wanted one is named altered, with both checksums, and with
/// what to do; the file that is the wanted one is let through.
#[test]
fn a_nats_server_that_is_not_the_wanted_file_is_altered() {
    let dir = TestDir::new("worker-bus");
    let nats = program(dir.path(), "nats-server", ANSWERS);
    let wanted = "0".repeat(64);
    let err = bus_expecting(dir.path(), &nats, Some(wanted.clone()))
        .prepare()
        .unwrap_err();
    // The checksum of the file as it is: it names itself in the refusal.
    let BusError::BinaryAltered {
        path,
        found: actual,
        expected,
    } = &err
    else {
        panic!("{err:?}")
    };
    assert_eq!((path, expected), (&nats.display().to_string(), &wanted));
    assert_eq!(actual.len(), 64);
    assert_ne!(actual, &wanted);
    let message = EN_US
        .1
        .lines()
        .find(|l| l.starts_with("worker-bus-binary-altered"))
        .unwrap();
    assert!(message.contains("{ $found }") && message.contains("install ctxloom again"));
    bus_expecting(dir.path(), &nats, Some(actual.clone()))
        .prepare()
        .expect("the wanted file is let through");
}

/// What the program wants is the pin of the install: the version and the checksum of this machine.
#[test]
fn the_wanted_nats_server_is_the_pinned_one() {
    let expected = Expected::pinned();
    assert_eq!(expected.version, broker_pin::pinned_version());
    assert_eq!(
        expected.sha256.as_deref(),
        broker_pin::pinned_binary_sha256()
    );
    assert!(
        expected.sha256.is_some(),
        "a checksum is pinned on this machine"
    );
}

/// Prepared: the key is made, the config holds it and is 0600, the command line has no key and the url is the loopback's.
#[test]
fn prepare_writes_the_config_with_the_key_and_the_command_holds_none() {
    let dir = TestDir::new("worker-bus");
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
    let dir = TestDir::new("worker-bus");
    let nats = program(dir.path(), "nats-server", ANSWERS);
    let bus = bus_with(dir.path(), &nats);
    let first = bus.prepare().unwrap();
    assert_eq!(bus.prepare().unwrap().url, first.url);
}

/// When another has taken the port, the bus takes another and the record says so.
#[test]
fn a_bus_whose_port_was_taken_takes_another() {
    let dir = TestDir::new("worker-bus");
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
    let dir = TestDir::new("worker-bus");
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
