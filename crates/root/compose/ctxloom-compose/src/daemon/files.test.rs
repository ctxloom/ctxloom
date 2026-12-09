//! The daemon's files under a temporary home (S7: never the real one).

use std::time::Duration;

use file_system::Rooted;
use run_ports::{Discovery, PublicCert, Token};

use super::{instance_lock_path, DaemonFiles, Unheld};
use crate::fixtures;

fn home() -> (Rooted, std::path::PathBuf) {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    (root, home)
}

fn files(_root: &Rooted, home: &std::path::Path) -> DaemonFiles {
    DaemonFiles::new(fixtures::fs(), home)
}

fn sample() -> Discovery {
    Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 7,
        endpoint: "https://127.0.0.1:4242".to_string(),
        cert: PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: Token::from_bytes([7; 32]),
        home: "/home/u".to_string(),
    }
}

// The daemon cluster's cap (owner ruling, 2026-11-18): a lock another holds
// is told apart from one that cannot be taken at all (its directory cannot
// be made), so a daemon that cannot start says so, and its spawner stops
// waiting for it.
#[test]
fn a_lock_another_holds_is_told_apart_from_one_that_cannot_be_taken() {
    let (root, home) = home();
    let files = files(&root, &home);
    let _held = files
        .take_instance(Duration::ZERO)
        .expect("the first holds it");
    assert_eq!(
        files.take_instance(Duration::ZERO).err(),
        Some(Unheld::Held {
            lock: instance_lock_path(&home, None).display().to_string()
        }),
        "a second finds it held"
    );
    let (root, home) = self::home();
    fixtures::mkdirs(&home);
    fixtures::put_mode(home.join("daemon"), "not a directory", 0o644);
    let blocked = self::files(&root, &home);
    assert!(
        matches!(
            blocked.take_instance(Duration::ZERO),
            Err(Unheld::Failed { .. })
        ),
        "a lock whose directory cannot be made is not held by anyone"
    );
}

#[test]
fn the_single_instance_lock_is_one_holder_at_a_time() {
    let (root, home) = home();
    let files = files(&root, &home);
    let held = files
        .hold_instance(Duration::ZERO)
        .expect("the first holds it");
    assert!(
        files.hold_instance(Duration::ZERO).is_none(),
        "a second is not"
    );
    drop(held);
    assert!(
        files.hold_instance(Duration::ZERO).is_some(),
        "the lock dies with its holder"
    );
    assert!(files.dir().ends_with(".ctxloom/daemon"));
}

#[test]
fn the_discovery_is_published_private_and_withdrawn() {
    let (root, home) = home();
    let files = files(&root, &home);
    assert_eq!(files.discovery(), None);
    files.publish(&sample()).unwrap();
    assert_eq!(files.discovery(), Some(sample()));
    let fs = fixtures::fs();
    let path = files.dir().join(run_ports::DISCOVERY_FILE);
    // Mode bits are unix's alone.
    if os::host().flavor() == os::Flavor::Unix {
        assert_eq!(fs.metadata(&path).unwrap().mode.unwrap().bits(), 0o600);
        assert_eq!(
            fs.metadata(files.dir()).unwrap().mode.unwrap().bits(),
            0o700
        );
    }
    files.withdraw_own(&sample());
    assert_eq!(files.discovery(), None);
    files.withdraw_own(&sample());
}

// The mode is the file's own after every publish, not only the first: a
// discovery file left wide (an older install's, or another tool's) is
// narrowed to 0600 when it is replaced. (The directory's narrowing is
// `the_discovery_is_published_into_a_private_directory_whoever_made_it`'s.)
#[test]
fn a_published_discovery_narrows_a_wider_file_to_owner_only() {
    if os::host().flavor() != os::Flavor::Unix {
        return;
    }
    let (root, home) = home();
    let files = files(&root, &home);
    let path = files.discovery_path();
    fixtures::mkdirs(files.dir());
    fixtures::put_mode(&path, "an older file", 0o644);
    files.publish(&sample()).unwrap();
    let fs = fixtures::fs();
    assert_eq!(fs.metadata(&path).unwrap().mode.unwrap().bits(), 0o600);
    assert_eq!(files.discovery(), Some(sample()));
}

