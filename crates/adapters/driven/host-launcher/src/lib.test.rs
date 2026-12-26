//! The launcher runs real fake programs (`fixture_program::install_program`),
//! never a script it wrote and exec'd itself.

use std::time::{Duration, Instant};

use engine_ports::{Exit, LaunchEvent, Limits, RunnerLauncher, TurnCommand, TurnLaunch};
use file_system::{Fs, Rooted};

use crate::{HostLauncher, Stop};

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

/// A turn run to its end, as one answer.
fn launch(command: &TurnCommand, limits: &Limits) -> TurnLaunch {
    answer(HostLauncher::default().launch(command, limits)).1
}

/// A terminal session run to its end, as one answer.
fn terminal(command: &TurnCommand) -> TurnLaunch {
    answer(HostLauncher::default().launch_terminal(command)).1
}

/// The pid the spawn gave (none when nothing spawned), and the end.
fn answer(
    started: Result<Box<dyn engine_ports::Running>, engine_ports::LaunchFailure>,
) -> (Option<u32>, TurnLaunch) {
    match started {
        Err(failure) => (None, TurnLaunch::NotStarted(failure)),
        Ok(running) => {
            let pid = running.pid();
            match running.finish() {
                Ok(output) => (Some(pid), TurnLaunch::Over(output)),
                Err(failure) => (Some(pid), TurnLaunch::NotStarted(failure)),
            }
        }
    }
}

/// A program running `body`, in a directory of its own.
fn program(body: &str) -> (Rooted, TurnCommand) {
    let dir = Rooted::temp().unwrap();
    let path = fixture_program::install_program(&dir, &os::fixture("/turn"), body).unwrap();
    (dir, TurnCommand::new(path.to_str().unwrap()))
}

fn limits() -> Limits {
    Limits::new(Duration::from_secs(30))
}

fn over(launch: TurnLaunch) -> engine_ports::TurnOutput {
    let TurnLaunch::Over(output) = launch else {
        panic!("it should have started: {launch:?}")
    };
    output
}

/// A command that exits 0 yields its stdout and stderr, a clean exit event, and no timeout, truncation or incomplete-drain flags.
#[test]
fn a_command_that_succeeds_leaves_its_stdout() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\necho J000100-REPLY\necho warned >&2\n");
    let launch = launch(&command, &limits());
    assert_eq!(
        launch.events(),
        vec![LaunchEvent::RunExited {
            code: Some(0),
            signal: None
        }]
    );
    let output = over(launch);
    assert_eq!(output.stdout, b"J000100-REPLY\n");
    assert_eq!(output.stderr, b"warned\n");
    assert!(!output.timed_out && !output.truncated && !output.drain_incomplete);
}

/// A non-zero exit is reported as an exit with its code, not as a failure to launch.
#[test]
fn a_command_that_exits_nonzero_is_an_exit_not_a_failure_to_launch() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\necho no >&2\nexit 3\n");
    let output = over(launch(&command, &limits()));
    assert_eq!(
        output.exit,
        Exit {
            code: Some(3),
            signal: None
        }
    );
    assert_eq!(output.stderr, b"no\n");
}

/// A command killed by a signal reports the signal and no exit code.
#[test]
fn a_command_ended_by_a_signal_reports_the_signal() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\nkill -9 $$\n");
    let output = over(launch(&command, &limits()));
    assert_eq!(
        output.exit,
        Exit {
            code: None,
            signal: Some(9)
        }
    );
    assert!(!output.timed_out);
}

/// The command receives its stdin bytes and runs in the working directory it was given.
#[test]
fn a_command_is_fed_its_stdin_and_runs_where_it_is_told() {
    if !runs_scripts() {
        return;
    }
    let (dir, mut command) = program("#!/bin/sh\npwd\ncat\n");
    command.stdin = b"the prompt".to_vec();
    command.cwd = Some(dir.root().to_str().unwrap().to_string());
    let output = over(launch(&command, &limits()));
    let text = String::from_utf8(output.stdout).unwrap();
    let (cwd, input) = text.split_once('\n').unwrap();
    assert!(
        cwd.ends_with(dir.root().file_name().unwrap().to_str().unwrap()),
        "{cwd}"
    );
    assert_eq!(input, "the prompt");
}

