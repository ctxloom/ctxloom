//! The log of one run (RUN-TERMINAL-005): beside its store, one line at a time, and never a fault for the run.

use std::path::Path;

use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("fs"))
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test reads the file that its own directory holds"
)]
fn the_lines_are_appended_to_a_file_beside_the_run_s_store_named_like_it() {
    let dir = TestDir::new("run-log");
    let places = Places::at(dir.path()).expect("places");
    let worker = WorkerName::from("amber-quiet-heron");
    let log = RunLog::of_run(&fs(), &places, &worker, "amber-quiet-heron.1");
    assert!(
        !dir.path().join("workers").exists(),
        "a run that says nothing leaves no file"
    );
    log.say("first");
    log.alert()("second");
    let file = places
        .run_log(&worker, "amber-quiet-heron.1")
        .expect("path");
    assert_eq!(
        file.parent(),
        places
            .run_store(&worker, "amber-quiet-heron.1")
            .unwrap()
            .parent(),
    );
    assert_eq!(
        std::fs::read_to_string(&file).expect("written"),
        "first\nrunner: second\n"
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test makes a file where the log's directory should be"
)]
fn a_log_that_cannot_be_written_costs_nothing_but_the_log() {
    let dir = TestDir::new("run-log-dropped");
    let places = Places::at(dir.path()).expect("places");
    let worker = WorkerName::from("amber-quiet-heron");
    // A file stands where the folder of the runs should be.
    let runs = places.runs_dir(&worker).expect("path");
    std::fs::create_dir_all(runs.parent().unwrap()).expect("worker folder");
    std::fs::write(&runs, "not a folder").expect("a file");
    let log = RunLog::of_run(&fs(), &places, &worker, "amber-quiet-heron.1");
    log.say("dropped");
    log.say("and again");
    // And a name that cannot be a file's has no file at all.
    RunLog::of_run(&fs(), &places, &worker, "../out").say("nowhere");
    assert!(runs.is_file(), "the file was left as it was");
}
