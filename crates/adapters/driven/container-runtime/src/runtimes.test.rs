//! The runtimes on a `PATH`. The runtimes here are scripts that answer (or
//! do not) as a daemon would, so no real runtime is needed or touched
//! (Go: `hermetic_runtimes_test.go`, `runtime_test.go`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Perms, Rooted};
use isolation_ports::{ContainerRuntimes, RuntimeFacts};
use os::Mode;
use process_env::EnvSnapshot;

use super::HostRuntimes;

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

/// A filesystem of the test's own, and a `bin` directory in it.
pub(crate) fn machine() -> (Arc<Rooted>, PathBuf) {
    let fs = Arc::new(Rooted::temp().unwrap());
    let bin = os::fixture("/bin");
    fs.create_dir_all(&bin, Mode::DIR).unwrap();
    (fs, bin)
}

/// A runtime that runs `body`.
pub(crate) fn script(fs: &Rooted, dir: &Path, name: &str, body: &str) {
    let text = format!("#!/bin/sh\n{body}\n");
    fixture_program::install_program(fs, &dir.join(name), &text).unwrap();
}

/// The snapshot the runtimes' markers are read from: none of its own.
fn env() -> Arc<EnvSnapshot> {
    Arc::new(EnvSnapshot::of(Vec::<(&str, &str)>::new()))
}

pub(crate) fn runtimes(fs: &Arc<Rooted>, dirs: &[&Path]) -> HostRuntimes {
    HostRuntimes::new(
        fs.clone(),
        env(),
        dirs.iter().map(PathBuf::from).collect(),
        Duration::from_secs(5),
    )
}

// j002200/container.feature "no container runtime is installed": a PATH with
// neither binary has no runtime.
#[test]
fn no_runtime_on_the_path_means_none_installed() {
    let (fs, empty) = machine();
    assert!(runtimes(&fs, &[&empty]).installed().is_empty());
    assert!(runtimes(&fs, &[]).installed().is_empty());
}

#[test]
fn an_installed_runtime_is_reachable_when_info_answers() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(&fs, &bin, "docker", "[ \"$1\" = info ] && exit 0; exit 1");
    assert_eq!(
        runtimes(&fs, &[&bin]).installed(),
        vec![RuntimeFacts {
            name: "docker".to_string(),
            reachable: true
        }]
    );
}

#[test]
fn an_installed_runtime_whose_daemon_is_down_is_listed_unreachable() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(&fs, &bin, "podman", "exit 1");
    assert_eq!(
        runtimes(&fs, &[&bin]).installed(),
        vec![RuntimeFacts {
            name: "podman".to_string(),
            reachable: false
        }]
    );
}

// A runtime that never answers is bounded, not waited on.
#[test]
fn a_runtime_that_never_answers_is_unreachable_within_the_bound() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(&fs, &bin, "docker", "exec sleep 30");
    let slow = HostRuntimes::new(
        fs.clone(),
        env(),
        vec![bin.clone()],
        Duration::from_millis(200),
    );
    let started = std::time::Instant::now();
    let found = slow.installed();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(found.len(), 1);
    assert!(!found[0].reachable);
}

// docker is preferred over podman (Go: runtimeCandidates order).
#[test]
fn docker_comes_before_podman() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(&fs, &bin, "podman", "exit 0");
    script(&fs, &bin, "docker", "exit 0");
    let names: Vec<String> = runtimes(&fs, &[&bin])
        .installed()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, vec!["docker", "podman"]);
}

// The names the port says are the names it probes, in the order it prefers.
#[test]
fn the_known_names_are_the_probed_ones_in_preference_order() {
    let (fs, bin) = machine();
    assert_eq!(runtimes(&fs, &[&bin]).known(), vec!["docker", "podman"]);
}

// A runtime is found by the file name the host runs a command by (`docker`;
// `docker.exe` on Windows, where an extensionless `docker` is no program),
// whether or not it answers.
#[test]
fn a_runtime_is_found_by_the_name_the_host_runs_it_by() {
    let (fs, bin) = machine();
    let flavor = os::host().flavor();
    if flavor == os::Flavor::Unix {
        script(&fs, &bin, "podman", "exit 1");
    } else {
        // A file named as Windows runs a program; never a program that answers.
        fs.write_atomic(
            &bin.join(flavor.program_file("podman")),
            b"not a program",
            Perms::Exact(Mode::FILE),
        )
        .unwrap();
    }
    let found = runtimes(&fs, &[&bin]).installed();
    let names: Vec<&str> = found.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["podman"]);
    assert!(!found[0].reachable, "it does not answer");
}

