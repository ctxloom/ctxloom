//! The adapter against a stub `taskloom`: a script in a directory of its own,
//! printing canned output, so each of taskloom's answers (and its silences)
//! is shown without the real program. One test of the real program is
//! `real.test.rs`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use coded_diagnostic::{Diagnostic, Report};
use file_system::{Fs, Perms, Rooted};
use os::Mode;
use process_env::EnvSnapshot;
use tasks_ports::{DeferredTask, Tasks, TasksError};

use super::*;

const SHELL_PATH: &str = "/usr/bin:/bin";

/// Whether this host runs the tests' fake programs: unix, the one flavor
/// `fixture_program::install_program` does not refuse as `Unsupported`, with
/// the `sh` (and links) they need. Elsewhere the asking test is skipped and
/// says so on stderr, `SKIP <test>: <why>`, never silently; the same test
/// runs unchanged on unix.
pub(crate) fn runs_scripts() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: its fake programs are sh scripts (unix only)",
        test.name().unwrap_or("a test")
    );
    false
}

/// An environment of exactly these variables.
fn env(vars: &[(&str, &str)]) -> Arc<EnvSnapshot> {
    Arc::new(EnvSnapshot::of(vars.iter().copied()))
}

/// A program that runs `body`: `/taskloom` in `dir`. The path of the program
/// on the host.
fn program(dir: &Rooted, body: &[u8]) -> std::path::PathBuf {
    let body = std::str::from_utf8(body).unwrap();
    fixture_program::install_program(dir, &os::fixture("/taskloom"), body).unwrap()
}

/// A `taskloom` that is a script in a directory of its own, and a client for
/// project `p1` running it.
fn stub(body: &str) -> (Rooted, TaskloomCli) {
    let dir = Rooted::temp().unwrap();
    let real = program(&dir, body.as_bytes());
    let shown = real.to_str().unwrap();
    let cli = TaskloomCli::new(env(&[(BIN_VAR, shown), ("PATH", SHELL_PATH)]), "p1")
        .with_timeout(Duration::from_secs(20));
    (dir, cli)
}

/// A taskloom that answers `value`, in the one document it prints under json.
fn prints(value: &str) -> String {
    let document = format!(
        r#"{{"tidemark":1,"source":"taskloom","type":"taskloom.cli.v1.Tasks","value":{value},"notes":[],"error":null}}"#
    );
    format!("#!/bin/sh\ncat <<'EOF'\n{document}\nEOF\n")
}

fn read(dir: &Rooted, name: &str) -> String {
    dir.read_to_string(&os::fixture(&format!("/{name}")))
        .unwrap()
}

const SAMPLE: &str = r#"[
  {
    "harp_id": "unlearned-irregular",
    "text": "Revive when parser lands",
    "status": "Deferred",
    "checked": false,
    "text_hash": "77e4c4d6a35e",
    "trigger": "parser PR merged",
    "origin_session": "wild-live-blend",
    "tags": ["queue:20261104", "touches:cli"],
    "created_at": "2026-11-05T04:59:42.613303229Z",
    "derived_priority": null,
    "deferred_since": "2026-03-01T10:02:00Z"
  },
  {
    "harp_id": "catchy-showman",
    "text": "Second\nline",
    "status": "Deferred",
    "checked": false,
    "text_hash": "a116c9ed46d6",
    "trigger": "owner says go",
    "origin_session": "wild-live-blend",
    "tags": [],
    "created_at": "2026-11-05T04:59:42.629107707Z",
    "derived_priority": 3
  }
]"#;

/// Deferred tasks are read from taskloom's envelope with every field, with `deferred_since` kept when present and none when absent.
#[test]
fn deferred_tasks_are_read_with_and_without_deferred_since() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints(SAMPLE));
    let tasks = cli.deferred().unwrap();
    assert_eq!(
        tasks,
        vec![
            DeferredTask {
                harp_id: "unlearned-irregular".into(),
                text: "Revive when parser lands".into(),
                trigger: "parser PR merged".into(),
                tags: vec!["queue:20261104".into(), "touches:cli".into()],
                deferred_since: Some(Duration::from_secs(1_772_359_320)),
            },
            DeferredTask {
                harp_id: "catchy-showman".into(),
                text: "Second\nline".into(),
                trigger: "owner says go".into(),
                tags: vec![],
                deferred_since: None,
            },
        ]
    );
}

