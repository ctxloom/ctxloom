//! No scenario passes by itself: against a program that does nothing and exits 0, and against one that fails every command, every
//! scenario of every feature file is red. The two runs go side by side, each in a process of its own, since the program under test
//! is chosen by the environment.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test crate: its files and processes are the test's own"
)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use test_dir::TestDir;

fn fake(dir: &Path, name: &str, script: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("the fake program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("executable");
    path
}

/// Runs every scenario against `program`; the run fails, and says which, when one passes.
fn runs_all_red(program: &Path) -> Result<String, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_next-acceptance"))
        .arg("all")
        .env("CTXLOOM_NEXT_BIN", program)
        .output()
        .expect("next-acceptance starts");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    let problems = String::from_utf8_lossy(&output.stderr).into_owned();
    // A run that found no scenario is no proof: every group's row must be in the report.
    let groups = [
        "G0 tonight",
        "G5 limits",
        "out of the slice",
        "workers.feature",
    ];
    if let Some(missing) = groups.iter().find(|g| !said.contains(*g)) {
        return Err(format!(
            "the report has no row for {missing}:\n{said}\n{problems}"
        ));
    }
    if output.status.success() {
        Ok(said)
    } else {
        Err(format!("{said}\n{problems}"))
    }
}

#[test]
fn no_scenario_passes_against_a_program_that_does_nothing_or_one_that_fails() {
    let dir = TestDir::new("next-acceptance-fakes");
    let nothing = fake(dir.path(), "does-nothing", "exit 0");
    let failing = fake(dir.path(), "fails-everything", "echo 'failed' >&2\nexit 1");
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| runs_all_red(&nothing));
        let b = scope.spawn(|| runs_all_red(&failing));
        (a.join().expect("ran"), b.join().expect("ran"))
    });
    let mut wrong = Vec::new();
    for (what, result) in [("does nothing and exits 0", a), ("fails everything", b)] {
        if let Err(text) = result {
            wrong.push(format!("a program that {what}:\n{text}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