// A file that is not executable is not a runtime: on unix one with no
// execute bit; on Windows one with no extension PATHEXT names.
#[test]
fn a_file_that_cannot_be_run_is_not_a_runtime() {
    let (fs, bin) = machine();
    fs.write_atomic(
        &bin.join("docker"),
        b"not a program",
        Perms::Exact(Mode::FILE),
    )
    .unwrap();
    assert!(runtimes(&fs, &[&bin]).installed().is_empty());
}

#[test]
fn an_image_is_present_when_the_runtime_inspects_it() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(
        &fs,
        &bin,
        "docker",
        "[ \"$1 $2 $3\" = \"image inspect ctxloom-agent-mock\" ] && exit 0; exit 1",
    );
    let found = runtimes(&fs, &[&bin]);
    assert!(found.image_present_by_name("docker", "ctxloom-agent-mock"));
    assert!(!found.image_present_by_name("docker", "ctxloom-agent-other"));
    assert!(!found.image_present_by_name("podman", "ctxloom-agent-mock"));
}

// A directory called docker is no program, whatever its mode.
#[test]
fn a_directory_is_not_a_runtime() {
    let (fs, bin) = machine();
    fs.create_dir_all(&bin.join("docker"), Mode::DIR).unwrap();
    assert!(runtimes(&fs, &[&bin]).installed().is_empty());
}

// An empty PATH entry is not the working directory.
#[test]
fn the_path_of_the_environment_is_split_without_empty_entries() {
    let (fs, _) = machine();
    let env = Arc::new(EnvSnapshot::of([(
        "PATH",
        std::env::join_paths(["/a", "", "/b"]).unwrap(),
    )]));
    let found = HostRuntimes::from_env(fs.clone(), env.clone());
    let expected = vec![PathBuf::from("/a"), PathBuf::from("/b")];
    assert_eq!(found.dirs, expected);
    assert!(found.dirs.iter().all(|d| !d.as_os_str().is_empty()));
    assert_eq!(found.answer_within, Duration::from_secs(10));
    assert_eq!(found.drain_grace, Duration::from_secs(2));
}

// The runtime is run in the runtimes' environment, and only that one.
#[test]
fn a_runtime_runs_in_exactly_the_environment_it_was_given() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(
        &fs,
        &bin,
        "docker",
        "[ \"${MARK-unset}\" = seen ] && [ \"${OTHER-unset}\" = unset ]",
    );
    let with = |vars: &[(&str, &str)]| {
        HostRuntimes::new(
            fs.clone(),
            Arc::new(EnvSnapshot::of(vars.iter().copied())),
            vec![bin.clone()],
            Duration::from_secs(5),
        )
        .installed()
    };
    assert!(with(&[("MARK", "seen")])[0].reachable);
    assert!(!with(&[("MARK", "seen"), ("OTHER", "x")])[0].reachable);
    assert!(!with(&[])[0].reachable);
}

// What a runtime started goes with it when it is killed.
#[test]
fn a_helper_a_runtime_started_is_killed_with_it() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(
        &fs,
        &bin,
        "docker",
        "sleep 30 &\necho $! > \"$(dirname \"$0\")/helper\"\nwait",
    );
    // A loaded machine may not have started the helper by the first limit:
    // ask again with a longer one until it has.
    let started = std::time::Instant::now();
    for secs in [1, 5, 25] {
        let slow = HostRuntimes::new(
            fs.clone(),
            env(),
            vec![bin.clone()],
            Duration::from_secs(secs),
        );
        assert!(!slow.installed()[0].reachable);
        if fs.exists(&bin.join("helper")).unwrap() {
            break;
        }
    }
    assert!(started.elapsed() < Duration::from_secs(40));
    let pid = fs.read_to_string(&bin.join("helper")).unwrap();
    // The run sends SIGKILL to the runtime's whole process group and reaps
    // the runtime, not its descendants: the helper dies when the kernel next
    // runs it, which can be just after the run returned (it was caught in
    // state `R`). So it is looked at until it is gone, for a bounded time
    // (the bounded look is forced in taskloom-cli-client's
    // `a_helper_seen_alive_before_its_kill_lands_is_gone_within_the_bound`).
    let until = std::time::Instant::now() + Duration::from_secs(10);
    let mut helper = Helper::of(pid.trim());
    while !helper.is_gone() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
        helper = Helper::of(pid.trim());
    }
    assert!(helper.is_gone(), "{helper:?}");
}