/// A task's text is its `title`, or the older `text` field when there is no title, with the title winning when both exist.
#[test]
fn a_task_names_its_text_by_title_or_by_the_older_text() {
    if !runs_scripts() {
        return;
    }
    for (body, want) in [
        (r#"[{"harp_id":"a-b","title":"New","body":"more"}]"#, "New"),
        (r#"[{"harp_id":"a-b","text":"Old"}]"#, "Old"),
        (r#"[{"harp_id":"a-b","title":"New","text":"Old"}]"#, "New"),
    ] {
        let (_dir, cli) = stub(&prints(body));
        assert_eq!(cli.deferred().unwrap()[0].text, want, "{body}");
    }
}

/// A task with neither a title nor text cannot be read and is reported as unparsable.
#[test]
fn a_task_with_neither_title_nor_text_is_unparsable() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints(r#"[{"harp_id":"a-b"}]"#));
    assert!(matches!(cli.deferred(), Err(TasksError::Unparsable { .. })));
}

/// A null `deferred_since` and absent optional fields read as none and empty.
#[test]
fn a_null_deferred_since_and_missing_optional_fields_are_none_and_empty() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints(
        r#"[{"harp_id":"a-b","text":"t","deferred_since":null}]"#,
    ));
    assert_eq!(
        cli.deferred().unwrap(),
        vec![DeferredTask {
            harp_id: "a-b".into(),
            text: "t".into(),
            trigger: String::new(),
            tags: vec![],
            deferred_since: None,
        }]
    );
}

/// An empty task list is no tasks, not an error.
#[test]
fn an_empty_list_is_no_tasks() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints("[]"));
    assert_eq!(cli.deferred().unwrap(), vec![]);
}

/// Taskloom is asked, with exactly these arguments, for the project's Deferred tasks as JSON.
#[test]
fn taskloom_is_asked_for_the_deferred_tasks_of_the_project_as_json() {
    if !runs_scripts() {
        return;
    }
    let (dir, cli) = stub(
        "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > \"$(dirname \"$0\")/args\"\necho '{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":[],\"notes\":[],\"error\":null}'\n",
    );
    cli.deferred().unwrap();
    assert_eq!(
        read(&dir, "args"),
        "tasks\nlist\n--status\nDeferred\n--format\njson\n--project\np1\n"
    );
}

/// Taskloom runs with exactly the injected environment and none of the process's own.
#[test]
fn taskloom_runs_in_exactly_the_injected_environment() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let real = program(
        &dir,
        b"#!/bin/sh\nenv | sort > \"$(dirname \"$0\")/seen\"\necho '{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":[],\"notes\":[],\"error\":null}'\n",
    );
    let shown = real.to_str().unwrap();
    let cli = TaskloomCli::new(
        env(&[
            (BIN_VAR, shown),
            ("PATH", SHELL_PATH),
            ("CTXLOOM_ROOT", "/injected"),
        ]),
        "p1",
    );
    let tasks = cli.deferred();
    tasks.unwrap();
    let seen = read(&dir, "seen");
    assert!(seen.contains("CTXLOOM_ROOT=/injected\n"), "{seen}");
    assert!(seen.contains(&format!("TASKLOOM_BIN={shown}\n")), "{seen}");
    assert!(
        !seen.contains("HOME="),
        "the process's own is not passed: {seen}"
    );
}

