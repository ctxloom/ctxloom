//! The site's lock on a file: held for a station's life, freed by the kernel at its death.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_system::Fs;
use site_station::{
    Config, EndpointFile, EndpointRecord, Exit, Link, SiteLock, Station, StationError, Usage,
};

use super::{FileSiteLock, ProcessClock};

fn fs_over(root: &std::path::Path) -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), root).expect("an fs"))
}

fn home_under(root: &std::path::Path) -> PathBuf {
    root.join("site")
}

/// Run in another process (see [`dying_holder`]): reads from its stdin the temporary root of the
/// site, takes the site's lock, says so, and holds it until it is killed. A plain run of the
/// suite gives it no stdin, and it does nothing.
#[test]
fn holder_process() {
    let mut root = String::new();
    if std::io::stdin().read_line(&mut root).unwrap_or(0) == 0 {
        return;
    }
    let root = PathBuf::from(root.trim_end());
    let mut lock = FileSiteLock::new(fs_over(&root), &home_under(&root));
    lock.take().expect("the lock is free at its start");
    println!("held");
    std::thread::sleep(Duration::from_secs(600));
}

/// Another process that holds the site's lock until it is killed: this test binary run as
/// `holder_process`, so killing it is a station dying with the lock held.
fn dying_holder(root: &std::path::Path) -> Child {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "station_process::site_lock_tests::holder_process",
            "--nocapture",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the test binary runs");
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{}", root.display()).unwrap();
    // Held open, so the holder's read is a line and not the end of input.
    std::mem::forget(stdin);
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(
        lines.any(|line| line.is_ok_and(|line| line == "held")),
        "the holder holds the lock"
    );
    child
}

/// A daemon that admits every attach.
struct Admits;

impl Link for Admits {
    fn attach(&mut self) -> Result<(), StationError> {
        Ok(())
    }

    fn release(&mut self) {}
}

struct NoFile;

impl EndpointFile for NoFile {
    fn publish(&mut self, _: &EndpointRecord) -> Result<(), String> {
        Ok(())
    }

    fn retract(&mut self) {}
}

struct Idle;

impl Usage for Idle {
    fn in_use(&self) -> bool {
        false
    }
}

fn station_of(root: &std::path::Path) -> Station<FileSiteLock, Admits, NoFile, ProcessClock, Idle> {
    Station::new(
        FileSiteLock::new(fs_over(root), &home_under(root)),
        Admits,
        NoFile,
        ProcessClock::new(),
        Idle,
        Config {
            idle_after: Duration::from_secs(900),
            endpoint: EndpointRecord::loopback(40123),
        },
    )
}

/// A station killed while it holds the site's lock frees it at once: a station started while it
/// lives is refused, and the next one attaches the moment the holder is dead, with no wait for
/// any lapse.
#[test]
fn test_a_station_killed_holding_the_lock_frees_it_at_once_and_the_next_station_attaches() {
    let root = file_system::Rooted::temp().unwrap();
    let mut holder = dying_holder(root.root());
    let mut refused = station_of(root.root());
    assert_eq!(
        refused.tick(false),
        Some(Exit::Failed(StationError::SiteHeld)),
        "a live holder keeps the site"
    );
    let killed = Instant::now();
    holder.kill().unwrap();
    holder.wait().unwrap();
    let mut next = station_of(root.root());
    assert_eq!(next.tick(false), None, "the next station attaches");
    assert!(next.attached());
    assert!(
        killed.elapsed() < Duration::from_secs(2),
        "at once, not after a bound"
    );
}

/// Two stations in ONE process (two open file descriptions) exclude each other: an `fcntl` lock,
/// which belongs to the process, would let both in. The lock is free again once its holder drops.
#[test]
fn test_a_second_station_in_one_process_is_refused_while_the_first_holds_the_site() {
    let root = file_system::Rooted::temp().unwrap();
    let mut first = FileSiteLock::new(fs_over(root.root()), &home_under(root.root()));
    let mut second = FileSiteLock::new(fs_over(root.root()), &home_under(root.root()));
    first.take().unwrap();
    assert_eq!(second.take(), Err(StationError::SiteHeld));
    drop(first);
    assert_eq!(second.take(), Ok(()));
}
