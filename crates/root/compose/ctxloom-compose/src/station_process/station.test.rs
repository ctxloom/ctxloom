//! The station process's shell: its endpoint file, its listener, its status, and the verb run
//! against the stub link.

use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;
use site_station::{EndpointFile, EndpointRecord, RefusesEveryone, Usage};

use super::{
    drive, endpoint_path, probe_endpoint, EndpointStatus, FileEndpoint, Listener, StopOnSignal,
};

fn home() -> (file_system::Rooted, std::path::PathBuf) {
    let root = file_system::Rooted::temp().unwrap();
    let home = root.root().join("site");
    (root, home)
}

/// The file system over the same temporary root, for `home`.
fn fs_of(root: &file_system::Rooted) -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), root.root()).expect("an fs"))
}

/// The endpoint file is written whole under the site's `station/` directory, read back as the
/// record, and gone once retracted.
#[test]
fn the_endpoint_file_is_published_read_back_and_retracted() {
    let (root, home) = home();
    let fs = fs_of(&root);
    let mut file = FileEndpoint::new(Arc::clone(&fs), &home);
    file.publish(&EndpointRecord::loopback(40123)).unwrap();
    let text = fs.read_to_string(&endpoint_path(&home)).unwrap();
    assert_eq!(
        EndpointRecord::parse(&text),
        Some(EndpointRecord::loopback(40123))
    );
    file.retract();
    assert!(!fs.exists(&endpoint_path(&home)).unwrap());
}

/// The probe finds no station for a site that published nothing or a file that names no loopback
/// address, finds a stale file for an address nothing answers at, and finds one that listens.
#[test]
fn the_probe_tells_a_listening_station_from_a_stale_or_absent_one() {
    let (root, home) = home();
    let fs = fs_of(&root);
    assert_eq!(probe_endpoint(&*fs, &home), EndpointStatus::Unpublished);
    let path = endpoint_path(&home);
    fs.create_dir_all(path.parent().unwrap(), os::Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(
        &path,
        b"not an endpoint",
        file_system::Perms::Exact(os::Mode::from_bits(0o600)),
    )
    .unwrap();
    assert_eq!(probe_endpoint(&*fs, &home), EndpointStatus::Unreadable);
    let mut file = FileEndpoint::new(Arc::clone(&fs), &home);
    let listener = Listener::bind(Arc::new(RefusesEveryone)).unwrap();
    file.publish(&EndpointRecord::loopback(listener.port()))
        .unwrap();
    assert_eq!(
        probe_endpoint(&*fs, &home),
        EndpointStatus::Listening(EndpointRecord::loopback(listener.port()))
    );
    drop(listener);
    // A port nothing listens on: a bound-and-dropped one.
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = dead.local_addr().unwrap().port();
    drop(dead);
    file.publish(&EndpointRecord::loopback(port)).unwrap();
    assert_eq!(
        probe_endpoint(&*fs, &home),
        EndpointStatus::Stale(EndpointRecord::loopback(port)),
        "a stale endpoint file"
    );
}

/// The listener is bound to loopback alone, and a connected client is use, which ends when it
/// closes.
#[test]
fn the_listener_is_loopback_and_a_connected_client_is_use() {
    let listener = Listener::bind(Arc::new(RefusesEveryone)).unwrap();
    let usage = listener.usage();
    assert!(!usage.in_use());
    let client = TcpStream::connect(("127.0.0.1", listener.port())).unwrap();
    let mut waited = 0;
    while !usage.in_use() && waited < 200 {
        std::thread::sleep(Duration::from_millis(10));
        waited += 1;
    }
    assert!(usage.in_use(), "a client is connected");
    drop(client);
    let mut waited = 0;
    while usage.in_use() && waited < 200 {
        std::thread::sleep(Duration::from_millis(10));
        waited += 1;
    }
    assert!(!usage.in_use(), "the client closed");
}

/// Run against the stub link, the station is refused its attach: it exits with the refusal and
/// publishes no endpoint.
#[test]
fn the_station_against_the_stub_link_exits_refused_and_publishes_nothing() {
    let (root, home) = home();
    let fs = fs_of(&root);
    let listener = Listener::bind(Arc::new(RefusesEveryone)).unwrap();
    let mut station = site_station::Station::new(
        site_station::UnadmittedLink,
        FileEndpoint::new(Arc::clone(&fs), &home),
        super::ProcessClock::new(),
        listener.usage(),
        site_station::Config {
            idle_after: Duration::from_secs(900),
            endpoint: EndpointRecord::loopback(listener.port()),
        },
    );
    let exit = drive(
        &mut station,
        &StopOnSignal::never(),
        Duration::from_millis(1),
    );
    assert_eq!(
        exit,
        site_station::Exit::Failed(site_station::StationError::Unadmitted)
    );
    assert!(!fs.exists(&endpoint_path(&home)).unwrap());
}

/// The station's arguments carry the site, its home and the bootstrap's file, behind the verb.
#[test]
fn the_hosts_start_the_station_verb_with_its_site_home_and_bootstrap_file() {
    let hosts = super::ProcessStationHosts {
        fs: Arc::new(file_system::Os::without_cwd(
            os::host(),
            std::io::Error::other("a test"),
        )),
        program: "/bin/ctxloom".into(),
        home: "/home/u/.ctxloom".into(),
        env: Vec::new(),
    };
    let args: Vec<String> = hosts
        .args(
            "host-1",
            std::path::Path::new("/home/u/.ctxloom/station/bootstrap"),
        )
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "station-process",
            "--home",
            "/home/u/.ctxloom",
            "--site",
            "host-1",
            "--bootstrap",
            "/home/u/.ctxloom/station/bootstrap"
        ]
    );
}