/// A command past its deadline is killed and flagged timed out, without waiting for the program to finish.
#[test]
fn a_command_that_outlives_its_deadline_is_killed() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\nsleep 20\n");
    let started = Instant::now();
    let output = over(launch(&command, &Limits::new(Duration::from_millis(200))));
    assert!(output.timed_out);
    assert_eq!(
        output.exit,
        Exit {
            code: None,
            signal: None
        }
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it waited for the program"
    );
}

/// A helper process the command started is killed along with it on timeout, so nothing outlives the turn.
#[test]
fn a_helper_the_command_started_is_killed_with_it() {
    if !runs_scripts() {
        return;
    }
    let (dir, command) =
        program("#!/bin/sh\nsleep 30 &\necho $! > \"$(dirname \"$0\")/helper\"\nwait\n");
    // A loaded machine may not have started the helper by the first deadline:
    // ask again with a longer one until it has.
    for secs in [1, 5, 25] {
        let output = over(launch(&command, &Limits::new(Duration::from_secs(secs))));
        assert!(output.timed_out);
        if dir.exists(&os::fixture("/helper")).unwrap() {
            break;
        }
    }
    let pid = dir.read_to_string(&os::fixture("/helper")).unwrap();
    assert!(
        gone_soon(pid.trim()),
        "the helper {pid} outlived the command"
    );
}

/// Whether the killed process `pid` is gone within ten seconds. A run past
/// its limit sends SIGKILL to the program's whole process group and reaps the
/// program, not its descendants: a helper dies when the kernel next runs it,
/// which can be just after the run returned (it was caught in state `R`), so
/// one look at that instant can see a helper that is already doomed. The
/// bounded look is forced in taskloom-cli-client's
/// `a_helper_seen_alive_before_its_kill_lands_is_gone_within_the_bound`.
fn gone_soon(pid: &str) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !run_within::process_gone(pid) {
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    true
}

/// Output past the byte bound is dropped and the result is flagged truncated, while the exit stays clean.
#[test]
fn output_beyond_the_bound_is_discarded_and_said_so() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\nyes | head -c 5000000\n");
    let mut bounded = limits();
    bounded.max_bytes = 1000;
    let output = over(launch(&command, &bounded));
    assert!(output.truncated);
    assert!(output.stdout.len() <= 1000, "{}", output.stdout.len());
    assert_eq!(output.exit.code, Some(0));
}

/// A helper that holds the command's pipes after it exits, until the file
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

/// A helper still holding the pipes after the command exits does not hold the launch past the drain grace; the result is flagged drain-incomplete.
#[test]
fn a_helper_that_outlives_the_command_does_not_hold_the_launch() {
    if !runs_scripts() {
        return;
    }
    let (dir, command) = program(&format!("#!/bin/sh\n{HELD}echo done\n"));
    let release = Release(&dir);
    let mut quick = limits();
    quick.drain_grace = Duration::from_millis(50);
    let started = Instant::now();
    let output = over(launch(&command, &quick));
    assert_eq!(output.stdout, b"done\n");
    assert!(output.drain_incomplete);
    assert!(started.elapsed() < Duration::from_secs(4));
    let pid = dir.read_to_string(&os::fixture("/helper")).unwrap();
    assert!(
        !run_within::process_gone(pid.trim()),
        "the helper held the pipes"
    );
    drop(release);
    assert!(gone_soon(pid.trim()), "the helper {pid} outlived the test");
}

/// The command sees only the environment it was given, none of the launcher's own.
#[test]
fn the_command_runs_in_exactly_the_environment_it_is_given() {
    if !runs_scripts() {
        return;
    }
    // The shell adds PWD, SHLVL and `_` of its own; nothing else may be there.
    let (_dir, mut command) =
        program("#!/bin/sh\nenv | grep -v -e '^PWD=' -e '^SHLVL=' -e '^_=' -e '^OLDPWD='\n");
    command.env.insert("MARK".to_string(), "seen".to_string());
    let output = over(launch(&command, &limits()));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "MARK=seen\n");
}