/// Without `TASKLOOM_BIN`, `taskloom` is found on the injected `PATH`, and an empty `TASKLOOM_BIN` names nothing.
#[test]
fn without_taskloom_bin_taskloom_is_looked_for_on_the_injected_path() {
    if !runs_scripts() {
        return;
    }
    let (dir, found) = stub(&prints(SAMPLE));
    let bin_dir = dir.real_path(&os::fixture("/")).unwrap();
    let cli = TaskloomCli::new(
        env(&[("PATH", &format!("{}:{SHELL_PATH}", bin_dir.display()))]),
        "p1",
    );
    assert_eq!(cli.deferred().unwrap(), found.deferred().unwrap());
    // An empty TASKLOOM_BIN names nothing.
    let cli = TaskloomCli::new(
        env(&[
            (BIN_VAR, ""),
            ("PATH", &format!("{}:{SHELL_PATH}", bin_dir.display())),
        ]),
        "p1",
    );
    assert_eq!(cli.deferred().unwrap().len(), 2);
}

/// A taskloom that is not found is reported with the program that was asked for, whether named by `TASKLOOM_BIN` or searched on `PATH`.
#[test]
fn taskloom_not_found_is_said_with_the_program_asked_for() {
    let cli = TaskloomCli::new(env(&[(BIN_VAR, "/no/such/taskloom")]), "p1");
    assert_eq!(
        cli.deferred(),
        Err(TasksError::NotFound {
            program: "/no/such/taskloom".into()
        })
    );
    let cli = TaskloomCli::new(env(&[("PATH", "/no/such/dir")]), "p1");
    assert_eq!(
        cli.deferred(),
        Err(TasksError::NotFound {
            program: "taskloom".into()
        })
    );
}

/// A taskloom that exists but cannot be started is reported as unrunnable with the system's reason, not as missing.
#[test]
fn a_program_that_cannot_be_started_is_unrunnable_not_missing() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let path = os::fixture("/taskloom");
    dir.write_atomic(&path, b"#!/bin/sh\n", Perms::Exact(Mode::FILE))
        .unwrap();
    let real = dir.real_path(&path).unwrap();
    let cli = TaskloomCli::new(env(&[(BIN_VAR, real.to_str().unwrap())]), "p1");
    let Err(TasksError::Unrunnable { program, why }) = cli.deferred() else {
        panic!("should be unrunnable");
    };
    assert_eq!(program, real.to_str().unwrap());
    assert!(why.contains("Permission denied"), "{why}");
}

/// A failing taskloom that printed its error envelope has that error's code and args passed through as the cause.
#[test]
fn a_failing_taskloom_with_its_envelope_is_passed_through_as_the_cause() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(
        "#!/bin/sh\ncat <<'EOF'\n{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":null,\"notes\":[],\"error\":{\"code\":\"tag-rules-tag-rules\",\"message\":\"the store's tag rules refuse this write\",\"ext\":{\"args\":{\"findings\":\"not-permitted area:cli\",\"count\":2}}}}\nEOF\nexit 2\n",
    );
    let Err(TasksError::Refused {
        program,
        exit,
        cause,
    }) = cli.deferred()
    else {
        panic!("should be refused");
    };
    assert!(program.ends_with("/taskloom"), "{program}");
    assert_eq!(exit, "exit status: 2");
    assert_eq!(
        cause,
        Report::new("tag-rules-tag-rules")
            .arg("count", "2")
            .arg("findings", "not-permitted area:cli")
            .arg("message", "the store's tag rules refuse this write")
    );
}

/// An error envelope that comes after other words is still found and used as the cause.
#[test]
fn an_envelope_after_other_words_on_standard_error_is_still_the_cause() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(
        "#!/bin/sh\necho 'taskloom: project p1' >&2\necho '{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":null,\"notes\":[],\"error\":{\"code\":\"x-y\",\"message\":\"m\",\"ext\":{\"args\":{}}}}'\nexit 1\n",
    );
    let Err(TasksError::Refused { cause, .. }) = cli.deferred() else {
        panic!("should be refused");
    };
    assert_eq!(cause.code(), "x-y");
}

/// A failing taskloom with no readable envelope is reported as failed with its exit status and its own words.
#[test]
fn a_failing_taskloom_without_an_envelope_is_failed_with_its_words() {
    if !runs_scripts() {
        return;
    }
    for words in ["boom: no such project", "{not json", "{\"code\": 3}", ""] {
        let (_dir, cli) = stub(&format!("#!/bin/sh\necho '{words}' >&2\nexit 7\n"));
        let Err(TasksError::Failed {
            exit,
            stderr,
            program,
        }) = cli.deferred()
        else {
            panic!("should fail: {words}");
        };
        assert_eq!(exit, "exit status: 7");
        assert_eq!(stderr, words);
        assert!(program.ends_with("/taskloom"), "{program}");
    }
}

