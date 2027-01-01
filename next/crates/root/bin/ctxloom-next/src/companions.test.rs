#![allow(
    clippy::disallowed_methods,
    reason = "a test writes the programs of its companions into its own directory, and reads what they left there"
)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// The program `ctxloom-companion-NAME` in `dir/bin`, running `body`; the `PATH` that finds it, and the system's.
fn program(dir: &Path, name: &str, body: &str) -> String {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let file = bin.join(format!("ctxloom-companion-{name}"));
    std::fs::write(&file, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", bin.display())
}

fn registered(names: &[&str]) -> Vec<Registered> {
    names
        .iter()
        .map(|name| Registered {
            name: (*name).to_owned(),
            by: By::Person,
        })
        .collect()
}

fn asked_in(dir: &Path, names: &[&str], within: Duration) -> Asked {
    ask(
        &probe(within, fs()),
        &registered(names),
        &format!("{}:/usr/bin:/bin", dir.join("bin").display()),
        &dir.display().to_string(),
        &[],
    )
}

const ANSWER: &str =
    "printf 'run:\\n  version: 1.0.0\\n  fragments:\\n    tasks:\\n      content: \"Tasks.\"\\n'\n";

#[test]
fn a_companion_that_answers_brings_its_bundle_under_the_name_bin_companion_and_its_name() {
    let dir = TestDir::new("companions-answer");
    program(dir.path(), "acme", ANSWER);
    let asked = asked_in(dir.path(), &["acme"], Duration::from_secs(10));
    assert!(asked.said.is_empty(), "{asked:?}");
    assert_eq!(asked.bundles.len(), 1);
    assert_eq!(asked.bundles[0].0, "acme");
    assert!(asked.bundles[0].1.fragments.contains_key("tasks"));
    let catalog = asked.join(Catalog::default());
    let entry = catalog.lookup("bin-companion-acme").expect("the bundle");
    assert_eq!(catalog.companion_of(&entry.name), Some("acme"));
}

#[test]
fn what_a_companion_needs_in_a_container_is_kept_as_it_answered_at_this_start() {
    let dir = TestDir::new("companions-container");
    program(
        dir.path(),
        "acme",
        "printf 'container:\\n  directories:\\n    - path: /data/beta\\n      writable: true\\n  variables:\\n    ACME_PROJECT: beta\\n'\n",
    );
    let asked = asked_in(dir.path(), &["acme"], Duration::from_secs(10));
    assert!(asked.said.is_empty(), "{asked:?}");
    let (name, container) = &asked.containers[0];
    assert_eq!(name, "acme");
    assert_eq!(container.directories[0].path, "/data/beta");
    assert!(container.directories[0].writable);
    assert_eq!(container.variables["ACME_PROJECT"], "beta");
}

#[test]
fn each_way_that_a_companion_does_not_answer_is_said_with_its_own_word_and_nothing_it_printed() {
    let dir = TestDir::new("companions-ways");
    program(dir.path(), "failing", "echo PLANTED-SECRET-1\nexit 3\n");
    program(dir.path(), "silent", "exit 0\n");
    program(
        dir.path(),
        "garbled",
        "echo 'PLANTED-SECRET-2: [unclosed'\n",
    );
    program(dir.path(), "hanging", "sleep 60\n");
    let asked = asked_in(
        dir.path(),
        &["missing", "failing", "silent", "garbled", "hanging"],
        Duration::from_secs(2),
    );
    assert!(asked.bundles.is_empty(), "{asked:?}");
    let by_name = |name: &str| {
        asked
            .said
            .iter()
            .find(|item| item.name == name)
            .unwrap_or_else(|| panic!("{name} is said: {asked:?}"))
            .reason
            .clone()
    };
    assert_eq!(by_name("missing"), Reason::CompanionNotInstalled);
    assert_eq!(by_name("failing"), Reason::CompanionFailed);
    assert_eq!(by_name("silent"), Reason::CompanionSilent);
    assert_eq!(by_name("garbled"), Reason::CompanionUnreadable);
    assert_eq!(by_name("hanging"), Reason::CompanionDidNotEnd);
    let everything = format!("{asked:?} {:?}", asked.notes());
    assert!(!everything.contains("PLANTED-SECRET"), "{everything}");
    assert!(asked
        .notes()
        .iter()
        .all(|n| n.contains("the guidance of the companion")));
}

#[test]
fn the_companions_are_asked_at_the_same_time_each_within_its_own_limit() {
    let dir = TestDir::new("companions-parallel");
    for name in ["a", "b", "c"] {
        program(dir.path(), name, &format!("sleep 1\n{ANSWER}"));
    }
    let started = Instant::now();
    let asked = asked_in(dir.path(), &["a", "b", "c"], Duration::from_secs(20));
    assert_eq!(asked.bundles.len(), 3, "{asked:?}");
    assert!(
        started.elapsed() < Duration::from_millis(2500),
        "three companions of a second each took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_companion_that_never_ends_costs_the_limit_and_no_more_and_leaves_nothing_running() {
    let dir = TestDir::new("companions-hang");
    let pids = dir.path().join("pids");
    program(
        dir.path(),
        "hanging",
        &format!(
            "sleep 60 &\necho $! > {0}\necho $$ >> {0}\nwait\n",
            pids.display()
        ),
    );
    let started = Instant::now();
    let asked = asked_in(dir.path(), &["hanging"], Duration::from_secs(2));
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(asked.said[0].reason, Reason::CompanionDidNotEnd);
    assert_gone(&pids);
}

#[test]
fn a_companion_that_writes_for_ever_is_cut_off_and_said_and_costs_no_memory() {
    let dir = TestDir::new("companions-endless");
    program(dir.path(), "endless", "exec yes PLANTED-SECRET-3\n");
    let started = Instant::now();
    let asked = asked_in(dir.path(), &["endless"], Duration::from_secs(2));
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(asked.said[0].reason, Reason::CompanionDidNotEnd);
    assert!(!format!("{asked:?}").contains("PLANTED-SECRET"));
}

#[test]
fn a_companion_that_answers_too_much_is_said() {
    let dir = TestDir::new("companions-long");
    // Ends at once, with more than may be read.
    program(
        dir.path(),
        "long",
        "yes PLANTED-SECRET-4 | head -c 6000000\n",
    );
    let asked = asked_in(dir.path(), &["long"], Duration::from_secs(10));
    assert!(asked.bundles.is_empty(), "{asked:?}");
    assert_eq!(asked.said[0].reason, Reason::CompanionDidNotEnd);
}

#[test]
fn a_companion_that_starts_a_child_and_exits_has_the_child_ended() {
    let dir = TestDir::new("companions-child");
    let pids = dir.path().join("pids");
    program(
        dir.path(),
        "parent",
        &format!(
            "sleep 60 >/dev/null 2>&1 &\necho $! > {}\n{ANSWER}",
            pids.display()
        ),
    );
    let asked = asked_in(dir.path(), &["parent"], Duration::from_secs(10));
    assert_eq!(asked.bundles.len(), 1, "{asked:?}");
    assert_gone(&pids);
}

/// Every process whose id the file holds is gone within ten seconds.
fn assert_gone(file: &PathBuf) {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    assert!(!text.trim().is_empty(), "the program wrote no pid");
    let until = Instant::now() + Duration::from_secs(10);
    for pid in text.split_whitespace() {
        while Path::new(&format!("/proc/{pid}")).exists() && !zombie(pid) {
            assert!(Instant::now() < until, "the process {pid} still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// A process that has ended and is not yet reaped by its parent is no process that runs.
fn zombie(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
    })
}

#[test]
fn the_program_is_given_the_path_that_finds_it_and_nothing_else_of_the_environment() {
    let dir = TestDir::new("companions-env");
    let seen = dir.path().join("env");
    program(
        dir.path(),
        "looker",
        &format!("env > {}\n{ANSWER}", seen.display()),
    );
    let asked = asked_in(dir.path(), &["looker"], Duration::from_secs(10));
    assert_eq!(asked.bundles.len(), 1, "{asked:?}");
    let names: Vec<String> = std::fs::read_to_string(&seen)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('=').map(|(k, _)| k.to_owned()))
        .collect();
    // What the shell itself adds is not the runner's.
    for name in &names {
        assert!(
            ["PATH", "PWD", "SHLVL", "_", "OLDPWD"].contains(&name.as_str()),
            "the program was given {name}: {names:?}"
        );
    }
    assert!(names.contains(&"PATH".to_owned()));
}

#[test]
fn a_registered_name_that_is_not_a_plain_name_is_never_a_path_to_run() {
    let dir = TestDir::new("companions-path");
    program(dir.path(), "acme", ANSWER);
    let asked = asked_in(
        dir.path(),
        &["../bin/ctxloom-companion-acme"],
        Duration::from_secs(5),
    );
    assert!(asked.bundles.is_empty(), "{asked:?}");
}

#[test]
fn the_names_that_are_kept_are_those_that_begin_with_bin_companion() {
    assert!(is_kept("bin-companion-acme"));
    assert!(!is_kept("house"));
    assert_eq!(bundle_name("ltk"), "bin-companion-ltk");
}

/// taskloom is asked with the variable that decides where its data lies, when the person set it, so that the agent works on the list that
/// the person does; a login and every other variable of hers stay out, and another companion is given none of them.
#[test]
fn a_companion_is_asked_with_the_variables_named_for_it_and_nothing_else_of_the_persons() {
    let dir = TestDir::new("companions-passed");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (program, seen) in [
        ("taskloom", "taskloom.env"),
        ("ctxloom-companion-acme", "acme.env"),
    ] {
        let file = bin.join(program);
        std::fs::write(
            &file,
            format!(
                "#!/bin/sh\nenv > '{}'\nprintf 'run:\\n  version: 1.0.0\\n'\n",
                dir.path().join(seen).display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let person = [
        ("TASKLOOM_HOME".to_owned(), "/the/persons/list".to_owned()),
        ("ANTHROPIC_API_KEY".to_owned(), "a-login".to_owned()),
    ];
    let asked = ask(
        &probe(Duration::from_secs(10), fs()),
        &registered(&["acme", "taskloom"]),
        &format!("{}:/usr/bin:/bin", bin.display()),
        &dir.path().display().to_string(),
        &person,
    );
    assert!(asked.said.is_empty(), "{asked:?}");
    let taskloom = std::fs::read_to_string(dir.path().join("taskloom.env")).unwrap();
    assert!(
        taskloom.contains("TASKLOOM_HOME=/the/persons/list"),
        "{taskloom}"
    );
    assert!(!taskloom.contains("ANTHROPIC") && !taskloom.contains("a-login"));
    let acme = std::fs::read_to_string(dir.path().join("acme.env")).unwrap();
    assert!(
        !acme.contains("TASKLOOM_HOME") && !acme.contains("a-login"),
        "{acme}"
    );
}
