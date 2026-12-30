//! What a runner says of itself beside its lock: its process and its run, believed only with the lock held.

#![allow(
    clippy::disallowed_methods,
    reason = "a test makes files in its own directory and reads them back, to see what became of them"
)]

use std::path::Path;

use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

#[test]
fn a_runner_writes_who_it_is_and_which_run_it_serves_and_it_is_read_back() {
    let dir = TestDir::new("held-record");
    let places = Places::at(dir.path().join("data")).unwrap();
    let worker = WorkerName::from("brisk-copper-moth_1");
    std::fs::create_dir_all(places.worker_dir(&worker).unwrap()).unwrap();
    record(&fs(), &places, &worker, "brisk-copper-moth.1.1").unwrap();
    let Holder { who, run, boot } = holder(&*fs(), &places, &worker).expect("a record");
    assert_eq!(boot, boot_of(&*fs()), "written in this boot");
    assert_eq!(who.pid, std::process::id());
    assert_eq!(run, "brisk-copper-moth.1.1");
    assert_eq!(
        worker_host::HostEnding::new(fs())
            .identify(who.pid)
            .unwrap(),
        who,
        "the process it names is this one"
    );
}

#[test]
fn nothing_written_is_no_holder_and_a_damaged_record_is_none_either() {
    let dir = TestDir::new("held-none");
    let places = Places::at(dir.path().join("data")).unwrap();
    let worker = WorkerName::from("brisk-copper-moth_1");
    assert!(holder(&*fs(), &places, &worker).is_none());
    std::fs::create_dir_all(places.worker_dir(&worker).unwrap()).unwrap();
    std::fs::write(places.runner_process(&worker).unwrap(), "not a number\n").unwrap();
    assert!(holder(&*fs(), &places, &worker).is_none());
}

#[test]
fn a_session_with_a_dot_has_a_place_of_its_own_without_one() {
    assert_eq!(
        place_of("brisk-copper-moth.1").as_str(),
        "brisk-copper-moth_1"
    );
    assert_eq!(place_of("call-1").as_str(), "call-1");
}
