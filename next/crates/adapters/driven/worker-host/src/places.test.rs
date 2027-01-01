use std::path::Path;

use file_system::Fs;
use test_dir::TestDir;

use crate::tests::real_fs;

use super::*;

fn env(vars: &[(&str, &str)]) -> EnvSnapshot {
    EnvSnapshot::of(vars.iter().copied())
}

/// The setting wins over the variable, which wins over the home: the order of today's ctxloom.
#[test]
fn the_setting_then_the_variable_then_the_home() {
    let both = env(&[("CTXLOOM_NEXT_DATA_DIR", "/var"), ("HOME", "/home/a")]);
    let setting = Places::resolve(Some(Path::new("/set")), &both).unwrap();
    assert_eq!(setting.root(), Path::new("/set"));
    let variable = Places::resolve(None, &both).unwrap();
    assert_eq!(variable.root(), Path::new("/var"));
    let home = Places::resolve(None, &env(&[("HOME", "/home/a")])).unwrap();
    assert_eq!(home.root(), Path::new("/home/a/.ctxloom-next"));
}

/// Today's variable is not read, not even as a fallback: with only it set the home decides, and with both the new one wins.
#[test]
fn today_s_data_directory_variable_is_never_read() {
    let old = env(&[("CTXLOOM_DATA_DIR", "/old"), ("HOME", "/h")]);
    assert_eq!(
        Places::resolve(None, &old).unwrap().root(),
        Path::new("/h/.ctxloom-next")
    );
    let both = env(&[
        ("CTXLOOM_DATA_DIR", "/old"),
        ("CTXLOOM_NEXT_DATA_DIR", "/new"),
        ("HOME", "/h"),
    ]);
    assert_eq!(
        Places::resolve(None, &both).unwrap().root(),
        Path::new("/new")
    );
    assert_eq!(
        Places::resolve(None, &env(&[("CTXLOOM_DATA_DIR", "/old")])).unwrap_err(),
        HostError::NoDataDir
    );
}

/// An empty variable is no variable, and no way to find the directory is said, not guessed.
#[test]
fn an_empty_variable_is_unset_and_nothing_at_all_is_refused() {
    let empty = env(&[("CTXLOOM_NEXT_DATA_DIR", ""), ("HOME", "/h")]);
    assert_eq!(
        Places::resolve(None, &empty).unwrap().root(),
        Path::new("/h/.ctxloom-next")
    );
    assert_eq!(
        Places::resolve(None, &env(&[])).unwrap_err(),
        HostError::NoDataDir
    );
}

/// A relative data directory would move with the working directory of whoever reads it.
#[test]
fn a_relative_data_directory_is_refused() {
    let err = Places::resolve(None, &env(&[("CTXLOOM_NEXT_DATA_DIR", "data")])).unwrap_err();
    assert_eq!(
        err,
        HostError::RelativeDataDir {
            path: "data".into()
        }
    );
}

/// Every path of a worker lies in its own folder, and a name that is a way out of it is refused.
#[test]
fn a_worker_has_one_folder_and_no_name_leaves_it() {
    let places = Places::at("/d").unwrap();
    let worker = WorkerName::from("brave-otter");
    assert_eq!(
        places.worker_dir(&worker).unwrap(),
        Path::new("/d/workers/brave-otter")
    );
    for path in [
        places.runner_lock(&worker).unwrap(),
        places.runner_log(&worker).unwrap(),
        places.worker_home(&worker).unwrap(),
    ] {
        assert!(path.starts_with("/d/workers/brave-otter"), "{path:?}");
    }
    for bad in ["../x", "a/b", "", "-x", "a b"] {
        let err = places.worker_dir(&WorkerName::from(bad)).unwrap_err();
        assert_eq!(err, HostError::BadName { name: bad.into() });
    }
}

fn mode(fs: &dyn Fs, path: &Path) -> u32 {
    fs.metadata(path).unwrap().mode.unwrap().bits()
}

/// Directories are `0700` at every level that was made, a file with a key `0600`, whatever the umask.
#[test]
fn directories_are_private_and_so_is_a_file_with_a_key() {
    let tmp = TestDir::new("places");
    let fs = real_fs();
    let places = Places::at(tmp.path().join("data")).unwrap();
    let key = places.root().join("deep").join("key");
    places.write_private(&*fs, &key, b"secret").unwrap();
    assert_eq!(fs.read(&key).unwrap(), b"secret");
    assert_eq!(mode(&*fs, &key), 0o600);
    for dir in [places.root().to_path_buf(), places.root().join("deep")] {
        assert_eq!(mode(&*fs, &dir), 0o700, "{dir:?}");
    }
}