// What cannot be read is no discovery: bytes that are not the message, and
// the first half of a real one (a daemon cut off while writing), are the
// daemon's absence, never an error and never a half-trusted record.
#[test]
fn a_discovery_file_that_is_garbled_or_cut_short_is_none() {
    let (root, home) = home();
    let files = files(&root, &home);
    let path = files.discovery_path();
    fixtures::mkdirs(files.dir());
    fixtures::put_mode(&path, "not a discovery", 0o600);
    assert_eq!(files.discovery(), None, "garbled");
    let whole = sample().to_record().unwrap().encode();
    fixtures::fs()
        .write_atomic(
            &path,
            &whole[..whole.len() / 2],
            file_system::Perms::Exact(os::Mode::from_bits(0o600)),
        )
        .unwrap();
    assert_eq!(files.discovery(), None, "cut short");
    files.publish(&sample()).unwrap();
    assert_eq!(files.discovery(), Some(sample()), "a real one is read");
}

// The upcaster at the file: the discovery file an older daemon wrote (one
// protobuf message) is still the daemon's advertisement, so a daemon running
// when its client is upgraded is found.
#[test]
fn a_discovery_file_an_older_daemon_wrote_is_still_read() {
    use prost::Message;
    let (root, home) = home();
    let files = files(&root, &home);
    let found = sample();
    let old = daemon_proto::v1::Discovery {
        format: 1,
        pid: found.pid,
        endpoint: found.endpoint.clone(),
        certificate: found.cert.der().to_vec(),
        bearer: found.bearer.to_text().to_string(),
        started_at: None,
        stamp: found.stamp.clone(),
        home: found.home.clone(),
    };
    // The directory an older daemon made, private as it was (a publish makes
    // one so); its file is then the older message.
    files.publish(&found).unwrap();
    fixtures::fs()
        .write_atomic(
            &files.discovery_path(),
            &old.encode_to_vec(),
            file_system::Perms::Exact(os::Mode::from_bits(0o600)),
        )
        .unwrap();
    assert_eq!(files.discovery(), Some(found));
}

// A record wider than owner-only could have been written by another user
// and holds the bearer: it is no daemon, never read.
#[test]
fn a_discovery_record_wider_than_owner_only_is_none() {
    if os::host().flavor() != os::Flavor::Unix {
        return;
    }
    let (root, home) = home();
    let files = files(&root, &home);
    files.publish(&sample()).unwrap();
    let path = files.discovery_path();
    let fs = fixtures::fs();
    fs.set_permissions(&path, os::Mode::from_bits(0o644))
        .unwrap();
    assert_eq!(files.discovery(), None);
}

// M11: a daemon that exits takes its own advertisement down, and never one
// another daemon published over it.
#[test]
fn a_daemon_withdraws_its_own_advertisement_and_never_anothers() {
    let (root, home) = home();
    let files = files(&root, &home);
    let other = Discovery {
        pid: 8,
        bearer: Token::from_bytes([8; 32]),
        ..sample()
    };
    files.publish(&sample()).unwrap();
    files.withdraw_own(&other);
    assert_eq!(files.discovery(), Some(sample()), "another's is left");
    files.withdraw_own(&sample());
    assert_eq!(files.discovery(), None, "its own is withdrawn");
    files.withdraw_own(&sample());
}

// The single-instance lock makes the directory first, with the default mode: the
// publish holds it to 0700 all the same.
#[test]
fn the_discovery_is_published_into_a_private_directory_whoever_made_it() {
    let (root, home) = home();
    let files = files(&root, &home);
    let _held = files.hold_instance(Duration::ZERO).expect("held");
    files.publish(&sample()).unwrap();
    if os::host().flavor() == os::Flavor::Unix {
        let fs = fixtures::fs();
        assert_eq!(
            fs.metadata(files.dir()).unwrap().mode.unwrap().bits(),
            0o700
        );
    }
}

#[test]
fn the_log_is_in_the_daemons_directory() {
    let (root, home) = home();
    let files = files(&root, &home);
    assert!(files.log_path().ends_with(".ctxloom/daemon/daemon.log"));
}

#[test]
fn the_instance_lock_is_where_the_override_says_and_the_discovery_beside_it() {
    let (root, home) = home();
    let shared = root.root().join("instance");
    assert_eq!(
        instance_lock_path(&home, None),
        home.join("daemon/daemon.lock")
    );
    assert_eq!(
        instance_lock_path(&home, Some(&shared)),
        shared.join("daemon.lock")
    );
    let files = DaemonFiles::with_instance(
        fixtures::fs(),
        &home,
        instance_lock_path(&home, Some(&shared)),
    );
    files.publish(&sample()).unwrap();
    let fs = fixtures::fs();
    assert!(fs.exists(&shared.join("daemon.discovery")).unwrap());
    assert!(!fs.exists(&home.join("daemon/daemon.discovery")).unwrap());
    assert_eq!(files.dir(), home.join("daemon"));
}

