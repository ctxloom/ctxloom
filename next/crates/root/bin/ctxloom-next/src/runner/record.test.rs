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
    assert_eq!(log.unwritten(), None, "nothing was tried yet");
    log.say("dropped");
    log.say("and again");
    let sentence = log.unwritten().expect("a sentence for the end");
    assert!(
        sentence.starts_with("note: ") && sentence.contains(".log"),
        "{sentence}"
    );
    // And a name that cannot be a file's has no file at all.
    RunLog::of_run(&fs(), &places, &worker, "../out").say("nowhere");
    assert!(runs.is_file(), "the file was left as it was");
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test reads the file that its own directory holds"
)]
fn a_report_that_angzarr_tells_again_with_every_try_is_one_line_for_a_while() {
    let dir = TestDir::new("run-log-held");
    let places = Places::at(dir.path()).expect("places");
    let worker = WorkerName::from("amber-quiet-heron");
    let log = RunLog::of_run(&fs(), &places, &worker, "amber-quiet-heron.1");
    let alert = log.alert();
    for _ in 0..5 {
        alert("transcript had to wait");
    }
    alert("worker-list had to wait");
    let file = places
        .run_log(&worker, "amber-quiet-heron.1")
        .expect("path");
    assert_eq!(
        std::fs::read_to_string(&file).expect("written"),
        "runner: transcript had to wait\nrunner: worker-list had to wait\n",
        "once for each report, not once for each try"
    );
    // After its quiet time the same report is written again.
    let again = RunLog::of_run(&fs(), &places, &worker, "amber-quiet-heron.2")
        .quiet_for(std::time::Duration::ZERO);
    let alert = again.alert();
    alert("x");
    alert("x");
    let file = places
        .run_log(&worker, "amber-quiet-heron.2")
        .expect("path");
    assert_eq!(
        std::fs::read_to_string(&file).expect("written"),
        "runner: x\nrunner: x\n"
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test plants a link and a pipe in its own directory"
)]
fn a_link_or_a_pipe_where_the_log_goes_is_not_followed_and_not_waited_for() {
    let dir = TestDir::new("run-log-planted");
    let places = Places::at(dir.path()).expect("places");
    let worker = WorkerName::from("amber-quiet-heron");
    let runs = places.runs_dir(&worker).expect("path");
    std::fs::create_dir_all(&runs).expect("runs");
    // A link to a file that is not the log's.
    let secret = dir.path().join("elsewhere");
    std::fs::write(&secret, "kept").expect("a file");
    let planted = places
        .run_log(&worker, "amber-quiet-heron.1")
        .expect("path");
    std::os::unix::fs::symlink(&secret, &planted).expect("a link");
    let log = RunLog::of_run(&fs(), &places, &worker, "amber-quiet-heron.1");
    log.say("not through the link");
    assert_eq!(std::fs::read_to_string(&secret).expect("read"), "kept");
    assert!(log.unwritten().is_some());
    // A pipe, which a write would wait on for a reader for ever.
    let pipe = places
        .run_log(&worker, "amber-quiet-heron.2")
        .expect("path");
    assert!(std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo")
        .success());
    let log = RunLog::of_run(&fs(), &places, &worker, "amber-quiet-heron.2");
    log.say("not into the pipe");
    assert!(log.unwritten().is_some());
}