/// What became of a process the test started.
#[derive(Debug)]
enum Helper {
    /// Its `/proc/<pid>` is absent: reaped.
    Gone,
    /// It still has a `/proc/<pid>`, in this state.
    Alive(ProcessState),
}

impl Helper {
    /// The process `pid` as `/proc/<pid>/stat` has it now.
    fn of(pid: &str) -> Self {
        let stat = Path::new("/proc").join(pid).join("stat");
        let host = file_system::Os::new(os::host(), Path::new(os::host().flavor().top())).unwrap();
        match host.read_to_string(&stat) {
            Ok(line) => Helper::Alive(
                ProcessState::of_stat(&line).unwrap_or_else(|| panic!("unreadable stat: {line:?}")),
            ),
            // The stat file went with the process (perhaps between the two calls).
            Err(_) if !host.exists(&stat).unwrap() => Helper::Gone,
            Err(e) => panic!("{}: {e}", stat.display()),
        }
    }

    /// Gone, or a zombie nobody has reaped yet (an orphan waits for init), or
    /// dead and caught at the instant it is being reaped.
    fn is_gone(&self) -> bool {
        matches!(
            self,
            Helper::Gone
                | Helper::Alive(ProcessState::Zombie)
                | Helper::Alive(ProcessState::Reaping)
        )
    }
}

/// A process's state as the Linux kernel reports it in `/proc/<pid>/stat`
/// (proc(5)); the kernel's one-letter codes are read here and nowhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcessState {
    /// `R`: running or runnable.
    Running,
    /// `S`: interruptible sleep.
    Sleeping,
    /// `D`: uninterruptible (disk) sleep.
    DiskSleep,
    /// `T`: stopped by a signal.
    Stopped,
    /// `t`: stopped by a tracer.
    TracingStop,
    /// `I`: an idle kernel thread.
    Idle,
    /// `Z`: exited, not yet waited for by its parent.
    Zombie,
    /// `X` (`x` before Linux 3.13), the kernel's EXIT_DEAD: being reaped,
    /// the instant between its parent's wait and its `/proc` entry going.
    Reaping,
    /// A letter this test has no name for.
    Other(char),
}

impl ProcessState {
    /// The state in a stat line `pid (comm) state ...`. The command name may
    /// hold spaces and `)`, so the state is the first field after the LAST
    /// `)`. `None` when the line has no such field.
    fn of_stat(line: &str) -> Option<Self> {
        let (_, rest) = line.rsplit_once(')')?;
        let mut fields = rest.split_ascii_whitespace();
        let field = fields.next()?;
        let mut letters = field.chars();
        let letter = letters.next()?;
        if letters.next().is_some() || !letter.is_ascii_alphabetic() {
            return None;
        }
        Some(match letter {
            'R' => Self::Running,
            'S' => Self::Sleeping,
            'D' => Self::DiskSleep,
            'T' => Self::Stopped,
            't' => Self::TracingStop,
            'I' => Self::Idle,
            'Z' => Self::Zombie,
            'X' | 'x' => Self::Reaping,
            other => Self::Other(other),
        })
    }
}

// The state is read after the last `)`, by its name, and garbage is none.
#[test]
fn a_stat_line_s_state_is_read_by_name() {
    let tricky = "4242 (a ) Z odd) R 1 4242 4242 0 -1 4194560";
    assert_eq!(ProcessState::of_stat(tricky), Some(ProcessState::Running));
    for (letter, state) in [
        ('R', ProcessState::Running),
        ('S', ProcessState::Sleeping),
        ('D', ProcessState::DiskSleep),
        ('T', ProcessState::Stopped),
        ('t', ProcessState::TracingStop),
        ('I', ProcessState::Idle),
        ('Z', ProcessState::Zombie),
        ('X', ProcessState::Reaping),
        ('x', ProcessState::Reaping),
        ('W', ProcessState::Other('W')),
    ] {
        let line = format!("7 (sleep 30) {letter} 1 7 7 0 -1\n");
        assert_eq!(ProcessState::of_stat(&line), Some(state), "{line}");
    }
    for garbage in [
        "",
        "7 sleep Z 1",
        "7 (sleep)",
        "7 (sleep)   ",
        "7 (sleep) ZZ 1",
        "7 (sleep) 9 1",
        "7 (sleep) - 1",
    ] {
        assert_eq!(ProcessState::of_stat(garbage), None, "{garbage:?}");
    }
}