// Two ctxloom homes of one account share its one lock: one holder.
#[test]
fn two_homes_on_one_instance_lock_are_one_holder() {
    let (root, home) = home();
    let other = root.root().join("other");
    let lock = instance_lock_path(&home, Some(&root.root().join("instance")));
    let first = DaemonFiles::with_instance(fixtures::fs(), &home, lock.clone());
    let second = DaemonFiles::with_instance(fixtures::fs(), &other, lock);
    let _held = first
        .hold_instance(Duration::ZERO)
        .expect("the first holds it");
    assert!(second.hold_instance(Duration::ZERO).is_none());
}

// The replaced-lock gap: a lock file removed, or replaced, under its holder
// excludes nobody, so the holder is told it no longer holds the lock.
#[test]
fn a_lock_file_replaced_or_removed_under_its_holder_is_no_longer_held() {
    let (root, home) = home();
    let files = files(&root, &home);
    let fs = fixtures::fs();
    let lock = home.join("daemon/daemon.lock");
    let held = files.hold_instance(Duration::ZERO).expect("held");
    assert!(files.still_holds(&held), "its own file is there");
    fs.remove_file(&lock).unwrap();
    assert!(!files.still_holds(&held), "removed");
    let replaced = files
        .hold_instance(Duration::ZERO)
        .expect("a new file, a new lock");
    assert!(!files.still_holds(&held), "replaced by another");
    assert!(files.still_holds(&replaced));
}

// OD-60: a daemon whose home is deleted exits, the single-instance lock
// elsewhere or not; so its files say when the home's ctxloom directory is
// gone, and only then.
#[test]
fn the_home_is_gone_only_once_its_ctxloom_directory_is() {
    let (root, home) = home();
    let fs = fixtures::fs();
    let elsewhere = root.root().join("account");
    let files = DaemonFiles::with_instance(
        fs.clone(),
        &home,
        instance_lock_path(&home, Some(&elsewhere)),
    );
    let _held = files.hold_instance(Duration::ZERO).expect("held");
    fs.create_dir_all(&home, os::Mode::from_bits(0o700))
        .unwrap();
    assert!(!files.home_gone(), "its home is there");
    fs.remove_dir_all(&home).unwrap();
    assert!(files.home_gone(), "its home was removed");
    assert!(
        fs.exists(&elsewhere.join("daemon.lock")).unwrap(),
        "the lock elsewhere is left"
    );
}

// A daemon that holds the lock and advertises itself but does not answer
// its health check is the silent holder `daemon status` reports; one that
// answers, one whose lock is free (a stale file left by a killed daemon)
// and one that advertises nothing are not.
#[test]
fn a_silent_holder_is_an_advertised_daemon_that_holds_the_lock_and_does_not_answer() {
    let (root, home) = home();
    let files = files(&root, &home);
    assert_eq!(files.silent_holder(|_| false), None, "nothing advertised");
    files.publish(&sample()).unwrap();
    assert_eq!(
        files.silent_holder(|_| false),
        None,
        "its lock is free: a stale file"
    );
    let held = files.hold_instance(Duration::ZERO).expect("held");
    assert_eq!(files.silent_holder(|_| true), None, "it answers");
    assert_eq!(files.silent_holder(|_| false), Some(sample()));
    drop(held);
}

// The test-support switch files are read from the daemon's directory: each
// is its file's presence or its one line, and none is there until a test
// writes it.
#[test]
fn the_switch_files_say_what_they_hold_and_nothing_when_absent() {
    let (root, home) = home();
    let files = files(&root, &home);
    fixtures::mkdirs(files.path("x").parent().unwrap());
    let put = |name: &str, text: &str| fixtures::put_mode(files.path(name), text, 0o644);

    assert!(!files.deaf_to_stop() && !files.wedge_loop());
    assert!(files.alarms_held_at().is_none());
    assert!(files.idle_override().is_none());
    assert!(files.start_up_fails().is_none());
    assert!(!files.take_die_after_apply());

    put("test-deaf-to-stop", "");
    put("test-wedge-loop", "");
    assert!(files.deaf_to_stop() && files.wedge_loop());

    put("test-hold-alarms", "1700000000\n");
    assert_eq!(files.alarms_held_at(), Some(1_700_000_000));
    put("test-hold-alarms", "soon");
    assert_eq!(files.alarms_held_at(), None, "no number holds nothing");

    put("test-idle-seconds", "0");
    assert_eq!(files.idle_override(), Some(Duration::ZERO));
    put("test-idle-seconds", "42");
    assert_eq!(files.idle_override(), Some(Duration::from_secs(42)));
    put("test-idle-seconds", "later");
    assert_eq!(files.idle_override(), None);
    put("test-start-up-fails", "disk on fire\n");
    assert_eq!(files.start_up_fails().as_deref(), Some("disk on fire"));

    put("test-die-after-apply", "");
    assert!(files.take_die_after_apply());
    assert!(!files.take_die_after_apply(), "taken once");
}