/// A missing program is a deterministic launch failure carrying the system's own words, so a retry is pointless.
#[test]
fn a_program_that_is_not_there_never_started_and_will_not_next_time() {
    let missing = os::fixture("/no/such/program");
    let launch = launch(&TurnCommand::new(missing.to_str().unwrap()), &limits());
    let TurnLaunch::NotStarted(failure) = &launch else {
        panic!("{launch:?}")
    };
    assert!(failure.deterministic);
    // The system's own words for a program that is not there.
    let words = std::process::Command::new(&missing)
        .spawn()
        .expect_err("no such program")
        .to_string();
    assert!(failure.detail.contains(&words), "{}", failure.detail);
    assert!(matches!(
        launch.events().as_slice(),
        [LaunchEvent::LaunchFailed {
            deterministic: true,
            ..
        }]
    ));
}

/// A refusal by the system that is not the program's absence is non-deterministic, so a retry may succeed.
#[test]
fn a_program_the_system_refuses_to_start_may_start_next_time() {
    // A directory is not executable: the refusal is the system's, not the
    // program's absence.
    let dir = Rooted::temp().unwrap();
    let launch = launch(&TurnCommand::new(dir.root().to_str().unwrap()), &limits());
    let TurnLaunch::NotStarted(failure) = launch else {
        panic!()
    };
    assert!(!failure.deterministic);
}

/// A terminal session gets exactly the command's environment, none inherited, and reports its exit code.
#[test]
fn a_terminal_session_runs_on_exactly_the_commands_environment_and_reports_its_exit() {
    if !runs_scripts() {
        return;
    }
    let (_dir, mut command) =
        program("#!/bin/sh\n[ \"$ONLY\" = yes ] && [ -z \"$HOME\" ] && exit 7\nexit 5\n");
    command.env.insert("ONLY".to_string(), "yes".to_string());
    let output = over(terminal(&command));
    assert_eq!(
        output.exit,
        Exit {
            code: Some(7),
            signal: None
        }
    );
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

/// A terminal session whose program is missing is a deterministic not-started failure.
#[test]
fn a_terminal_session_that_cannot_start_is_not_started() {
    let command = TurnCommand::new("/no/such/program");
    let TurnLaunch::NotStarted(failure) = terminal(&command) else {
        panic!("it cannot have started")
    };
    assert!(failure.deterministic);
}

/// A terminal session killed by a signal reports the signal and no exit code.
#[test]
fn a_terminal_session_ended_by_a_signal_reports_the_signal() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\nkill -9 $$\n");
    let output = over(terminal(&command));
    assert_eq!(
        output.exit,
        Exit {
            code: None,
            signal: Some(9)
        }
    );
}

/// A file the programs of a test wrote in its directory.
fn text(dir: &Rooted, name: &str) -> String {
    dir.read_to_string(&os::fixture(&format!("/{name}")))
        .unwrap()
}

// --- the pid is the spawn's, heard while the command still runs

/// The pid handed back at spawn is the command's own, available before the command is over.
#[test]
fn the_pid_is_the_commands_own_and_is_heard_before_the_command_is_over() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let note = dir.real_path(&os::fixture("/")).unwrap().join("pid");
    // The command writes its pid, then waits for a file the test makes only
    // after it has the pid in hand: it cannot be over before launch returns.
    let release = note.with_file_name("release");
    let body = format!(
        "#!/bin/sh\necho $$ > {}\nwhile [ ! -e {} ]; do sleep 0.01; done\n",
        note.display(),
        release.display()
    );
    let path = fixture_program::install_program(&dir, &os::fixture("/turn"), &body).unwrap();
    let command = TurnCommand::new(path.to_str().unwrap());
    let running = HostLauncher::default().launch(&command, &limits()).unwrap();
    let pid = running.pid();
    dir.write_atomic(
        &os::fixture("/release"),
        b"go",
        file_system::Perms::Exact(os::Mode::FILE),
    )
    .unwrap();
    assert!(running.finish().is_ok());
    let written = text(&dir, "pid");
    assert_eq!(written.trim(), pid.to_string());
}

// --- the terminal session