/// SIGTERM and SIGINT raise the stop flag; a signal outside the set does not, and nothing does
/// before one arrives.
#[test]
fn sigterm_and_sigint_raise_the_stop_flag_and_other_signals_do_not() {
    for (signal, raises) in [
        (os::Signal::Terminate, true),
        (os::Signal::Interrupt, true),
        (os::Signal::Hangup, false),
    ] {
        let (raise, signals) = os::Signals::fake(&[
            os::Signal::Terminate,
            os::Signal::Interrupt,
            os::Signal::Hangup,
        ]);
        let stop = StopOnSignal::listening(
            move || Ok(signals),
            &[os::Signal::Terminate, os::Signal::Interrupt],
        )
        .unwrap();
        assert!(!stop.requested(), "nothing was raised");
        raise.raise(signal);
        let mut waited = 0;
        while stop.requested() != raises && waited < 200 {
            std::thread::sleep(Duration::from_millis(10));
            waited += 1;
        }
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(stop.requested(), raises, "{signal:?}");
    }
}

/// A station that holds an attachment and hears SIGTERM stops on its next look: it sends its
/// release and takes its endpoint away, so the daemon is not left to lapse it.
#[test]
fn a_station_that_hears_a_signal_releases_its_attachment_and_retracts_its_endpoint() {
    use site_station::{Attachment, Link, StationError};
    struct Daemon(Arc<std::sync::Mutex<Vec<u32>>>);
    impl Link for Daemon {
        fn attach(&mut self) -> Result<Attachment, StationError> {
            Ok(Attachment {
                epoch: 4,
                ttl_seconds: 30,
            })
        }
        fn renew(&mut self, _: &Attachment) -> Result<(), StationError> {
            Ok(())
        }
        fn release(&mut self, attachment: &Attachment) {
            self.0.lock().unwrap().push(attachment.epoch);
        }
    }
    let (root, home) = home();
    let fs = fs_of(&root);
    let released = Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = Listener::bind(Arc::new(RefusesEveryone)).unwrap();
    let mut station = site_station::Station::new(
        Daemon(Arc::clone(&released)),
        FileEndpoint::new(Arc::clone(&fs), &home),
        super::ProcessClock::new(),
        listener.usage(),
        site_station::Config {
            idle_after: Duration::from_secs(900),
            endpoint: EndpointRecord::loopback(listener.port()),
        },
    );
    let (raise, signals) = os::Signals::fake(&[os::Signal::Terminate]);
    let stop = StopOnSignal::listening(move || Ok(signals), &[os::Signal::Terminate]).unwrap();
    assert_eq!(station.tick(stop.requested()), None, "attached");
    assert!(fs.exists(&endpoint_path(&home)).unwrap());
    raise.raise(os::Signal::Terminate);
    // The loop's own look at the flag, as `drive` takes it.
    let exit = drive(&mut station, &stop, Duration::from_millis(5));
    assert_eq!(exit, site_station::Exit::Stopped);
    assert_eq!(
        *released.lock().unwrap(),
        [4],
        "released once, at its epoch"
    );
    assert!(
        !fs.exists(&endpoint_path(&home)).unwrap(),
        "its endpoint is gone"
    );
}