/// Failure is judged by the exit status, not output: a non-zero exit with a clean document fails, and a zero exit that also writes to standard error succeeds.
#[test]
fn a_failure_is_judged_by_the_exit_not_by_what_is_printed() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub("#!/bin/sh\necho '{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":[],\"notes\":[],\"error\":null}'\nexit 1\n");
    assert!(matches!(cli.deferred(), Err(TasksError::Failed { .. })));
    // And a success that also says something on standard error is a success.
    let (_dir, cli) = stub("#!/bin/sh\necho 'taskloom: project p1' >&2\necho '{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":[],\"notes\":[],\"error\":null}'\n");
    assert_eq!(cli.deferred().unwrap(), vec![]);
}

/// Output that is not a well-formed task list, or has a bad timestamp, is reported as unparsable.
#[test]
fn output_that_is_not_a_task_list_is_unparsable() {
    if !runs_scripts() {
        return;
    }
    for body in [
        "not json at all",
        "",
        "[{\"harp_id\": ",
        "{\"harp_id\":\"a\"}",
        "[{\"text\":\"no id\"}]",
        "[{\"harp_id\":\"a\",\"text\":\"t\",\"deferred_since\":\"yesterday\"}]",
        "[{\"harp_id\":\"a\",\"text\":\"t\",\"deferred_since\":\"1969-12-31T23:59:59Z\"}]",
    ] {
        let (_dir, cli) = stub(&prints(body));
        let Err(TasksError::Unparsable { program, why }) = cli.deferred() else {
            panic!("should be unparsable: {body}");
        };
        assert!(program.ends_with("/taskloom"), "{program}");
        assert!(!why.is_empty());
    }
}

/// An unreadable `deferred_since` is reported naming its task and the bad value.
#[test]
fn a_bad_timestamp_names_its_task() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints(
        r#"[{"harp_id":"a-b","text":"t","deferred_since":"yesterday"}]"#,
    ));
    let Err(TasksError::Unparsable { why, .. }) = cli.deferred() else {
        panic!("should be unparsable");
    };
    assert!(why.contains("a-b") && why.contains("yesterday"), "{why}");
}

/// Output far larger than a pipe's buffer is read in full without stalling taskloom.
#[test]
fn output_larger_than_a_pipe_does_not_stall_taskloom() {
    if !runs_scripts() {
        return;
    }
    // About 400 KiB of tasks: far past a pipe's buffer.
    let one = r#"{"harp_id":"a-b","text":"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"}"#;
    let (_dir, cli) = stub(&format!(
        "#!/bin/sh\necho '{{\"tidemark\":1,\"source\":\"taskloom\",\"type\":\"taskloom.cli.v1.Tasks\",\"notes\":[],\"error\":null,\"value\":['\ni=0\nwhile [ $i -lt 3000 ]; do echo '{one},'; i=$((i+1)); done\necho '{one}]}}'\n"
    ));
    assert_eq!(cli.deferred().unwrap().len(), 3001);
}

/// A taskloom that hangs is killed and reaped at the time limit and reported as timed out, leaving no zombie.
#[test]
fn a_taskloom_that_hangs_is_killed_and_reaped_at_the_limit() {
    if !runs_scripts() {
        return;
    }
    let (dir, cli) = stub("#!/bin/sh\necho $$ > \"$(dirname \"$0\")/pid\"\nexec sleep 30\n");
    let cli = cli.with_timeout(Duration::from_millis(400));
    let started = Instant::now();
    let Err(TasksError::TimedOut { program, timeout }) = cli.deferred() else {
        panic!("should time out");
    };
    let took = started.elapsed();
    assert!(program.ends_with("/taskloom"), "{program}");
    assert_eq!(timeout, "400ms");
    assert!(took >= Duration::from_millis(400), "{took:?}");
    assert!(took < Duration::from_secs(10), "{took:?}");
    // Reaped, not left a zombie: its entry in /proc is gone.
    let pid = read(&dir, "pid").trim().to_string();
    let host = file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap();
    assert!(
        !host
            .exists(std::path::Path::new(&format!("/proc/{pid}")))
            .unwrap(),
        "pid {pid} still has an entry"
    );
}

