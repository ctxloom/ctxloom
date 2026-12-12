//! The station process's shell: its endpoint file, its listener, its status, and the verb run
//! against the stub link.

use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;
use site_station::{EndpointFile, EndpointRecord, RefusesEveryone, Usage};

use super::{drive, endpoint_path, status, FileEndpoint, Listener, NeverStopped};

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

/// `status` finds no station for a site that published nothing, one whose file names no loopback
/// address, and one whose file names an address nothing answers at; it finds one that listens.
#[test]
fn status_tells_a_listening_station_from_a_stale_or_absent_one() {
    let (root, home) = home();
    let fs = fs_of(&root);
    assert!(!status(&*fs, &home).0);
    let mut file = FileEndpoint::new(Arc::clone(&fs), &home);
    let listener = Listener::bind(Arc::new(RefusesEveryone)).unwrap();
    file.publish(&EndpointRecord::loopback(listener.port()))
        .unwrap();
    let (found, said) = status(&*fs, &home);
    assert!(found, "{said}");
    assert!(said.contains(&listener.port().to_string()));
    drop(listener);
    // A port nothing listens on: a bound-and-dropped one.
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = dead.local_addr().unwrap().port();
    drop(dead);
    file.publish(&EndpointRecord::loopback(port)).unwrap();
    assert!(!status(&*fs, &home).0, "a stale endpoint file");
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
    let exit = drive(&mut station, &NeverStopped, Duration::from_millis(1));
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
            "station",
            "--home",
            "/home/u/.ctxloom",
            "--site",
            "host-1",
            "--bootstrap",
            "/home/u/.ctxloom/station/bootstrap"
        ]
    );
}