/// A terminal session's reported pid is the command's own.
#[test]
fn a_terminal_sessions_pid_is_the_commands_own() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let note = dir.real_path(&os::fixture("/")).unwrap().join("pid");
    let body = format!("#!/bin/sh\necho $$ > {}\n", note.display());
    let path = fixture_program::install_program(&dir, &os::fixture("/turn"), &body).unwrap();
    let command = TurnCommand::new(path.to_str().unwrap());
    let (pid, launch) = answer(HostLauncher::default().launch_terminal(&command));
    over(launch);
    let written = text(&dir, "pid");
    assert_eq!(Some(written.trim().to_string()), pid.map(|p| p.to_string()));
}

/// A terminal session stays in the caller's process group so terminal signals reach it, while a turn runs in a group of its own.
#[test]
fn a_terminal_session_stays_in_the_callers_process_group_and_a_turn_does_not() {
    if !runs_scripts() {
        return;
    }
    // Each program in a directory of its own (kept alive by the caller).
    let groups = |dir: &Rooted| {
        let note = dir.real_path(&os::fixture("/")).unwrap().join("groups");
        let body = format!(
            "#!/bin/sh\necho $(ps -o pgid= -p $$) $(ps -o pgid= -p $PPID) > {}\n",
            note.display()
        );
        let path = fixture_program::install_program(dir, &os::fixture("/prog"), &body).unwrap();
        let mut command = TurnCommand::new(path.to_str().unwrap());
        command
            .env
            .insert("PATH".to_string(), "/usr/bin:/bin".to_string());
        (command, note)
    };
    let read = |dir: &Rooted| {
        let held = text(dir, "groups");
        held.split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let (own, loose) = (Rooted::temp().unwrap(), Rooted::temp().unwrap());
    let (command, _) = groups(&own);
    over(terminal(&command));
    let held = read(&own);
    assert_eq!(held.len(), 2, "{held:?}");
    assert_eq!(held[0], held[1], "the child is in the caller's group");
    // The contrast that gives the test its meaning.
    let (command, _) = groups(&loose);
    over(launch(&command, &limits()));
    let held = read(&loose);
    assert_ne!(held[0], held[1], "a turn is in a group of its own");
}

/// A requested stop sends SIGTERM to a terminal session's direct child rather than killing it outright.
#[test]
fn a_requested_stop_asks_the_terminal_sessions_direct_child_to_stop() {
    if !runs_scripts() {
        return;
    }
    let (_dir, mut command) = program("#!/bin/sh\nexec sleep 30\n");
    command
        .env
        .insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    let stop = Stop::new();
    let launcher = HostLauncher::stopped_by(stop.clone());
    let running = launcher.launch_terminal(&command).unwrap();
    let began = Instant::now();
    stop.request();
    let output = running.finish().unwrap();
    assert_eq!(
        output.exit,
        Exit {
            code: None,
            signal: Some(15)
        }
    );
    assert!(began.elapsed() < Duration::from_secs(20));
}

/// A terminal child that ignores the stop request is killed once the five-second grace has passed.
#[test]
fn a_requested_stop_kills_a_terminal_sessions_direct_child_that_ignores_it() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let note = dir.real_path(&os::fixture("/")).unwrap().join("ignoring");
    let body = format!(
        "#!/bin/sh\ntrap '' TERM\necho > {}\nexec sleep 30\n",
        note.display()
    );
    let path = fixture_program::install_program(&dir, &os::fixture("/turn"), &body).unwrap();
    let mut command = TurnCommand::new(path.to_str().unwrap());
    command
        .env
        .insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    let stop = Stop::new();
    let launcher = HostLauncher::stopped_by(stop.clone());
    let running = launcher.launch_terminal(&command).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !dir.exists(&os::fixture("/ignoring")).unwrap() {
        assert!(Instant::now() < until, "the child never said it was ready");
        std::thread::sleep(Duration::from_millis(5));
    }
    let began = Instant::now();
    stop.request();
    let output = running.finish().unwrap();
    assert_eq!(
        output.exit,
        Exit {
            code: None,
            signal: Some(9)
        }
    );
    let took = began.elapsed();
    // run-within's `Terminal::STOP_GRACE`, the five seconds the owner chose.
    assert!(took >= Duration::from_secs(5), "{took:?}");
    assert!(took < Duration::from_secs(20), "{took:?}");
}

