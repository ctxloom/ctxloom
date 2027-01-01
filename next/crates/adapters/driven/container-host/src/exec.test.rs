//! What a runtime's program is given and what is made of what it says.

use std::sync::Arc;
use std::time::Duration;

use container_ports::{Runtime, RuntimeError};
use file_system::{Fs, Rooted};
use os::Mode;
use process_env::EnvSnapshot;

use super::{last_lines, Program, KEPT};

fn program(body: &str, env: &[(&str, &str)]) -> Program {
    let fs = Arc::new(Rooted::temp().unwrap());
    let bin = os::fixture("/bin");
    fs.create_dir_all(&bin, Mode::DIR).unwrap();
    let path = fixture_program::install_program(
        &*fs,
        &bin.join("podman"),
        &format!("#!/bin/sh\n{body}\n"),
    )
    .unwrap();
    // The files of the rooted tree stay as long as the program is used: the tree is kept by leaking nothing but its temp directory.
    std::mem::forget(fs);
    Program::new(Runtime::Podman, path, &EnvSnapshot::of(env.to_vec()))
}

#[test]
fn only_the_variables_that_a_runtime_needs_are_given_to_it() {
    let program = program(
        "env | sort",
        &[
            ("HOME", "/h"),
            ("PATH", "/bin"),
            ("CLAUDE_CODE_OAUTH_TOKEN", "sk-x"),
            ("DOCKER_HOST", "unix:///s"),
        ],
    );
    let ran = program.run(&[], Duration::from_secs(30), "x").unwrap();
    let names: Vec<&str> = ran
        .stdout
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(n, _)| n)
        .collect();
    for name in &names {
        assert!(
            KEPT.contains(name) || ["PWD", "SHLVL", "_", "OLDPWD"].contains(name),
            "{name} was given"
        );
    }
    assert!(names.contains(&"HOME") && names.contains(&"DOCKER_HOST"));
    assert!(!ran.stdout.contains("sk-x"));
}

#[test]
fn a_program_that_outlasts_its_time_is_ended_and_says_so() {
    let ended = program("exec sleep 600", &[])
        .run(&[], Duration::from_millis(200), "run a box")
        .unwrap_err();
    assert_eq!(
        ended,
        RuntimeError::TimedOut {
            runtime: "podman".into(),
            asked: "run a box".into()
        }
    );
}

#[test]
fn a_program_that_is_not_there_is_not_started() {
    let there = Program::new(
        Runtime::Docker,
        "/no/such/docker".into(),
        &EnvSnapshot::of(Vec::<(&str, &str)>::new()),
    );
    let failed = there.run(&[], Duration::from_secs(5), "x").unwrap_err();
    assert!(
        matches!(failed, RuntimeError::NotStarted { .. }),
        "{failed:?}"
    );
}

#[test]
fn a_refusal_carries_the_last_lines_of_what_was_said_and_not_all_of_it() {
    let program = program(
        "i=1; while [ $i -le 40 ]; do echo line$i >&2; i=$((i+1)); done; exit 2",
        &[],
    );
    let refused = program
        .ok(&[], Duration::from_secs(30), "build the image")
        .unwrap_err();
    match refused {
        RuntimeError::Refused { asked, last, .. } => {
            assert_eq!(asked, "build the image");
            assert!(last.ends_with("line40"), "{last}");
            assert!(
                !last.contains("line1\n") && !last.contains("line28"),
                "{last}"
            );
            assert_eq!(last.lines().count(), 12);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_last_words_are_cut_from_the_front_at_a_character() {
    let long = "x".repeat(4000);
    assert_eq!(last_lines(&long, "").len(), 1500);
    assert_eq!(last_lines("", "from stdout"), "from stdout");
    assert_eq!(last_lines("  \n", "stdout"), "stdout");
}

#[test]
fn what_is_said_beyond_what_a_call_keeps_is_marked_as_cut() {
    let program = program("head -c 70000000 /dev/zero | tr '\\0' 'x'", &[]);
    let ran = program
        .run(&[], Duration::from_secs(120), "read a log")
        .unwrap();
    assert!(ran.truncated);
    let small = self::program("echo hi", &[])
        .run(&[], Duration::from_secs(30), "x")
        .unwrap();
    assert!(!small.truncated);
}

/// A runtime's program runs in the root directory and not in the directory of whoever asked: a runtime may leave a file in the directory
/// that it runs in (podman's conmon leaves `oom` where a box ran out of memory), and that is no place of ours.
#[test]
fn a_runtimes_program_runs_in_the_root_directory() {
    let program = program("pwd", &[("PATH", "/bin")]);
    let ran = program.run(&[], Duration::from_secs(30), "x").unwrap();
    assert_eq!(ran.stdout.trim(), "/");
    let (piped, mut pipes) = program.piped(&[]).unwrap();
    let mut said = String::new();
    std::io::Read::read_to_string(&mut pipes.stdout, &mut said).unwrap();
    let _ = piped.wait();
    assert_eq!(said.trim(), "/");
}