/// A new client's time limit is the thirty-second default.
#[test]
fn the_default_limit_is_thirty_seconds() {
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(30));
    let cli = TaskloomCli::new(env(&[]), "p1");
    assert_eq!(cli.timeout, DEFAULT_TIMEOUT);
}

/// `deferred_since` keeps its fractional seconds and honors its UTC offset.
#[test]
fn deferred_since_keeps_its_fraction_and_honors_its_offset() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints(
        r#"[{"harp_id":"a-b","text":"t","deferred_since":"2026-11-05T06:59:42.5+02:00"}]"#,
    ));
    assert_eq!(
        cli.deferred().unwrap()[0].deferred_since,
        Some(Duration::new(1_793_854_782, 500_000_000))
    );
}

/// A helper process taskloom started is killed with it when the limit is hit.
#[test]
fn a_helper_taskloom_started_is_killed_with_it() {
    if !runs_scripts() {
        return;
    }
    // The helper holds taskloom's pipes; the limit is long enough for the
    // script to have started it.
    let (dir, cli) = stub("#!/bin/sh\nsleep 30 &\necho $! > \"$(dirname \"$0\")/helper\"\nwait\n");
    // A loaded machine may not have started the helper by the first limit:
    // ask again with a longer one until it has.
    let started = std::time::Instant::now();
    for secs in [1, 5, 25] {
        let cli = cli.clone().with_timeout(Duration::from_secs(secs));
        assert!(matches!(cli.deferred(), Err(TasksError::TimedOut { .. })));
        if dir.exists(&os::fixture("/helper")).unwrap() {
            break;
        }
    }
    assert!(started.elapsed() < Duration::from_secs(40));
    let pid = read(&dir, "helper");
    assert!(
        gone_within(pid.trim(), GONE_BOUND, run_within::process_gone),
        "the helper {pid} outlived taskloom"
    );
}

/// How long a killed helper has to be gone once the run that killed it has
/// returned: far longer than the dying takes (well under a millisecond), so
/// only a helper the kill did not reach is still there at the end of it.
const GONE_BOUND: Duration = Duration::from_secs(10);

/// Whether `look` finds the process `pid` gone within `bound`. A run past
/// its limit sends SIGKILL to taskloom's whole process group and reaps
/// taskloom, not its descendants: a helper dies when the kernel next runs it,
/// which can be just after the run returned (it was caught in state `R`), so
/// one look at that instant can see a helper that is already doomed.
fn gone_within(pid: &str, bound: Duration, mut look: impl FnMut(&str) -> bool) -> bool {
    let until = Instant::now() + bound;
    loop {
        if look(pid) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A helper that is still alive at the first look but dies after is found gone within the bound, where a single look called it a survivor.
#[test]
fn a_helper_seen_alive_before_its_kill_lands_is_gone_within_the_bound() {
    if !runs_scripts() {
        return;
    }
    let mut helper = std::process::Command::new("sleep")
        .arg("30")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = helper.id().to_string();
    let mut looks = 0;
    let gone = gone_within(&pid, GONE_BOUND, |pid| {
        looks += 1;
        let seen = run_within::process_gone(pid);
        if looks == 1 {
            assert!(!seen, "the helper is alive before its kill");
            helper.kill().unwrap();
        }
        seen
    });
    helper.wait().unwrap();
    assert!(gone, "a doomed helper is gone within the bound");
    assert!(looks > 1, "the first look saw it alive: {looks}");
}

/// A helper that never goes is still reported as a survivor once the bound ends; the bound ends the wait and does not excuse it.
#[test]
fn a_helper_that_never_goes_is_a_survivor_at_the_bound() {
    let started = Instant::now();
    let mut looks = 0;
    let gone = gone_within("1", Duration::from_millis(30), |_| {
        looks += 1;
        false
    });
    assert!(!gone);
    assert!(looks > 1, "it looked again before the bound: {looks}");
    assert!(started.elapsed() >= Duration::from_millis(30));
}

/// A helper that holds the taskloom's pipes after it exits, until the file
/// `release` appears beside the script (or 30 seconds, its own bound), its
/// pid in `helper`. A program that exits normally is not killed with what it
/// started (run-within: the descendant may be meant to stay), so the test
/// lets it go itself.
const HELD: &str = "d=$(dirname \"$0\")\n\
    ( i=0; while [ ! -e \"$d/release\" ] && [ \"$i\" -lt 3000 ]; do sleep 0.01; i=$((i+1)); done ) &\n\
    echo $! > \"$d/helper\"\n";

/// Lets a [`HELD`] helper go when dropped, whether the test passed or not.
struct Release<'a>(&'a Rooted);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        let _ = self.0.write_atomic(
            &os::fixture("/release"),
            b"",
            file_system::Perms::Exact(os::Mode::FILE),
        );
    }
}