// `test-die-at` is taken only by the step it names, and only once.
#[test]
fn the_die_at_switch_is_taken_by_its_own_step_alone() {
    let (root, home) = home();
    let files = files(&root, &home);
    fixtures::mkdirs(files.path("x").parent().unwrap());
    fixtures::put_mode(files.path("test-die-at"), "turn\n", 0o644);
    assert!(!files.take_die_at("hook"), "another step's");
    assert!(
        fixtures::exists(files.path("test-die-at")),
        "left for its own"
    );
    assert!(files.take_die_at("turn"));
    assert!(!files.take_die_at("turn"), "taken once");
}

// A hold waits while the file names its point and returns once it does not;
// it holds nothing for another point.
#[test]
fn a_hold_waits_only_while_the_file_names_its_point() {
    let (root, home) = home();
    let files = files(&root, &home);
    fixtures::mkdirs(files.path("x").parent().unwrap());
    let hold = files.path("test-hold-at");
    fixtures::put_mode(&hold, "renamed", 0o644);
    let start = std::time::Instant::now();
    files.hold_at("staged");
    assert!(start.elapsed() < Duration::from_secs(5), "another point");
    let releaser = {
        let hold = hold.clone();
        let fs = fixtures::fs();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            fs.remove_file(&hold).unwrap();
        })
    };
    let start = std::time::Instant::now();
    files.hold_at("renamed");
    assert!(
        start.elapsed() >= Duration::from_millis(50),
        "it waited for the file to go"
    );
    releaser.join().unwrap();
}

// The gone home is named as a person reads it, once it is gone.
#[test]
fn the_gone_home_is_named_only_once_it_is_gone() {
    let (root, home) = home();
    let files = files(&root, &home);
    fixtures::mkdirs(&home);
    assert_eq!(files.gone_home(), None);
    fixtures::fs().remove_dir_all(&home).unwrap();
    assert_eq!(files.gone_home(), Some(home.display().to_string()));
}

// A supervisor holds its own lock and records its pid beside it: it is found
// only while that lock is held by another, so a pid a killed supervisor left
// is no supervisor (and its number, reused, is never signalled). The
// single-instance lock is the server's and says nothing of the supervisor: a
// server orphaned by a killed supervisor holds it with no supervisor, and a
// supervisor whose server crashed holds none.
#[test]
fn a_supervisor_is_its_recorded_pid_while_another_holds_the_supervisor_lock() {
    let (root, home) = home();
    let files = files(&root, &home);
    assert_eq!(files.supervisor(), None, "nothing recorded");
    files.record_supervisor(4242).unwrap();
    assert_eq!(files.supervisor(), None, "recorded, but the lock is free");
    let server = files.hold_instance(Duration::ZERO).expect("the server");
    assert_eq!(
        files.supervisor(),
        None,
        "an orphaned server's instance lock is no supervisor's"
    );
    drop(server);
    let _supervision = files
        .take_supervision(Duration::ZERO)
        .expect("the supervisor lock");
    assert_eq!(
        files.supervisor(),
        Some(4242),
        "found by its lock, the instance lock free"
    );
}

// One supervisor runs per daemon directory: a second finds the supervisor
// lock held, told apart from a lock that cannot be had at all, and the
// single-instance lock (the server's) is another lock altogether.
#[test]
fn a_second_supervisor_finds_the_supervisor_lock_held() {
    let (root, home) = home();
    let files = files(&root, &home);
    let _first = files.take_supervision(Duration::ZERO).expect("the first");
    assert!(
        matches!(
            files.take_supervision(Duration::ZERO),
            Err(Unheld::Held { .. })
        ),
        "the second is told another holds it"
    );
    assert!(
        files.hold_instance(Duration::ZERO).is_some(),
        "the supervisor lock is not the instance lock"
    );
}

