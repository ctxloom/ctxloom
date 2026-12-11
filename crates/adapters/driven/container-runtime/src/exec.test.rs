//! An engine command that leaves no outcome says why: it never started, or it
//! was killed for running out of time.

use std::path::Path;
use std::time::Duration;

use process_env::EnvSnapshot;

use super::{run_reporting, EngineCommand, Unrun};
use crate::runtimes_tests::{machine, runs_scripts};

fn env() -> EnvSnapshot {
    EnvSnapshot::of(Vec::<(&str, &str)>::new())
}

/// A program that cannot be started is a spawn failure carrying the OS's explanation.
#[test]
fn a_program_that_cannot_be_started_is_a_spawn_failure_with_the_oss_words() {
    let unrun = run_reporting(
        Path::new("/nonexistent/ctxloom-test-engine"),
        &EngineCommand::ImageInspect("x"),
        &env(),
        Duration::from_secs(5),
        Duration::from_millis(100),
    )
    .expect_err("never started");
    assert!(
        matches!(unrun, Unrun::Spawn(ref why) if !why.is_empty()),
        "{unrun:?}"
    );
}

/// A program that runs past its deadline is killed and reported as timed out, distinct from
/// never having started.
#[test]
fn a_program_that_outlives_its_deadline_is_timed_out_not_absent() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    fixture_program::install_program(&*fs, &bin.join("slow"), "#!/bin/sh\nsleep 30\n").unwrap();
    let real = file_system::Fs::real_path(&*fs, &bin.join("slow")).unwrap();
    let unrun = run_reporting(
        &real,
        &EngineCommand::ImageInspect("x"),
        &env(),
        Duration::from_millis(200),
        Duration::from_millis(100),
    )
    .expect_err("killed");
    assert_eq!(unrun, Unrun::TimedOut);
}

/// A program that finishes, even with a failing exit, hands back its stdout and stderr
/// separately.
#[test]
fn a_finished_program_leaves_both_streams() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    fixture_program::install_program(
        &*fs,
        &bin.join("both"),
        "#!/bin/sh\necho out-line\necho err-line >&2\nexit 3\n",
    )
    .unwrap();
    let real = file_system::Fs::real_path(&*fs, &bin.join("both")).unwrap();
    let ran = run_reporting(
        &real,
        &EngineCommand::ImageInspect("x"),
        &env(),
        Duration::from_secs(5),
        Duration::from_millis(100),
    )
    .expect("ran");
    assert!(!ran.success);
    assert_eq!(ran.stdout.trim(), "out-line");
    assert_eq!(ran.stderr.trim(), "err-line");
}