/// A helper still holding the pipes after taskloom exits does not hold the caller past the drain grace.
#[test]
fn a_helper_that_outlives_taskloom_does_not_hold_the_caller() {
    if !runs_scripts() {
        return;
    }
    let (dir, cli) = stub(&format!("#!/bin/sh\n{HELD}echo '{{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":[],\"notes\":[],\"error\":null}}'\n"));
    let release = Release(&dir);
    let cli = cli.with_drain_grace(Duration::from_millis(50));
    let started = std::time::Instant::now();
    assert_eq!(cli.deferred().unwrap(), vec![]);
    assert!(started.elapsed() < Duration::from_secs(4));
    let pid = read(&dir, "helper");
    assert!(
        !run_within::process_gone(pid.trim()),
        "the helper held the pipes"
    );
    drop(release);
    assert!(
        gone_within(pid.trim(), GONE_BOUND, run_within::process_gone),
        "the helper {pid} outlived the test"
    );
}

// ---- unbind: ctxloom asks taskloom to take a root's stale bindings out of
// its registry; ctxloom never edits taskloom's index.yaml itself.

/// What `taskloom manage doctor unbind` prints: its envelope, the plan under
/// `value`.
fn plan(changes: &str, unresolved: &str) -> String {
    prints(&format!(
        r#"{{"changes":{changes},"unresolved":{unresolved},"previous":null}}"#
    ))
}

const ONE_UNREGISTERED: &str = r#"[{"kind":"unregister","project_id":"old-id","path":"/work/a"}]"#;

/// What the stub recorded, empty where it never ran.
fn recorded(dir: &Rooted, name: &str) -> String {
    dir.read_to_string(&os::fixture(&format!("/{name}")))
        .unwrap_or_default()
}

/// A `taskloom` that writes its arguments, one a line, and its working
/// directory beside itself, then prints `answer` (a whole script body from
/// `#!/bin/sh` on, as `prints` gives it, minus the shebang line).
fn recording(answer: &str) -> String {
    let rest = answer.strip_prefix("#!/bin/sh\n").unwrap();
    format!(
        "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > \"$(dirname \"$0\")/args\"\npwd -P > \"$(dirname \"$0\")/cwd\"\n{rest}"
    )
}

/// Unbind runs exactly `manage doctor unbind <id> --yes --format json`, with no `--project`.
#[test]
fn unbind_runs_exactly_manage_doctor_unbind_keep_yes_format_json() {
    if !runs_scripts() {
        return;
    }
    let (dir, cli) = stub(&recording(&plan(ONE_UNREGISTERED, "[]")));
    let root = Rooted::temp().unwrap();
    cli.unbind(root.root(), "new-id").unwrap();
    // No `--project`: the client's own project is not part of this verb.
    assert_eq!(
        recorded(&dir, "args"),
        "manage\ndoctor\nunbind\nnew-id\n--yes\n--format\njson\n"
    );
}