/// A station that is superseded or lost takes away only the endpoint it published: a successor
/// that has published to the same path since keeps its own, and the retracting station's file
/// is gone once it is the one named.
#[test]
fn retract_deletes_only_the_endpoint_this_station_published() {
    let (root, home) = home();
    let fs = fs_of(&root);
    let mut old = FileEndpoint::new(Arc::clone(&fs), &home);
    let mut successor = FileEndpoint::new(Arc::clone(&fs), &home);
    old.publish(&EndpointRecord::loopback(40001)).unwrap();
    successor.publish(&EndpointRecord::loopback(40002)).unwrap();
    old.retract();
    let text = fs.read_to_string(&endpoint_path(&home)).unwrap();
    assert_eq!(
        EndpointRecord::parse(&text),
        Some(EndpointRecord::loopback(40002)),
        "the successor's endpoint stands"
    );
    successor.retract();
    assert!(!fs.exists(&endpoint_path(&home)).unwrap());
    // A station that published nothing retracts nothing, a file or no file.
    let mut never = FileEndpoint::new(Arc::clone(&fs), &home);
    successor.publish(&EndpointRecord::loopback(40003)).unwrap();
    never.retract();
    assert!(fs.exists(&endpoint_path(&home)).unwrap());
}

/// The endpoint file is private to its user (0600) under a directory only its user enters
/// (0700): it names a loopback port a rogue process would like to find.
#[test]
fn the_endpoint_file_is_0600_in_a_0700_directory() {
    let (root, home) = home();
    let fs = fs_of(&root);
    FileEndpoint::new(Arc::clone(&fs), &home)
        .publish(&EndpointRecord::loopback(40123))
        .unwrap();
    let file = fs.metadata(&endpoint_path(&home)).unwrap();
    let dir = fs.metadata(endpoint_path(&home).parent().unwrap()).unwrap();
    assert_eq!(
        file.mode.map(os::Mode::bits).map(|b| b & 0o777),
        Some(0o600)
    );
    assert_eq!(dir.mode.map(os::Mode::bits).map(|b| b & 0o777), Some(0o700));
}

/// The daemon's host writes the bootstrap token to a 0600 file under a 0700 `station/`
/// directory, starts the program with the station verb's arguments naming that file, and says
/// the process's pid; the token is the file's whole content, and a program that cannot start is
/// an error, not a pid.
#[test]
fn the_host_writes_a_private_bootstrap_file_and_spawns_the_program_with_it() {
    use daemon_application::StationHosts as _;
    // A program that starts and exits at once, where the host has one.
    let (root, home) = home();
    let fs = fs_of(&root);
    if !fs
        .exists(std::path::Path::new("/bin/true"))
        .unwrap_or(false)
    {
        return;
    }
    let hosts = super::ProcessStationHosts {
        fs: Arc::clone(&fs),
        program: "/bin/true".into(),
        home: home.clone(),
        env: Vec::new(),
    };
    let token = run_ports::Token::from_bytes([0x42; 32]);
    let pid = hosts.start("host-1", &token).unwrap();
    assert!(pid > 0);
    let file = home.join(super::STATION_DIR).join("bootstrap");
    assert_eq!(fs.read_to_string(&file).unwrap(), token.to_text().as_str());
    let (file_mode, dir_mode) = (
        fs.metadata(&file).unwrap().mode.map(os::Mode::bits),
        fs.metadata(&home.join(super::STATION_DIR))
            .unwrap()
            .mode
            .map(os::Mode::bits),
    );
    assert_eq!(file_mode.map(|b| b & 0o777), Some(0o600));
    assert_eq!(dir_mode.map(|b| b & 0o777), Some(0o700));

    let missing = super::ProcessStationHosts {
        program: "/no/such/ctxloom".into(),
        ..hosts
    };
    assert!(missing.start("host-1", &token).is_err());
}