/// A requested stop sends SIGTERM to a turn's tree and ends the turn long before its deadline, not flagged timed out.
#[test]
fn a_requested_stop_asks_a_turns_tree_to_stop() {
    if !runs_scripts() {
        return;
    }
    let (_dir, mut command) = program("#!/bin/sh\nexec sleep 30\n");
    command
        .env
        .insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    let stop = Stop::new();
    let launcher = HostLauncher::stopped_by(stop.clone());
    let running = launcher.launch(&command, &limits()).unwrap();
    let began = Instant::now();
    stop.request();
    let output = running.finish().unwrap();
    assert_eq!(
        output.exit,
        Exit {
            code: None,
            signal: Some(15)
        }
    );
    assert!(!output.timed_out);
    assert!(began.elapsed() < Duration::from_secs(20));
}

// --- inherited stdio, proved in a process whose stdio the test owns (a test
// process has no terminal to give)

/// The driver: ignored, so only the parent test runs it, by re-running this
/// binary with `--ignored`; it runs a terminal session whose stdin, stdout and
/// stderr are the pipes the parent gave.
#[test]
#[ignore = "run by the parent test, which owns its stdio"]
fn stdio_driver() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\necho out\necho err >&2\nread line\necho got:$line\n");
    let output = over(terminal(&command));
    assert_eq!(output.exit.code, Some(0));
}

/// A terminal session uses the caller's own stdin, stdout and stderr rather than capturing them.
#[test]
fn a_terminal_session_reads_the_callers_stdin_and_writes_the_callers_stdout_and_stderr() {
    if !runs_scripts() {
        return;
    }
    use std::io::Write;
    use std::process::Stdio;
    let exe = std::env::current_exe().unwrap();
    let mut driver = std::process::Command::new(exe)
        .args(["--ignored", "--exact", "tests::stdio_driver", "--nocapture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    driver.stdin.take().unwrap().write_all(b"hello\n").unwrap();
    let out = driver.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(stdout.contains("out\n"), "{stdout}");
    assert!(stdout.contains("got:hello\n"), "{stdout}");
    assert!(stderr.contains("err\n"), "{stderr}");
}

// --- the one launch (T10)

/// Each launch kind starts as it should: a one-shot is fed and captured, terminals and editors inherit stdio, and a child launch is refused with nothing spawned.
#[test]
fn a_launch_is_started_as_its_kind_is() {
    if !runs_scripts() {
        return;
    }
    use engine_ports::{Launch, LaunchKind, Stdio};
    let started = |kind, stdio, command: &TurnCommand| {
        let launch = Launch::new(kind, "fake", stdio, command.clone());
        answer(HostLauncher::default().start(&launch, &limits()))
    };
    let (_turn_dir, mut turn) = program("#!/bin/sh\nread line\necho \"$line\"\nexit 4\n");
    turn.stdin = b"fed\n".to_vec();
    let (pid, answered) = started(LaunchKind::OneShot, Stdio::Piped, &turn);
    assert!(pid.is_some());
    let output = over(answered);
    assert_eq!(output.stdout, b"fed\n", "a turn is fed and captured");
    assert_eq!(output.exit.code, Some(4));
    // Reads nothing: its stdin is the caller's.
    let (dir, terminal) =
        program("#!/bin/sh\necho started > \"$(dirname \"$0\")/ran\"\necho not-captured\nexit 4\n");
    for kind in [LaunchKind::Terminal, LaunchKind::Editor] {
        let output = over(started(kind, Stdio::Inherit, &terminal).1);
        assert!(output.stdout.is_empty(), "{kind:?}: nothing captured");
        assert_eq!(output.exit.code, Some(4), "{kind:?}");
    }
    dir.remove_file(&os::fixture("/ran")).unwrap();
    let (pid, child) = started(LaunchKind::Child, Stdio::StreamJson, &terminal);
    let TurnLaunch::NotStarted(failure) = child else {
        panic!("a child is its engine's: {child:?}");
    };
    assert!(failure.deterministic);
    assert_eq!(pid, None);
    assert!(
        !dir.exists(&os::fixture("/ran")).unwrap(),
        "nothing spawned"
    );
}

// ---------------------------------------------------------------- piped

use std::io::{BufRead, BufReader, Write};

use engine_ports::{Launch, LaunchKind, Stdio};

/// A piped process can be written to and read from, and waiting on it gives its exit, the same on every later look.
#[test]
fn a_piped_process_is_conversed_with_and_waited_on() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) =
        program("#!/bin/sh\nread -r line\necho \"echo: $line\"\necho oops >&2\nexit 3\n");
    let mut process = HostLauncher::default().launch_piped(&command).unwrap();
    assert!(process.process.pid() > 0);
    writeln!(process.stdin, "hi").unwrap();
    let mut said = String::new();
    BufReader::new(&mut process.stdout)
        .read_line(&mut said)
        .unwrap();
    assert_eq!(said, "echo: hi\n");
    let waited = process.process.wait().unwrap();
    assert_eq!(
        waited.exit,
        Exit {
            code: Some(3),
            signal: None
        }
    );
    // The same answer ever after, and a look agrees.
    assert_eq!(process.process.try_wait().unwrap(), Some(waited));
}