/// Unbind runs taskloom in the root directory it is given.
#[test]
fn unbind_runs_in_the_root_it_is_given() {
    if !runs_scripts() {
        return;
    }
    let (dir, cli) = stub(&recording(&plan("[]", "[]")));
    let root = Rooted::temp().unwrap();
    cli.unbind(root.root(), "new-id").unwrap();
    let ran_in = recorded(&dir, "cwd");
    // `Rooted::root` is canonical already: its links are resolved.
    assert_eq!(ran_in.trim_end(), root.root().to_str().unwrap());
}

/// Unbind answers true when the plan under `value` has changes.
#[test]
fn unbind_says_a_binding_was_taken_when_the_plan_under_value_has_changes() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&plan(ONE_UNREGISTERED, "[]"));
    let root = Rooted::temp().unwrap();
    assert_eq!(cli.unbind(root.root(), "new-id"), Ok(true));
}

/// Unbind answers false when the plan has no changes, even when it lists unresolved problems.
#[test]
fn unbind_says_nothing_was_taken_when_the_plan_has_no_changes() {
    if !runs_scripts() {
        return;
    }
    // Unresolved problems are not changes.
    let (_dir, cli) = stub(&plan(
        "[]",
        r#"[{"code":"project-registry-orphan","project_id":"x"}]"#,
    ));
    let root = Rooted::temp().unwrap();
    assert_eq!(cli.unbind(root.root(), "new-id"), Ok(false));
}

/// Unbind reads the plan only under `value`; `changes` placed elsewhere in the envelope is not the plan.
#[test]
fn unbind_reads_the_plan_only_under_value() {
    if !runs_scripts() {
        return;
    }
    // `changes` beside `value`, not in it, is not the plan.
    let (_dir, cli) = stub(&format!(
        "#!/bin/sh\ncat <<'EOF'\n{{\"tidemark\":1,\"source\":\"taskloom\",\"type\":\"taskloom.cli.v1.ProjectPlan\",\"changes\":{ONE_UNREGISTERED},\"value\":{{\"changes\":[],\"unresolved\":[],\"previous\":null}},\"notes\":[],\"error\":null}}\nEOF\n"
    ));
    let root = Rooted::temp().unwrap();
    assert_eq!(cli.unbind(root.root(), "new-id"), Ok(false));
}

/// An unbind taskloom refuses is reported as refused with taskloom's error as the cause, even when a value was also printed.
#[test]
fn unbind_refused_by_taskloom_is_refused_with_its_error_as_the_cause() {
    if !runs_scripts() {
        return;
    }
    // An answer that also failed carries both a value and an error.
    let (_dir, cli) = stub(
        "#!/bin/sh\ncat <<'EOF'\n{\"tidemark\":1,\"source\":\"taskloom\",\"type\":\"taskloom.cli.v1.ProjectPlan\",\"value\":{\"changes\":[],\"unresolved\":[],\"previous\":null},\"notes\":[],\"error\":{\"code\":\"project-registry-index-too-new\",\"message\":\"the registry's index is newer\",\"ext\":{\"args\":{\"path\":\"/h/index.yaml\"}}}}\nEOF\nexit 48\n",
    );
    let root = Rooted::temp().unwrap();
    let Err(TasksError::Refused { exit, cause, .. }) = cli.unbind(root.root(), "new-id") else {
        panic!("should be refused");
    };
    assert_eq!(exit, "exit status: 48");
    assert_eq!(cause.code(), "project-registry-index-too-new");
}

/// Unbind output that is not an envelope is reported as unparsable.
#[test]
fn unbind_output_that_is_not_an_envelope_is_unparsable() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub("#!/bin/sh\necho 'not json'\n");
    let root = Rooted::temp().unwrap();
    assert!(matches!(
        cli.unbind(root.root(), "new-id"),
        Err(TasksError::Unparsable { .. })
    ));
}

/// A taskloom that prints `document` verbatim and succeeds.
fn prints_raw(document: &str) -> String {
    format!("#!/bin/sh\ncat <<'EOF'\n{document}\nEOF\n")
}

/// The code of the error `deferred` gave, or a panic saying what it gave
/// instead.
fn coded(cli: &TaskloomCli) -> String {
    match cli.deferred() {
        Err(error) => error.code().to_string(),
        Ok(tasks) => panic!("expected an error, read {tasks:?}"),
    }
}

