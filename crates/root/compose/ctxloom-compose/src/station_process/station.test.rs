//! The station process's shell: its lock probe, its stop flag, its host, and the verb run
//! against the stub link.

use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;

use super::{drive, site_lock_held, NeverUsed, StopOnSignal};

fn home() -> (file_system::Rooted, std::path::PathBuf) {
    let root = file_system::Rooted::temp().unwrap();
    let home = root.root().join("site");
    (root, home)
}

/// The file system over the same temporary root, for `home`.
fn fs_of(root: &file_system::Rooted) -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), root.root()).expect("an fs"))
}

/// The probe says no station holds a site that took no lock, and one that does while its lock
/// is held, and not again once the holder is dropped.
#[test]
fn the_probe_tells_a_held_site_lock_from_a_free_or_absent_one() {
    use site_station::SiteLock as _;
    let (root, home) = home();
    let fs = fs_of(&root);
    assert!(!site_lock_held(&fs, &home), "no lock file at all");
    let mut lock = super::FileSiteLock::new(Arc::clone(&fs), &home);
    lock.take().unwrap();
    assert!(site_lock_held(&fs, &home));
    drop(lock);
    assert!(!site_lock_held(&fs, &home), "the lock file stays, free");
}

/// Run against the stub link, the station is refused its attach: it exits with the refusal and
/// holds no attachment.
#[test]
fn the_station_against_the_stub_link_exits_refused() {
    let (root, home) = home();
    let fs = fs_of(&root);
    let mut station = site_station::Station::new(
        super::FileSiteLock::new(Arc::clone(&fs), &home),
        site_station::UnadmittedLink,
        super::ProcessClock::new(),
        NeverUsed,
        site_station::Config {
            idle_after: Duration::from_secs(900),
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
/// release, so the daemon's record does not outlive it.
#[test]
fn a_station_that_hears_a_signal_releases_its_attachment() {
    use site_station::{Link, StationError};
    struct Daemon(Arc<std::sync::Mutex<u32>>);
    impl Link for Daemon {
        fn attach(&mut self) -> Result<(), StationError> {
            Ok(())
        }
        fn release(&mut self) {
            *self.0.lock().unwrap() += 1;
        }
    }
    let (root, home) = home();
    let fs = fs_of(&root);
    let released = Arc::new(std::sync::Mutex::new(0));
    let mut station = site_station::Station::new(
        super::FileSiteLock::new(Arc::clone(&fs), &home),
        Daemon(Arc::clone(&released)),
        super::ProcessClock::new(),
        NeverUsed,
        site_station::Config {
            idle_after: Duration::from_secs(900),
        },
    );
    let (raise, signals) = os::Signals::fake(&[os::Signal::Terminate]);
    let stop = StopOnSignal::listening(move || Ok(signals), &[os::Signal::Terminate]).unwrap();
    assert_eq!(station.tick(stop.requested()), None, "attached");
    assert!(station.attached());
    raise.raise(os::Signal::Terminate);
    // The loop's own look at the flag, as `drive` takes it.
    let exit = drive(&mut station, &stop, Duration::from_millis(5));
    assert_eq!(exit, site_station::Exit::Stopped);
    assert_eq!(*released.lock().unwrap(), 1, "released once");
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