// The server's pid is recorded while it runs and cleared when it is gone.
#[test]
fn the_servers_pid_is_recorded_and_cleared() {
    let (root, home) = home();
    let files = files(&root, &home);
    assert_eq!(files.server_pid(), None);
    files.record_server(Some(77)).unwrap();
    assert_eq!(files.server_pid(), Some(77));
    files.record_server(None).unwrap();
    assert_eq!(files.server_pid(), None);
    files.record_server(None).unwrap();
}

// A supervisor ending clears the pids it recorded, and only its own: a pid a
// later supervisor recorded is left, so the one that ends last cannot erase
// the one that serves.
#[test]
fn a_supervisor_clears_only_the_pids_it_recorded() {
    let (root, home) = home();
    let files = files(&root, &home);
    files.record_supervisor(4242).unwrap();
    files.record_server(Some(77)).unwrap();
    files.clear_supervisor(1);
    assert_eq!(files.server_pid(), Some(77), "another's are left");
    let _held = files
        .take_supervision(Duration::ZERO)
        .expect("the supervisor lock");
    assert_eq!(files.supervisor(), Some(4242));
    files.clear_supervisor(4242);
    assert_eq!(files.supervisor(), None);
    assert_eq!(files.server_pid(), None);
}

fn gave_up(stamp: &str) -> super::GiveUp {
    super::GiveUp {
        stamp: stamp.to_string(),
        at_unix_seconds: 1_796_638_500,
        why: "5 crashes in a row".to_string(),
    }
}

// The give-up record is written 0600 in the 0700 daemon directory, read back
// whole, and cleared (clearing none is no failure).
#[test]
fn a_give_up_is_recorded_private_read_back_and_cleared() {
    let (root, home) = home();
    let files = files(&root, &home);
    assert_eq!(files.give_up(), None, "nothing recorded");
    files.clear_give_up().expect("clearing none is no failure");
    files.record_give_up(&gave_up("v1")).unwrap();
    assert_eq!(files.give_up(), Some(gave_up("v1")));
    if os::host().flavor() == os::Flavor::Unix {
        let path = files.dir().join(super::GIVE_UP_FILE);
        let mode = fixtures::fs().metadata(&path).unwrap().mode.unwrap();
        assert_eq!(mode.bits(), 0o600);
    }
    files.record_give_up(&gave_up("v2")).unwrap();
    assert_eq!(files.give_up(), Some(gave_up("v2")), "the later one stands");
    files.clear_give_up().unwrap();
    assert_eq!(files.give_up(), None);
}

// A file that is no record (a half-written or foreign one) is none, never a
// refusal.
#[test]
fn a_give_up_file_that_is_garbage_reads_as_none() {
    let (root, home) = home();
    let files = files(&root, &home);
    fixtures::mkdirs(files.dir());
    fixtures::put_mode(files.path(super::GIVE_UP_FILE), "garbage", 0o600);
    assert_eq!(files.give_up(), None);
}

// The build whose start last purged the snapshots is recorded beside the
// log, whole, and read back; nothing is recorded until a purge says so.
#[test]
fn the_build_that_last_purged_snapshots_is_recorded_and_read_back() {
    let (root, home) = home();
    let files = files(&root, &home);
    assert_eq!(files.snapshot_build(), None, "none recorded yet");
    files.record_snapshot_build("v0.7.0-aaaaaaa").unwrap();
    assert_eq!(files.snapshot_build().as_deref(), Some("v0.7.0-aaaaaaa"));
    files.record_snapshot_build("v0.7.0-bbbbbbb").unwrap();
    assert_eq!(
        files.snapshot_build().as_deref(),
        Some("v0.7.0-bbbbbbb"),
        "the newer build replaces it"
    );
}

#[test]
fn the_snapshot_build_file_is_the_users_alone() {
    let (root, home) = home();
    let fs = fixtures::fs();
    let files = files(&root, &home);
    files.record_snapshot_build("v0.7.0-aaaaaaa").unwrap();
    let path = files.dir().join(super::SNAPSHOT_BUILD_FILE);
    // Mode bits are unix's alone.
    if os::host().flavor() == os::Flavor::Unix {
        assert_eq!(fs.metadata(&path).unwrap().mode.unwrap().bits(), 0o600);
    }
}