/// A bare array, or an object with no stamp, is a coded "taskloom predates the envelope" error rather than a parse error.
#[test]
fn a_pre_envelope_document_is_a_coded_predates_error_not_a_parse_error() {
    if !runs_scripts() {
        return;
    }
    // What a taskloom from before the envelope printed: the bare array.
    let (_dir, cli) = stub(&prints_raw(r#"[{"harp_id":"a-b","text":"t"}]"#));
    assert_eq!(coded(&cli), "tasks-ports-taskloom-predates-envelope");
    // An object that is not an envelope (no tidemark) is the same.
    let (_dir, cli) = stub(&prints_raw(r#"{"value":[],"error":null}"#));
    assert_eq!(coded(&cli), "tasks-ports-taskloom-predates-envelope");
}

/// A newer tidemark version is a coded "taskloom is newer" error even when the value has a shape this build has never seen.
#[test]
fn a_newer_tidemark_is_a_coded_newer_error_not_a_parse_error() {
    if !runs_scripts() {
        return;
    }
    // A shape this ctxloom has never seen: `value` is not even a list.
    let (_dir, cli) = stub(&prints_raw(
        r#"{"tidemark":2,"source":"taskloom","type":"taskloom.cli.v1.Tasks","value":{"rows":[]},"notes":[],"error":null}"#,
    ));
    assert_eq!(coded(&cli), "tasks-ports-taskloom-newer");
}

/// A type with an unknown major version is a coded "taskloom is newer" error, not a parse error.
#[test]
fn an_unknown_type_major_is_a_coded_newer_error_not_a_parse_error() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints_raw(
        r#"{"tidemark":1,"source":"taskloom","type":"taskloom.cli.v2.Tasks","value":{"rows":[]},"notes":[],"error":null}"#,
    ));
    assert_eq!(coded(&cli), "tasks-ports-taskloom-newer");
}

/// The version stamp is checked before the value is read, so a newer taskloom is refused even when its rows would parse.
#[test]
fn the_stamp_is_checked_before_the_value_is_read() {
    if !runs_scripts() {
        return;
    }
    // A newer taskloom whose list rows ctxloom could parse still is refused:
    // the stamp, not the parse, decides.
    let (_dir, cli) = stub(&prints_raw(
        r#"{"tidemark":2,"source":"taskloom","type":"taskloom.cli.v1.Tasks","value":[],"notes":[],"error":null}"#,
    ));
    assert_eq!(coded(&cli), "tasks-ports-taskloom-newer");
}

/// Unbind reads its answer through the same stamp check as the task list, so a pre-envelope reply is refused as such.
#[test]
fn unbind_answered_by_a_taskloom_that_predates_the_envelope_is_refused_as_that() {
    if !runs_scripts() {
        return;
    }
    let (_dir, cli) = stub(&prints_raw(
        r#"{"value":{"changes":[],"unresolved":[],"previous":null}}"#,
    ));
    let root = Rooted::temp().unwrap();
    let refused = cli.unbind(root.root(), "new-id").unwrap_err();
    assert_eq!(refused.code(), "tasks-ports-taskloom-predates-envelope");
}

/// Unbind refuses a reply stamped by a newer tidemark or a newer type major as "taskloom is newer".
#[test]
fn unbind_answered_by_a_newer_taskloom_is_refused_as_that() {
    if !runs_scripts() {
        return;
    }
    let root = Rooted::temp().unwrap();
    for stamp in [
        r#""tidemark":2,"source":"taskloom","type":"taskloom.cli.v1.ProjectPlan""#,
        r#""tidemark":1,"source":"taskloom","type":"taskloom.cli.v2.ProjectPlan""#,
    ] {
        let (_dir, cli) = stub(&prints_raw(&format!(
            r#"{{{stamp},"value":{{"changes":[],"unresolved":[],"previous":null}},"notes":[],"error":null}}"#
        )));
        let refused = cli.unbind(root.root(), "new-id").unwrap_err();
        assert_eq!(refused.code(), "tasks-ports-taskloom-newer", "{stamp}");
    }
}