/// The handle ends the process tree, by an immediate kill or a terminate after its grace, and both report the signal that ended it.
#[test]
fn a_piped_process_is_ended_by_its_handle() {
    if !runs_scripts() {
        return;
    }
    for terminate in [false, true] {
        let (_dir, command) = program("#!/bin/sh\nwhile :; do read -r line || sleep 1000; done\n");
        let process = HostLauncher::default().launch_piped(&command).unwrap();
        assert_eq!(process.process.try_wait().unwrap(), None);
        if terminate {
            process.process.terminate(Duration::from_secs(10)).unwrap();
        } else {
            process.process.kill().unwrap();
        }
        let waited = process.process.wait().unwrap();
        assert_eq!(waited.exit.code, None, "terminate={terminate}");
        assert!(waited.exit.signal.is_some(), "terminate={terminate}");
    }
}

/// A missing program starts no piped process and fails deterministically.
#[test]
fn a_missing_program_starts_no_piped_process() {
    let Err(failure) = HostLauncher::default().launch_piped(&TurnCommand::new("/nowhere/at/all"))
    else {
        panic!("a missing program started");
    };
    assert!(failure.deterministic);
}

/// `start_child` is the one door for a child: it starts a child launch and refuses every other kind.
#[test]
fn start_child_starts_a_child_launch_and_no_other() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\nexit 0\n");
    let child = Launch::new(
        LaunchKind::Child,
        "claude-code",
        Stdio::StreamJson,
        command.clone(),
    );
    let process = HostLauncher::default().start_child(&child).unwrap();
    assert_eq!(process.process.wait().unwrap().exit.code, Some(0));
    let turn = Launch::new(LaunchKind::OneShot, "claude-code", Stdio::Piped, command);
    assert!(HostLauncher::default().start_child(&turn).is_err());
}

/// A command is run as the placement made it, not as it was given: a launcher that places runs what `place` answers, with the environment `place` leaves.
#[test]
fn a_placed_command_runs_as_the_placement_made_it() {
    if !runs_scripts() {
        return;
    }
    let launcher = HostLauncher::default().placed(std::sync::Arc::new(|program, args, env| {
        env.insert("PLACED".to_string(), "yes".to_string());
        (
            "/bin/sh".to_string(),
            vec![
                "-c".to_string(),
                "echo \"$PLACED $1 $2\"".to_string(),
                "sh".to_string(),
                program.to_string(),
                args.join(","),
            ],
        )
    }));
    let mut command = TurnCommand::new("claude");
    command.args = vec!["a".to_string(), "b".to_string()];
    let output = over(answer(launcher.launch(&command, &limits())).1);
    assert_eq!(output.stdout, b"yes claude a,b\n");
}