/// A helper that holds the runtime's pipes after the runtime exits, until
/// the file `release` appears beside the script (or 30 seconds, its own
/// bound), its pid in `helper`. A runtime that exits normally is not killed
/// with what it started (run-within: the descendant may be meant to stay),
/// so the test lets it go itself.
const HELD: &str = "d=$(dirname \"$0\")\n\
    ( i=0; while [ ! -e \"$d/release\" ] && [ \"$i\" -lt 3000 ]; do sleep 0.01; i=$((i+1)); done ) &\n\
    echo $! > \"$d/helper\"\n";

/// Lets a [`HELD`] helper go when dropped, whether the test passed or not.
struct Release<'a>(&'a Rooted, PathBuf);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        let _ = self
            .0
            .write_atomic(&self.1.join("release"), b"", Perms::Exact(Mode::FILE));
    }
}

// A helper that outlives an answering runtime does not hold the caller, and
// is gone once let go.
#[test]
fn a_helper_that_outlives_the_runtime_does_not_hold_the_caller() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(&fs, &bin, "docker", &format!("{HELD}exit 0"));
    let release = Release(&fs, bin.clone());
    let found = HostRuntimes::new(
        fs.clone(),
        env(),
        vec![bin.clone()],
        Duration::from_secs(30),
    )
    .drain_grace(Duration::from_millis(50));
    let started = std::time::Instant::now();
    assert!(found.installed()[0].reachable);
    assert!(started.elapsed() < Duration::from_secs(4));
    let pid = fs.read_to_string(&bin.join("helper")).unwrap();
    assert!(
        !run_within::process_gone(pid.trim()),
        "the helper held the pipes"
    );
    drop(release);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !run_within::process_gone(pid.trim()) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        run_within::process_gone(pid.trim()),
        "the helper {pid} outlived the test"
    );
}

const ANSWERS: &str = "[ \"$1\" = info ] && exit 0; exit 1";
const SILENT: &str = "exit 1";

/// A machine with `docker` and `podman` scripts of the given bodies.
fn with_engines(docker: &str, podman: &str) -> (Arc<Rooted>, PathBuf) {
    let (fs, bin) = machine();
    script(&fs, &bin, "docker", docker);
    script(&fs, &bin, "podman", podman);
    (fs, bin)
}

// A machine whose docker answers and whose podman answers too: the rootless
// engine is podman, never docker standing first in the list.
#[test]
fn podman_is_the_rootless_engine_when_docker_answers_as_well() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = with_engines(ANSWERS, ANSWERS);
    let engine = runtimes(&fs, &[&bin]).rootless_engine().expect("an engine");
    assert_eq!(engine.runtime, "podman");
    assert_eq!(engine.cli, crate::Cli::Podman);
    assert_eq!(
        engine.program.file_name(),
        Some(std::ffi::OsStr::new("podman"))
    );
}

// Docker alone answering is no rootless engine, and is never taken for one.
#[test]
fn an_answering_docker_alone_is_not_a_rootless_engine() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = with_engines(ANSWERS, SILENT);
    assert_eq!(
        runtimes(&fs, &[&bin]).rootless_engine().unwrap_err(),
        super::Unavailable::NotRootless
    );
}

#[test]
fn engines_that_do_not_answer_are_none_answering() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = with_engines(SILENT, SILENT);
    assert_eq!(
        runtimes(&fs, &[&bin]).rootless_engine().unwrap_err(),
        super::Unavailable::NoneAnswers
    );
}

#[test]
fn no_engine_on_the_path_is_none_installed_for_a_rootless_engine() {
    let (fs, empty) = machine();
    assert_eq!(
        runtimes(&fs, &[&empty]).rootless_engine().unwrap_err(),
        super::Unavailable::NoneInstalled
    );
}

// The trait's answer is the one selection: podman though docker answers too.
#[test]
fn the_rootless_runtime_is_podman_when_docker_answers_as_well() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = with_engines(ANSWERS, ANSWERS);
    assert_eq!(
        runtimes(&fs, &[&bin]).rootless_runtime().as_deref(),
        Some("podman")
    );
    let (fs, bin) = with_engines(ANSWERS, SILENT);
    assert_eq!(runtimes(&fs, &[&bin]).rootless_runtime(), None);
}