/// Nothing is made or written outside the data directory, also by a path that climbs out of it.
#[test]
fn nothing_is_made_outside_the_data_directory() {
    let tmp = TestDir::new("places-out");
    let fs = real_fs();
    let places = Places::at(tmp.path().join("data")).unwrap();
    let outside = tmp.path().join("elsewhere");
    assert!(places.make_dir(&*fs, &outside).is_err());
    let climbing = places.root().join("..").join("elsewhere");
    assert!(places.write_private(&*fs, &climbing, b"x").is_err());
    assert!(!fs.exists(&outside).unwrap());
}

/// The supervisor, the programs it keeps and the daemon's door all lie under the data directory, in the folders of
/// their own: this is the one place that says where, and the program names no path.
#[test]
fn the_supervisor_and_what_it_keeps_have_their_places() {
    let places = Places::at("/d").unwrap();
    assert_eq!(
        places.supervisor_lock(),
        Path::new("/d/supervisor/supervisor.lock")
    );
    assert_eq!(
        places.supervisor_record(),
        Path::new("/d/supervisor/supervisor.proc")
    );
    assert_eq!(
        places.supervisor_log(),
        Path::new("/d/supervisor/supervisor.log")
    );
    assert_eq!(places.stop_mark(), Path::new("/d/supervisor/stop"));
    let kept = places.kept("bus");
    assert_eq!(kept.lock, Path::new("/d/supervisor/bus.lock"));
    assert_eq!(kept.record, Path::new("/d/supervisor/bus.proc"));
    assert_eq!(kept.log, Path::new("/d/supervisor/bus.log"));
    assert_eq!(places.daemon_record(), Path::new("/d/daemon/daemon.door"));
}

/// One file for each run, in the worker's folder, named by the run's id, which has a dot in it; an id that could leave the
/// folder is refused.
#[test]
fn a_run_has_a_store_of_its_own_in_the_workers_folder() {
    let places = Places::at("/data").unwrap();
    let worker = WorkerName::from("amber-quiet-heron");
    assert_eq!(
        places.run_store(&worker, "amber-quiet-heron.2").unwrap(),
        Path::new("/data/workers/amber-quiet-heron/runs/amber-quiet-heron.2.db")
    );
    assert_eq!(
        places.run_reported(&worker, "amber-quiet-heron.2").unwrap(),
        Path::new("/data/workers/amber-quiet-heron/runs/amber-quiet-heron.2.reported")
    );
    assert_eq!(
        places.run_log(&worker, "amber-quiet-heron.2").unwrap(),
        Path::new("/data/workers/amber-quiet-heron/runs/amber-quiet-heron.2.log"),
        "the log lies beside the run's store, named like it"
    );
    for bad in ["", "..", "a/b", "a..b", ".a", "a."] {
        assert!(places.run_log(&worker, bad).is_err(), "{bad:?}");
        assert!(places.run_store(&worker, bad).is_err(), "{bad:?}");
    }
}

/// The conversations of a worker's agent are in one home for all its sessions: a session after a typed clear resumes the conversation
/// that the clear began, which the program wrote in the home it was started with.
#[test]
fn a_later_session_of_a_worker_has_the_home_of_its_first() {
    let places = Places::at("/data").unwrap();
    let home = |name: &str| places.worker_home(&WorkerName::from(name)).unwrap();
    assert_eq!(home("wren_2"), home("wren_1"));
    assert_eq!(home("wren_13"), home("wren_1"));
    assert_eq!(home("wren_1"), Path::new("/data/workers/wren_1/home"));
}

/// Everything else of a session is its own: its lock, its runs.
#[test]
fn the_lock_and_the_runs_of_a_later_session_are_its_own() {
    let places = Places::at("/data").unwrap();
    let lock = |name: &str| places.runner_lock(&WorkerName::from(name)).unwrap();
    assert_ne!(lock("wren_2"), lock("wren_1"));
}

/// A name that is no session's place keeps its own home.
#[test]
fn a_name_that_is_no_session_place_keeps_its_own_home() {
    let places = Places::at("/data").unwrap();
    let home = |name: &str| places.worker_home(&WorkerName::from(name)).unwrap();
    assert_eq!(home("call-2"), Path::new("/data/workers/call-2/home"));
    assert_eq!(home("wren_x"), Path::new("/data/workers/wren_x/home"));
    assert_eq!(home("wren_0"), Path::new("/data/workers/wren_0/home"));
}