/// A program given by a path that is not there is still a program not found, deterministically, as without a placement: the placement is not asked, so the exec failure is never a placer's exit status.
#[test]
fn a_placed_launcher_still_reports_a_missing_program_as_not_found() {
    if !runs_scripts() {
        return;
    }
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::clone(&asked);
    let fs: std::sync::Arc<dyn Fs> = std::sync::Arc::new(Rooted::temp().unwrap());
    let launcher = HostLauncher::default()
        .searching(fs)
        .placed(std::sync::Arc::new(move |program, args, _| {
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
            (
                "/bin/sh".to_string(),
                vec![
                    "-c".to_string(),
                    format!("echo placed {program} {}", args.len()),
                ],
            )
        }));
    let command = TurnCommand::new("/no-such-dir-engine-guard/claude");
    let TurnLaunch::NotStarted(failure) = answer(launcher.launch(&command, &limits())).1 else {
        panic!("a program that is not there started");
    };
    assert!(failure.deterministic, "{failure:?}");
    assert!(
        !asked.load(std::sync::atomic::Ordering::SeqCst),
        "the placement was asked for a program that is not there"
    );
}

/// A launcher that places nothing runs the command as given.
#[test]
fn an_unplaced_launcher_runs_the_command_as_given() {
    if !runs_scripts() {
        return;
    }
    let (_dir, command) = program("#!/bin/sh\necho as-given\n");
    let output = over(launch(&command, &limits()));
    assert_eq!(output.stdout, b"as-given\n");
}

/// Composed with scope-systemd's placement, where a systemd user manager answers: the command runs in a ctxloom-engine scope, its own environment and nothing the placement needed; and a runaway among such commands is OOM-killed alone while the next runs. Skipped, saying so, elsewhere.
#[test]
fn a_command_placed_by_scope_systemd_runs_in_its_own_capped_scope() {
    let fs: std::sync::Arc<dyn Fs> =
        std::sync::Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap());
    let env = process_env::EnvSnapshot::from_process();
    if !runs_scripts() || scope_systemd::Reach::on_host(fs.as_ref(), &env).is_err() {
        let test = std::thread::current();
        eprintln!(
            "SKIP {}: no systemd user manager answers here",
            test.name().unwrap_or("a test")
        );
        return;
    }
    let settings = scope_systemd::settings::Settings {
        memory_max: Some("64M".to_string()),
        swap_max: "0".to_string(),
        ..Default::default()
    };
    let say: scope_systemd::scope::Say = std::sync::Arc::new(|_: &str| {});
    let place = scope_systemd::scope::EngineScope::new((fs, &env), &settings, say)
        .unwrap()
        .placer();
    let launcher = HostLauncher::default().placed(place);

    let (_dir, mut command) = program(
        "#!/bin/sh\n/bin/cat /proc/self/cgroup\necho \"runtime=${XDG_RUNTIME_DIR-unset}\"\necho \"invocation=${INVOCATION_ID-unset}\"\n",
    );
    command.env.insert("PATH".into(), "/usr/bin:/bin".into());
    let output = over(answer(launcher.launch(&command, &limits())).1);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("ctxloom-engine-"), "{text}");
    assert!(text.contains("runtime=unset"), "{text}");
    assert!(text.contains("invocation=unset"), "systemd adds INVOCATION_ID to a scope's processes; the engine's environment is its own whole: {text}");

    let (_dir, mut runaway) = program(
        "#!/bin/sh\nx=$(/usr/bin/head -c 400000000 /dev/zero | /usr/bin/tr '\\0' a)\necho survived\n",
    );
    runaway.env.insert("PATH".into(), "/usr/bin:/bin".into());
    let output = over(answer(launcher.launch(&runaway, &limits())).1);
    assert!(
        output.exit.signal == Some(9) || output.exit.code == Some(137),
        "{output:?}"
    );
    assert!(!output.stdout.starts_with(b"survived"), "{output:?}");
    let (_dir, mut after) = program("#!/bin/sh\necho again\n");
    after.env.insert("PATH".into(), "/usr/bin:/bin".into());
    let output = over(answer(launcher.launch(&after, &limits())).1);
    assert_eq!(output.stdout, b"again\n");
}
