//! What a client gives the daemon it spawns, and how long it waits for it.

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::LibError;
use daemon_api_client::Backoff;
use hook_sink_grpc::Health;

use super::{
    account_home, await_restart, clock_offset, daemon_env, daemon_home, declared_harness,
    give_up_refusal, holder_left, instance_lock, own_executable, replaced_at_its_path, request_id,
    tail_of, under_home, wait_for_daemon, wait_of, Died, Holder, NotServing, Patience, Phase,
    Waited, ACCOUNT_HOME_VARIABLE, CALL_WAIT, CLOCK_OFFSET_VARIABLE, DELIVERY_MARGIN, DESTROY_WAIT,
    HOOK_BOUND, SPAWN_WAIT, WAIT_VARIABLE,
};

fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
        .collect()
}

fn names(env: &[(OsString, OsString)]) -> Vec<String> {
    let mut names: Vec<String> = env
        .iter()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn value<'a>(env: &'a [(OsString, OsString)], name: &str) -> Option<&'a OsString> {
    env.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

// S16, M11: a spawn and a delivery fit in a hook's bound together.
#[test]
fn a_spawn_wait_leaves_a_delivery_room_within_a_hooks_bound() {
    assert!(
        SPAWN_WAIT + DELIVERY_MARGIN <= HOOK_BOUND,
        "{SPAWN_WAIT:?} + {DELIVERY_MARGIN:?} > {HOOK_BOUND:?}"
    );
}

// M8: on Windows a variable's name is matched as Windows compares names, so
// `Path` and `SystemRoot` pass, and what a Windows program needs to start
// passes too; the spawner's profile and its folders do not (the daemon's
// home is the account's, never its spawner's).
#[test]
fn a_windows_daemon_is_given_its_path_and_startup_variables_whatever_their_case() {
    let given = daemon_env(
        os::Flavor::Windows,
        vars(&[
            ("Path", "C:\\bin"),
            ("SystemRoot", "C:\\Windows"),
            ("SystemDrive", "C:"),
            ("windir", "C:\\Windows"),
            ("TEMP", "C:\\t"),
            ("TMP", "C:\\t"),
            ("PATHEXT", ".EXE"),
            ("ComSpec", "C:\\cmd.exe"),
            ("APPDATA", "C:\\a"),
            ("LOCALAPPDATA", "C:\\l"),
            ("USERPROFILE", "C:\\u"),
            ("ANTHROPIC_API_KEY", "a key"), // gitleaks:allow
            ("Secret", "s"),
        ]),
        None,
    );
    let mut expected = vec![
        "Path",
        "SystemRoot",
        "SystemDrive",
        "windir",
        "TEMP",
        "TMP",
        "PATHEXT",
        "ComSpec",
    ];
    expected.sort_unstable();
    assert_eq!(names(&given), expected);
    assert_eq!(value(&given, "Path"), Some(&OsString::from("C:\\bin")));
}

// On unix names are case-sensitive: `Path` is not `PATH`, and no credential
// of the spawner's crosses, nor its HOME or its confinement (the daemon's
// home is the account's).
#[test]
fn a_unix_daemon_is_given_what_it_needs_and_no_credential() {
    let given = daemon_env(
        os::Flavor::Unix,
        vars(&[
            ("PATH", "/bin"),
            ("Path", "/elsewhere"),
            ("HOME", "/home/u"),
            ("TMPDIR", "/tmp"),
            ("LANG", "C"),
            ("LC_ALL", "C"),
            ("ANTHROPIC_API_KEY", "a key"), // gitleaks:allow
            ("CLAUDE_CONFIG_DIR", "/confined"),
            ("XDG_CONFIG_HOME", "/confined/xdg"),
        ]),
        None,
    );
    let mut expected = vec!["PATH", "TMPDIR", "LANG", "LC_ALL"];
    expected.sort_unstable();
    assert_eq!(names(&given), expected);
}

// A project's seal key is ctxloom's own, per project (owner ruling
// 2026-11-27): no daemon-wide key crosses to the detached daemon, whatever the spawner's
// environment holds.
#[test]
fn a_daemon_is_given_no_seal_key_of_the_spawners() {
    let given = daemon_env(
        os::Flavor::Unix,
        vars(&[
            ("CTXLOOM_SEAL_KEY", "k"),            // gitleaks:allow
            ("CTXLOOM_SEAL_KEY_PREVIOUS", "p,q"), // gitleaks:allow
            ("ANTHROPIC_API_KEY", "a key"),       // gitleaks:allow
        ]),
        None,
    );
    assert!(names(&given).is_empty(), "{:?}", names(&given));
}

// The daemon's ctxloom home is its spawner's CTXLOOM_DATA_DIR when it set one
// (once, whatever the spawner's own variable said), and else none: the
// daemon then serves the account's home.
#[test]
fn a_daemons_ctxloom_home_is_its_spawners_ctxloom_home_alone() {
    let given = daemon_env(
        os::Flavor::Unix,
        vars(&[
            (run_ports::DATA_DIR_VARIABLE, "/stale"),
            ("HOME", "/home/u"),
        ]),
        Some(Path::new("/home/u/.ctxloom-rs")),
    );
    assert_eq!(
        value(&given, run_ports::DATA_DIR_VARIABLE),
        Some(&OsString::from("/home/u/.ctxloom-rs"))
    );
    assert_eq!(
        given
            .iter()
            .filter(|(n, _)| n == run_ports::DATA_DIR_VARIABLE)
            .count(),
        1
    );
    let given = daemon_env(
        os::Flavor::Unix,
        vars(&[
            (run_ports::DATA_DIR_VARIABLE, "/stale"),
            ("HOME", "/home/u"),
        ]),
        None,
    );
    assert!(names(&given).is_empty(), "{given:?}");
}

/// An environment of `pairs`, unix, its working directory `/`.
fn snapshot(pairs: &[(&str, &str)]) -> process_env::EnvSnapshot {
    process_env::EnvSnapshot::from_parts(
        os::Flavor::Unix,
        Ok(std::path::PathBuf::from("/")),
        std::path::PathBuf::from("/tmp"),
        vars(pairs),
    )
}

// One daemon per OS USER: the account's home is the system's (a test's
// override first, and under test-support HOME when none is named), never
// a moved HOME.
#[test]
fn the_accounts_home_is_the_tests_override_first() {
    let env = snapshot(&[(ACCOUNT_HOME_VARIABLE, "/account"), ("HOME", "/moved")]);
    assert_eq!(
        account_home(&env),
        Some(std::path::PathBuf::from("/account"))
    );
    let env = snapshot(&[("HOME", "/moved")]);
    assert_eq!(account_home(&env), Some(std::path::PathBuf::from("/moved")));
    // An engine's hook process: its HOME the session home, ctxloom's home
    // the test's (slice 4 U7).
    let env = snapshot(&[
        ("HOME", "/session-home"),
        (run_ports::DATA_DIR_VARIABLE, "/ctxloom-rs/.ctxloom"),
    ]);
    assert_eq!(
        account_home(&env),
        Some(std::path::PathBuf::from("/ctxloom-rs"))
    );
    let env = snapshot(&[
        (ACCOUNT_HOME_VARIABLE, "/account"),
        (run_ports::DATA_DIR_VARIABLE, "/ctxloom-rs/.ctxloom"),
    ]);
    assert_eq!(
        account_home(&env),
        Some(std::path::PathBuf::from("/account"))
    );
}

// The daemon's home (M4) is its CTXLOOM_DATA_DIR when it was given one, else the
// account's, never its HOME.
#[test]
fn the_daemons_home_is_its_ctxloom_home_else_the_accounts_never_its_home() {
    let env = snapshot(&[(ACCOUNT_HOME_VARIABLE, "/account"), ("HOME", "/moved")]);
    assert_eq!(
        daemon_home(&env),
        Some(std::path::PathBuf::from("/account/.ctxloom"))
    );
    let env = snapshot(&[
        (ACCOUNT_HOME_VARIABLE, "/account"),
        ("HOME", "/moved"),
        (run_ports::DATA_DIR_VARIABLE, "/ctxloom-rs"),
    ]);
    assert_eq!(
        daemon_home(&env),
        Some(std::path::PathBuf::from("/ctxloom-rs"))
    );
}

// The single-instance lock is the ACCOUNT's (its home's
// `.ctxloom/daemon/daemon.lock`), whatever ctxloom home the process has.
#[test]
fn the_instance_lock_is_under_the_accounts_home_whatever_the_ctxloom_home() {
    let env = snapshot(&[
        (ACCOUNT_HOME_VARIABLE, "/account"),
        ("HOME", "/moved"),
        (run_ports::DATA_DIR_VARIABLE, "/ctxloom-rs"),
    ]);
    let wiring = crate::Wiring::new(std::sync::Arc::new(env)).unwrap();
    assert_eq!(
        instance_lock(&wiring),
        std::path::PathBuf::from("/account/.ctxloom/daemon/daemon.lock")
    );
}

// A destroy's deadline is sized to its worktrees' git, each invocation
// bounded by worktree-git's own timeout, with a read's wait to spare.
#[test]
fn a_destroys_deadline_outlasts_its_worktrees_git() {
    assert_eq!(
        DESTROY_WAIT,
        worktree_git::DEFAULT_TIMEOUT * 60 + CALL_WAIT,
        "sixty git invocations at their whole timeout, plus a read's wait"
    );
}

// Each write's request id is fresh.
#[test]
fn each_request_id_is_fresh() {
    let (one, two) = (request_id(), request_id());
    assert_ne!(one, two);
    assert!(uuid::Uuid::parse_str(&one).is_ok(), "{one}");
}

// Step 8 Q1: a launch's `--project ../api` is the sibling directory, by its
// words alone. A directory in no project is refused naming the path as it was
// read, so the refusal shows what the words came to.
fn unknown_project_at(base: &str, dir: &str) -> String {
    let env = std::sync::Arc::new(process_env::EnvSnapshot::of([(
        "HOME",
        "/nonexistent-home",
    )]));
    let wiring = crate::Wiring::at(env, std::path::PathBuf::from("/nonexistent-ctxloom-home"));
    let resolve = super::project_resolver(&wiring, std::path::PathBuf::from(base));
    match resolve(dir) {
        Err(daemon_api_client::CallError::Refused(daemon_api_client::Rejection::Api(
            daemon_api_client::ApiRejection::ProjectUnknown { cwd },
        ))) => cwd,
        other => panic!("{base} + {dir} is no project, got {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_projects_directory_is_read_lexically() {
    assert_eq!(unknown_project_at("/w/project", "../api"), "/w/api");
    assert_eq!(unknown_project_at("/w", "./a/b/.."), "/w/a");
}

// The top of an absolute path has no parent: climbing above it stays at it.
#[test]
fn a_projects_directory_above_the_root_is_the_root() {
    assert_eq!(unknown_project_at("/", ".."), "/");
    assert_eq!(unknown_project_at("/w", "../../.."), "/");
}

// The daemon log's path as a person reads it is `~` and the rest joined by
// the platform's separator: never a mix of `/` and `\` on Windows.
#[test]
fn a_path_under_the_home_is_said_with_the_platforms_separator() {
    let below = Path::new(".ctxloom").join("daemon").join("daemon.log");
    assert_eq!(
        under_home(os::Flavor::Unix, &below),
        "~/.ctxloom/daemon/daemon.log"
    );
    assert_eq!(
        under_home(os::Flavor::Windows, &below),
        r"~\.ctxloom\daemon\daemon.log"
    );
}

/// A discovery of `home`'s daemon at an endpoint nothing listens on.
fn dead_discovery(home: &str) -> run_ports::Discovery {
    run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 7,
        endpoint: "https://127.0.0.1:1".to_string(),
        cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: run_ports::Token::from_bytes([7; 32]),
        home: home.to_string(),
    }
}

// The lean hook RPC (owner budget 2026-11-18): a hook's one call asks the
// daemon its discovery file names with NO health check (a TLS connection of
// its own), so even a daemon that would not answer one is named; never a
// daemon of another home.
#[test]
fn test_a_hooks_unprobed_daemon_is_its_homes_discovery_without_a_health_check() {
    let world = crate::fixtures::World::new("hook-unprobed");
    let wiring = world.wiring();
    let env = std::sync::Arc::clone(wiring.env());
    assert!(
        super::hook_daemon_unprobed(&env).is_none(),
        "none published"
    );
    let home = wiring.home().display().to_string();
    super::publish_for_test(&wiring, &dead_discovery(&home));
    let found = super::hook_daemon_unprobed(&env).expect("named, unprobed");
    assert_eq!(found.endpoint, "https://127.0.0.1:1");
    assert!(
        super::hook_daemon_serving(&env).is_none(),
        "probed, it is not live"
    );
    super::publish_for_test(&wiring, &dead_discovery("/another/home"));
    assert!(
        super::hook_daemon_unprobed(&env).is_none(),
        "another home's"
    );
}

// A daemon that died before it served is told by the END of its log: its
// last lines, blank ones left out, in order.
#[test]
fn a_died_daemon_is_told_by_its_logs_last_lines() {
    let log = "1 serving at x\n\n2 a\n3 b\n   \n4 c\n";
    assert_eq!(tail_of(log, 2), "3 b\n4 c");
    assert_eq!(tail_of(log, 9), "1 serving at x\n2 a\n3 b\n4 c");
    assert_eq!(tail_of("", 3), "");
}

fn offset_of(value: Option<&str>) -> Result<std::time::Duration, duration_text::DurationError> {
    let env = match value {
        Some(text) => process_env::EnvSnapshot::of([(CLOCK_OFFSET_VARIABLE, text)]),
        None => process_env::EnvSnapshot::of(Vec::<(&str, &str)>::new()),
    };
    clock_offset(&env)
}

#[test]
fn test_the_clock_offset_is_zero_when_unset() {
    assert_eq!(offset_of(None).unwrap(), std::time::Duration::ZERO);
    assert_eq!(offset_of(Some("")).unwrap(), std::time::Duration::ZERO);
}

#[test]
fn test_the_clock_offset_reads_any_span_of_the_grammar() {
    let secs = std::time::Duration::from_secs;
    assert_eq!(offset_of(Some("3h")).unwrap(), secs(3 * 3600));
    assert_eq!(offset_of(Some("2d")).unwrap(), secs(2 * 86_400));
    assert_eq!(offset_of(Some("90m")).unwrap(), secs(5400));
    assert_eq!(offset_of(Some("1h30m")).unwrap(), secs(5400));
    assert_eq!(offset_of(Some("0s")).unwrap(), secs(0));
}

#[test]
fn test_a_bare_integer_offset_is_refused() {
    assert!(offset_of(Some("6")).is_err());
    assert!(offset_of(Some("0")).is_err());
}

#[test]
fn test_a_negative_offset_is_refused() {
    assert!(offset_of(Some("-3h")).is_err());
}

#[test]
fn test_an_offset_that_is_no_span_is_refused() {
    assert!(offset_of(Some("soon")).is_err());
}

#[test]
fn test_only_a_test_support_build_reads_the_harness_variable() {
    let set = std::ffi::OsString::from("1");
    assert!(declared_harness(true, Some(&set)));
    // A plain build ignores it: nothing in an install tells a binary not to spawn.
    assert!(!declared_harness(false, Some(&set)));
    assert!(!declared_harness(true, None));
    assert!(!declared_harness(true, Some(std::ffi::OsStr::new(""))));
}

#[test]
fn test_this_very_test_binary_is_never_the_executable_spawned_as_the_daemon() {
    // The decision itself, asserted where a regression would fork-bomb: the
    // run declares its harness (nextest's `guard-homes`), so a test binary
    // never names itself as the daemon.
    assert!(
        process_env::EnvSnapshot::from_process()
            .non_empty(super::HARNESS_VARIABLE)
            .is_some(),
        "run through nextest"
    );
    assert_eq!(own_executable(), None);
}

fn died(status: String) -> Died {
    Died {
        status,
        tail: "held".to_string(),
    }
}

fn exit(code: i32) -> Option<(Option<i32>, String)> {
    Some((Some(code), format!("exit status: {code}")))
}

const MS: fn(u64) -> Duration = Duration::from_millis;

/// A wait of `total` that looks again after `first`, doubling to `cap`, and
/// says what it waits for after `note_after` (none: it says nothing, as a
/// hook's does).
fn patience(total: u64, first: u64, cap: u64, note_after: Option<u64>) -> Patience {
    Patience {
        backoff: Backoff::new(MS(first), MS(cap)),
        total: MS(total),
        note_after: note_after.map(MS),
    }
}

/// How a test's wait pauses: for real, writing down how long.
fn pausing(delays: &mut Vec<Duration>) -> impl FnMut(Duration) + '_ {
    move |delay| {
        delays.push(delay);
        std::thread::sleep(delay);
    }
}

// A daemon that is alive and still warming (its read models replaying) is
// waiting, not hung: it is waited on however long it takes within the
// deadline, and reached the moment its readiness flips. The spawned one
// having lost the lock to it (exit 48) is the usual way to meet one.
#[test]
fn a_warming_daemon_is_waited_on_not_called_hung_and_reached_once_it_is_ready() {
    let mut looks = 0;
    let mut delays = Vec::new();
    let waited = wait_for_daemon(
        (patience(30_000, 1, 4, None), false),
        || {
            looks += 1;
            if looks < 12 {
                Health::Warming
            } else {
                Health::Ready
            }
        },
        || exit(48),
        || Holder::Stays,
        died,
        pausing(&mut delays),
        |_| panic!("a quiet wait says nothing"),
    );
    assert_eq!(waited, Waited::Serving);
    assert_eq!(delays.len(), 11, "it looked again after each warming look");
}

// The old rule called a holder that advertised and did not answer for two
// seconds hung. One that never answers liveness is Down now, and a Down
// holder is waited for until the deadline, which names the phase.
#[test]
fn a_holder_that_never_answers_is_waited_for_until_the_deadline_and_named_not_started() {
    let started = Instant::now();
    let waited = wait_for_daemon(
        (patience(300, 1, 4, None), false),
        || Health::Down,
        || exit(48),
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::TimedOut(Phase::NotStarted));
    assert!(started.elapsed() >= MS(300), "all of its time was given");
    assert!(started.elapsed() < Duration::from_secs(5));
}

// The spawned daemon lost the lock to a holder that was stopping; once the
// holder lets go with nothing serving, the client starts the replacement
// itself (once) and waits for that one, not for an advertisement that the
// holder will never make.
#[test]
fn a_spawn_that_lost_the_lock_to_a_holder_that_let_go_is_replaced_and_waited_for() {
    let replaced = std::cell::Cell::new(0);
    let waited = wait_for_daemon(
        (patience(30_000, 1, 4, None), false),
        || {
            if replaced.get() > 0 {
                Health::Ready
            } else {
                Health::Down
            }
        },
        || exit(48),
        || {
            replaced.set(replaced.get() + 1);
            Holder::Replaced
        },
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::Serving);
    assert_eq!(replaced.get(), 1);
}

#[test]
fn a_daemon_that_stays_warming_to_the_deadline_is_named_warming() {
    let waited = wait_for_daemon(
        (patience(100, 1, 4, None), false),
        || Health::Warming,
        || None,
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::TimedOut(Phase::Warming));
}

// Liveness NOT_SERVING after it has served is a third thing: waited on (it
// may recover, or exit and be replaced), and named so at the deadline.
#[test]
fn a_daemon_that_stays_stalled_to_the_deadline_is_named_stalled() {
    let waited = wait_for_daemon(
        (patience(100, 1, 4, None), false),
        || Health::Stalled,
        || None,
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::TimedOut(Phase::Stalled));
}

// The phase is the LAST one seen, not the first or the worst.
#[test]
fn the_deadline_names_the_last_phase_seen() {
    let mut looks = 0;
    let waited = wait_for_daemon(
        (patience(100, 1, 4, None), false),
        || {
            looks += 1;
            if looks < 3 {
                Health::Warming
            } else {
                Health::Down
            }
        },
        || None,
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::TimedOut(Phase::NotStarted));
}

// The waits between looks are the backoff's: they grow, and stop at the cap.
#[test]
fn the_waits_between_looks_grow_and_stop_at_the_cap() {
    let mut delays = Vec::new();
    wait_for_daemon(
        (patience(120, 1, 8, None), false),
        || Health::Down,
        || None,
        || Holder::Stays,
        died,
        pausing(&mut delays),
        |_| {},
    );
    assert_eq!(delays[..5], [MS(1), MS(2), MS(4), MS(8), MS(8)]);
    // The last may be cut short by the deadline; none exceeds the cap.
    assert!(delays.iter().all(|delay| *delay <= MS(8)));
}

// After a while a client that waits of its own accord says what it waits for,
// once, naming the phase it is in then.
#[test]
fn a_long_wait_says_once_what_it_waits_for() {
    let mut said = Vec::new();
    let mut looks = 0;
    wait_for_daemon(
        (patience(300, 5, 10, Some(40)), false),
        || {
            looks += 1;
            if looks < 4 {
                Health::Down
            } else {
                Health::Warming
            }
        },
        || None,
        || Holder::Stays,
        died,
        std::thread::sleep,
        |phase| said.push(phase),
    );
    assert_eq!(said, [Phase::Warming], "once, in the phase it was in");
}

#[test]
fn a_wait_that_ends_before_it_is_long_says_nothing() {
    let mut said = 0;
    let waited = wait_for_daemon(
        (patience(300, 1, 4, Some(5_000)), false),
        || Health::Ready,
        || None,
        || Holder::Stays,
        died,
        |_| {},
        |_| said += 1,
    );
    assert_eq!(waited, Waited::Serving);
    assert_eq!(said, 0);
}

// A hook's wait is its budget and no more, and says nothing on its stderr.
#[test]
fn a_hooks_wait_gives_up_within_its_budget_and_says_nothing() {
    let budget = MS(200);
    let started = Instant::now();
    let waited = wait_for_daemon(
        (
            Patience::quiet(budget, daemon_api_client::backoff::DEFAULT_WAIT),
            false,
        ),
        || Health::Warming,
        || None,
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| panic!("a hook says nothing"),
    );
    assert_eq!(waited, Waited::TimedOut(Phase::Warming));
    assert!(
        started.elapsed() < budget + Duration::from_secs(1),
        "it gave up at its budget, not the 5 minutes of a command's"
    );
}

// A command waits the longest it is told; a hook never waits longer than its
// bound, nor than that.
#[test]
fn a_commands_wait_is_the_most_it_is_told_and_a_hooks_is_its_bound_or_that_if_less() {
    let max = daemon_api_client::backoff::DEFAULT_WAIT;
    let command = Patience::standard(max);
    assert_eq!(command.total, max);
    assert_eq!(command.note_after, Some(Duration::from_secs(1)));
    assert_eq!(command.backoff, Backoff::for_deadline(max));
    let hook = Patience::quiet(SPAWN_WAIT, max);
    assert_eq!(hook.total, SPAWN_WAIT);
    assert_eq!(hook.note_after, None);
    assert!(hook.total < command.total);
    // A maximum shorter than the hook's bound is the hook's too.
    let short = Duration::from_secs(2);
    assert_eq!(Patience::quiet(SPAWN_WAIT, short).total, short);
    assert_eq!(
        Patience::standard(short).backoff,
        Backoff::for_deadline(short)
    );
}

// The variable that sets the most a client waits: unset it is five minutes,
// otherwise whole seconds above zero, and anything else is refused by name.
#[test]
fn the_most_a_client_waits_is_read_from_its_variable_and_a_bad_value_is_refused() {
    let with = |value: Option<&str>| {
        let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = value
            .map(|v| (WAIT_VARIABLE.into(), v.into()))
            .into_iter()
            .collect();
        wait_of(&process_env::EnvSnapshot::from_parts(
            os::Flavor::Unix,
            Ok(std::path::PathBuf::from("/")),
            std::path::PathBuf::from("/tmp"),
            vars,
        ))
    };
    assert_eq!(with(None), Ok(daemon_api_client::backoff::DEFAULT_WAIT));
    assert_eq!(with(Some("")), Ok(daemon_api_client::backoff::DEFAULT_WAIT));
    assert_eq!(with(Some("2")), Ok(Duration::from_secs(2)));
    for bad in ["0", "soon", "-3", "1.5", "2s"] {
        assert_eq!(
            with(Some(bad)),
            Err(LibError::DaemonWaitInvalid {
                variable: WAIT_VARIABLE.to_string(),
                value: bad.to_string(),
            }),
            "{bad}"
        );
    }
}

/// A connect-only client (run in a session) waits for a daemon's supervisor
/// to restart a lost daemon: it looks until one serves, pausing by a backoff
/// that doubles from its first delay to its cap, and answers once one does.
#[test]
fn a_connect_only_wait_looks_with_doubling_delays_until_a_restart_serves() {
    let mut looks = 0;
    let mut delays = Vec::new();
    let served = await_restart(
        patience(30_000, 1, 8, None),
        || {
            looks += 1;
            if looks < 7 {
                Health::Down
            } else {
                Health::Ready
            }
        },
        pausing(&mut delays),
        |_| panic!("a quiet wait says nothing"),
    );
    assert!(served);
    assert_eq!(delays, [MS(1), MS(2), MS(4), MS(8), MS(8), MS(8)]);
}

/// Past its total a connect-only wait gives up: no daemon served, and it
/// gave all the time it was given (and no more than that, plus a pause).
#[test]
fn a_connect_only_wait_gives_up_past_its_total() {
    let started = Instant::now();
    let served = await_restart(
        patience(300, 1, 4, None),
        || Health::Down,
        std::thread::sleep,
        |_| {},
    );
    assert!(!served);
    assert!(started.elapsed() >= MS(300), "all of its time was given");
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A connect-only wait says once, after its note time, what it waits for
/// (the coded `daemon-waiting` note an agent's tool output shows), however
/// long it goes on, and names the phase the daemon is in.
#[test]
fn a_connect_only_wait_says_once_what_it_waits_for() {
    let mut said = Vec::new();
    let served = await_restart(
        patience(300, 1, 4, Some(20)),
        || Health::Warming,
        std::thread::sleep,
        |phase| said.push(phase),
    );
    assert!(!served);
    assert_eq!(said, [Phase::Warming]);
}

/// A connect-only client's default total is fifteen minutes (owner,
/// 2026-12-10), the variable every client's wait is set by sets it, and a
/// client outside a session keeps its five.
#[test]
fn a_connect_only_clients_default_wait_is_fifteen_minutes_and_the_variable_sets_it() {
    let with = |session: bool, value: Option<&str>| {
        let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = Vec::new();
        if session {
            vars.push((
                run_ports::SESSION_VARIABLE.into(),
                "projects/p/sessions/s".into(),
            ));
        }
        if let Some(v) = value {
            vars.push((WAIT_VARIABLE.into(), v.into()));
        }
        wait_of(&process_env::EnvSnapshot::from_parts(
            os::Flavor::Unix,
            Ok(std::path::PathBuf::from("/")),
            std::path::PathBuf::from("/tmp"),
            vars,
        ))
    };
    assert_eq!(with(true, None), Ok(Duration::from_secs(900)));
    assert_eq!(with(true, Some("7")), Ok(Duration::from_secs(7)));
    assert_eq!(
        with(false, None),
        Ok(daemon_api_client::backoff::DEFAULT_WAIT)
    );
}

/// A connect-only client's reach, finding no daemon, waits its configured
/// total (here one second) for a restart before it declines with the coded
/// `child-daemon-unreachable`; it spawns nothing in that time.
#[tokio::test]
async fn a_childs_reach_waits_its_total_for_a_restart_then_declines() {
    use daemon_ports::{Daemons, Unreached};
    let mut child = crate::fixtures::World::new("reach-child-waits");
    child.set(run_ports::SESSION_VARIABLE, "projects/p/sessions/s");
    child.set(WAIT_VARIABLE, "1");
    let wiring = child.wiring();
    let files = super::files_of(&wiring);
    let started = Instant::now();
    let Err(Unreached::Declined(refusal)) = super::Reach::new(&wiring, "v7").reach().await else {
        panic!("a child that finds no daemon declines");
    };
    assert_eq!(refusal.code(), "ctxloom-compose-child-daemon-unreachable");
    assert!(
        started.elapsed() >= Duration::from_secs(1),
        "it waited its total"
    );
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(!crate::fixtures::exists(files.discovery_path()));
    assert!(!crate::fixtures::exists(instance_lock(&wiring)));
}

// A spawn that exited for another reason has no daemon coming: it died.
#[test]
fn a_spawn_that_died_otherwise_ends_the_wait_at_once() {
    let waited = wait_for_daemon(
        (patience(30_000, 1, 4, None), false),
        || Health::Down,
        || exit(101),
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::Died(died("exit status: 101".to_string())));
}

// A spawn that lost the lock to a daemon that then serves is served: the
// exit is the lost lock, which is waited out.
#[test]
fn a_spawn_that_lost_the_lock_is_served_by_the_holder() {
    let mut looks = 0;
    let waited = wait_for_daemon(
        (patience(30_000, 1, 4, None), false),
        || {
            looks += 1;
            if looks < 4 {
                Health::Down
            } else {
                Health::Ready
            }
        },
        || exit(48),
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::Serving);
}

// A spawn still running that never serves runs out the deadline, naming that
// no daemon ever answered.
#[test]
fn a_spawn_still_running_that_never_serves_times_out_not_started() {
    let waited = wait_for_daemon(
        (patience(100, 1, 4, None), false),
        || Health::Down,
        || None,
        || Holder::Stays,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::TimedOut(Phase::NotStarted));
}

// A client that spawned nothing (it met a daemon warming or stalled) waits on
// that daemon as on a lock holder: when it leaves and nothing serves, the
// replacement is this client's to start, exactly as for a spawn that lost the
// lock. Without that the client waits out the whole deadline on a daemon that
// is gone.
#[test]
fn a_client_that_spawned_nothing_starts_the_daemon_when_the_one_it_met_leaves() {
    let mut looks = 0;
    let mut restarted = 0;
    let waited = wait_for_daemon(
        (patience(30_000, 1, 4, None), true),
        || {
            looks += 1;
            match looks {
                1 => Health::Warming,
                2 | 3 => Health::Down,
                _ => Health::Ready,
            }
        },
        || None,
        || {
            restarted += 1;
            Holder::Replaced
        },
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::Serving);
    assert_eq!(
        restarted, 1,
        "it started the replacement once the holder was gone"
    );
}

// A phase says its own name, the argument its messages choose their words by.
#[test]
fn a_phase_is_named_by_its_key() {
    assert_eq!(Phase::NotStarted.key(), "not-started");
    assert_eq!(Phase::Warming.key(), "warming");
    assert_eq!(Phase::Stalled.key(), "stalled");
    assert_eq!(Phase::of(Health::Down), Phase::NotStarted);
    assert_eq!(Phase::of(Health::Warming), Phase::Warming);
    assert_eq!(Phase::of(Health::Stalled), Phase::Stalled);
}

/// A discovery naming `endpoint`, the rest as a daemon's.
fn advertising(endpoint: &str) -> run_ports::Discovery {
    run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 7,
        endpoint: endpoint.to_string(),
        cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: run_ports::Token::from_bytes([7; 32]),
        home: "/home/u".to_string(),
    }
}

// A stale discovery file (a killed daemon's, left for the next one to
// publish over) names a port nothing listens on, which a daemon that is
// starting, or merely hung, is told apart from: only a daemon whose
// endpoint still accepts connections can be one that holds the lock and does
// not answer.
#[test]
fn an_advertised_endpoint_listens_only_while_something_accepts_on_it() {
    use super::listens;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let endpoint = format!("https://127.0.0.1:{port}");
    assert!(listens(&advertising(&endpoint)), "it accepts");
    drop(listener);
    assert!(
        !listens(&advertising(&endpoint)),
        "nothing accepts any more"
    );
    assert!(!listens(&advertising("not an endpoint")), "no address");
}

fn found() -> run_ports::Discovery {
    advertising("https://127.0.0.1:1")
}

// A daemon on a loaded machine can miss the first health check's second
// (a TLS handshake in a debug build under load), and `daemon stop` and
// `shutdown`, which never start one, then found "nothing to stop" and left
// it running with its store open. A daemon that is advertised and still
// accepts connections is asked again, longer, before it is called absent.
#[test]
fn a_listening_daemon_that_misses_the_first_check_is_asked_again_before_it_is_absent() {
    use super::{live_patiently, HEALTH_WAIT, PATIENT_TRIES};
    let mut asked = Vec::new();
    let late = live_patiently(
        &found(),
        |_, within| {
            asked.push(within);
            asked.len() == 3
        },
        |_| true,
    );
    assert!(late, "it answered the third time");
    assert_eq!(asked[0], HEALTH_WAIT, "the first check is the usual one");
    assert!(asked[1] > HEALTH_WAIT, "the later ones wait longer");

    let mut asked = 0;
    assert!(!live_patiently(
        &found(),
        |_, _| {
            asked += 1;
            false
        },
        |_| true
    ));
    assert_eq!(asked, 1 + PATIENT_TRIES, "a bounded number of asks");
}

// Nothing listening (a killed daemon's stale file) is absent at the first
// check: no wait on a port nobody holds.
#[test]
fn a_daemon_nothing_listens_for_is_absent_at_the_first_check() {
    use super::live_patiently;
    let mut asked = 0;
    assert!(!live_patiently(
        &found(),
        |_, _| {
            asked += 1;
            false
        },
        |_| false
    ));
    assert_eq!(asked, 1);
    assert!(
        live_patiently(&found(), |_, _| true, |_| false),
        "one that answers is live"
    );
}

// The temporary directory of a call is the CALLER's, read as the platform's
// standard library reads it; a call with no environment is the daemon's.
#[test]
fn a_calls_temporary_directory_is_the_callers_not_the_daemons() {
    use super::caller_temp;
    let own = Path::new("/daemon/tmp");
    let unix = |pairs: &[(&str, &str)]| caller_temp(os::Flavor::Unix, &vars(pairs), own);
    assert_eq!(unix(&[]), Path::new("/daemon/tmp"), "no environment");
    assert_eq!(unix(&[("TMPDIR", "/c/tmp")]), Path::new("/c/tmp"));
    assert_eq!(unix(&[("HOME", "/h")]), Path::new("/tmp"), "none named");
    assert_eq!(unix(&[("TMPDIR", "")]), Path::new("/tmp"), "empty is none");
    assert_eq!(
        unix(&[("TMPDIRX", "/no"), ("TMPDIR", "/c/tmp")]),
        Path::new("/c/tmp")
    );
    let windows = |pairs: &[(&str, &str)]| caller_temp(os::Flavor::Windows, &vars(pairs), own);
    assert_eq!(windows(&[("Tmp", "C:\\t")]), Path::new("C:\\t"));
    assert_eq!(
        windows(&[("TEMP", "C:\\e"), ("USERPROFILE", "C:\\u")]),
        Path::new("C:\\e")
    );
    assert_eq!(windows(&[("USERPROFILE", "C:\\u")]), Path::new("C:\\u"));
    assert_eq!(windows(&[("WINDIR", "C:\\w")]), Path::new("C:\\w"));
    assert_eq!(windows(&[("PATH", "x")]), Path::new("/daemon/tmp"));
}

// Under test-support the lease, the stamp and the instance directory are a
// test's variables, and each is the default when it is unset or no use.
#[cfg(feature = "test-support")]
#[test]
fn the_test_support_variables_override_the_lease_the_stamp_and_the_instance_dir() {
    use super::{instance_override, lease_seconds, own_stamp};
    assert_eq!(lease_seconds(&snapshot(&[])), run_ports::LEASE_SECONDS);
    assert_eq!(
        lease_seconds(&snapshot(&[(run_ports::TEST_LEASE_VARIABLE, "3")])),
        3
    );
    assert_eq!(
        lease_seconds(&snapshot(&[(run_ports::TEST_LEASE_VARIABLE, "")])),
        run_ports::LEASE_SECONDS
    );
    assert_eq!(own_stamp(&snapshot(&[]), "v1"), "v1");
    assert_eq!(
        own_stamp(&snapshot(&[("CTXLOOM_TEST_STAMP", "")]), "v1"),
        "v1"
    );
    assert_eq!(
        own_stamp(&snapshot(&[("CTXLOOM_TEST_STAMP", "v9")]), "v1"),
        "v9"
    );
    assert_eq!(instance_override(&snapshot(&[])), None);
    assert_eq!(
        instance_override(&snapshot(&[(super::files::INSTANCE_DIR_VARIABLE, "/lk")])),
        Some(std::path::PathBuf::from("/lk"))
    );
}

// Every request carries the caller's working directory, its whole
// environment and its client.
#[test]
fn a_caller_carries_the_working_directory_the_environment_and_the_client() {
    let caller = super::caller_of(
        &snapshot(&[("A", "1")]),
        daemon_proto::v1::client::Kind::Cli,
        "v1",
    );
    assert_eq!(caller.cwd, "/");
    assert!(caller.env.is_some_and(|env| !env.vars.is_empty()));
    let client = caller.client.expect("a client");
    assert_eq!(client.kind, daemon_proto::v1::client::Kind::Cli as i32);
    assert!(!client.version.is_empty());
}

// A daemon found is this home's or a refusal naming both homes; one not
// alive is none.
#[test]
fn a_found_daemon_is_served_only_when_it_is_this_homes() {
    let world = crate::fixtures::World::new("serving-by");
    let wiring = world.wiring();
    let files = super::files_of(&wiring);
    let home = wiring.home().display().to_string();
    assert!(super::serving_by(&wiring, &files, |_| true)
        .unwrap()
        .is_none());
    super::publish_for_test(&wiring, &dead_discovery(&home));
    assert!(super::serving_by(&wiring, &files, |_| false)
        .unwrap()
        .is_none());
    let found = super::serving_by(&wiring, &files, |_| true).unwrap();
    assert_eq!(found.unwrap().home, home);
    super::publish_for_test(&wiring, &dead_discovery("/another/home"));
    assert!(matches!(
        super::serving_by(&wiring, &files, |_| true),
        Err(crate::LibError::DaemonOtherHome { daemon_home, .. }) if daemon_home == "/another/home"
    ));
}

// A discovery file of a newer format is a newer daemon's: this client says
// so, refused as another home's is, and starts none beside it. An unstamped
// one is no daemon this build can know, and reads as none.
#[test]
fn a_discovery_file_newer_than_this_client_reads_is_refused_and_starts_no_daemon() {
    use prost::Message;
    let world = crate::fixtures::World::new("discovery-newer");
    let wiring = world.wiring();
    let files = super::files_of(&wiring);
    let home = wiring.home().display().to_string();
    let found = dead_discovery(&home);
    let fs = wiring.fs();
    let perms = || file_system::Perms::Exact(os::Mode::from_bits(0o600));
    // The file a daemon of another format wrote: the older daemon's message.
    let mut wire = daemon_proto::v1::Discovery {
        format: 1,
        pid: found.pid,
        endpoint: found.endpoint.clone(),
        certificate: found.cert.der().to_vec(),
        bearer: found.bearer.to_text().to_string(),
        started_at: None,
        stamp: found.stamp.clone(),
        home: found.home.clone(),
    };
    super::publish_for_test(&wiring, &found);
    wire.format = 2;
    fs.write_atomic(&files.discovery_path(), &wire.encode_to_vec(), perms())
        .unwrap();
    assert!(matches!(
        super::serving_by(&wiring, &files, |_| true),
        Err(LibError::DaemonNewer {
            found: 2,
            current: 1
        })
    ));
    assert!(super::ensure_within(&wiring, wiring.env(), Duration::ZERO).is_none());
    wire.format = 0;
    fs.write_atomic(&files.discovery_path(), &wire.encode_to_vec(), perms())
        .unwrap();
    assert!(super::serving_by(&wiring, &files, |_| true)
        .unwrap()
        .is_none());
}

// A reach says its stamp, flushes unless it observes, never stops a daemon
// once it is a session's, and names the log under `~` when below the home.
#[test]
fn a_reach_keeps_its_stamp_and_its_modes() {
    let world = crate::fixtures::World::new("reach");
    let wiring = world.wiring();
    let reach = super::Reach::new(&wiring, "v7");
    assert_eq!(reach.stamp(), "v7");
    assert!(reach.flushes && reach.hears && !reach.never_stops);
    let observing = super::Reach::new(&wiring, "v7").observing();
    assert!(!observing.flushes && observing.hears);
    let showing = super::Reach::new(&wiring, "v7").showing_warnings();
    assert!(!showing.hears && showing.flushes);
    assert!(
        super::Reach::new(&wiring, "v7")
            .never_stopping()
            .never_stops
    );
}

// A child's client (CTXLOOM_SESSION set) works with the ctxloom home
// read-only (owner, 2026-12-03): taking a hold's flush lock and cutting its
// delivered prefix write there, so a child's reach delivers no hold on its
// way in. Any other command's still does.
#[test]
fn a_childs_reach_delivers_no_hold_on_its_way_in_and_a_commands_does() {
    let mut child = crate::fixtures::World::new("reach-child-flush");
    child.set(run_ports::SESSION_VARIABLE, "projects/p/sessions/s");
    let wiring = child.wiring();
    assert!(!super::Reach::new(&wiring, "v7").flushes_on_the_way_in());
    let command = crate::fixtures::World::new("reach-command-flush");
    let wiring = command.wiring();
    assert!(super::Reach::new(&wiring, "v7").flushes_on_the_way_in());
    assert!(!super::Reach::new(&wiring, "v7")
        .observing()
        .flushes_on_the_way_in());
}

// Owner, 2026-12-09: a client run inside a session (CTXLOOM_SESSION set) is
// connect-only. With no daemon serving, its reach is the coded decline, and
// it creates no lock, discovery file or log: it spawned nothing.
/// The child's wait for a restart is set short here (one second, against its
/// fifteen-minute default) so the decline is reached; what it waits for is
/// the next test's.
#[tokio::test]
async fn a_childs_reach_with_no_daemon_is_a_coded_decline_that_spawns_nothing() {
    use daemon_ports::{Daemons, Unreached};
    let mut child = crate::fixtures::World::new("reach-child-connect-only");
    child.set(run_ports::SESSION_VARIABLE, "projects/p/sessions/s");
    child.set(WAIT_VARIABLE, "1");
    let wiring = child.wiring();
    let files = super::files_of(&wiring);
    let Err(Unreached::Declined(refusal)) = super::Reach::new(&wiring, "v7").reach().await else {
        panic!("a child that finds no daemon declines");
    };
    assert_eq!(refusal.code(), "ctxloom-compose-child-daemon-unreachable");
    assert!(!crate::fixtures::exists(files.discovery_path()));
    assert!(!crate::fixtures::exists(files.log_path()));
    assert!(!crate::fixtures::exists(instance_lock(&wiring)));
}

// The owner's terminal (no CTXLOOM_SESSION) keeps spawning: its reach is not
// the child's decline.
#[tokio::test]
async fn a_commands_reach_with_no_daemon_is_not_the_childs_decline() {
    use daemon_ports::{Daemons, Unreached};
    let world = crate::fixtures::World::new("reach-command-spawns");
    let wiring = world.wiring();
    let reached = super::Reach::new(&wiring, "v7").reach().await;
    if let Err(Unreached::Declined(refusal)) = reached {
        assert_ne!(refusal.code(), "ctxloom-compose-child-daemon-unreachable");
    }
}

#[test]
fn the_log_is_said_under_the_home_when_it_is_below_it() {
    let world = crate::fixtures::World::new("reach-log");
    let wiring = world.wiring();
    let files = super::files_of(&wiring);
    let said = super::Reach::new(&wiring, "v7").log(&files);
    assert!(
        said.starts_with('~') && said.ends_with("daemon.log"),
        "{said}"
    );
}

// A call's environment is the caller's, but for the project root: where the
// call names a root it replaces the caller's own, however the platform spells
// the name; where it names none the caller's stays.
#[test]
fn a_calls_root_replaces_the_callers_and_none_leaves_it() {
    let temp = Path::new("/t");
    let said = |flavor, root: Option<&str>, pairs: &[(&str, &str)]| {
        let env = super::caller_env(flavor, temp, ("/w", root), pairs.iter().copied());
        env.vars()
            .filter(|(name, _)| name.to_string_lossy().eq_ignore_ascii_case("CTXLOOM_ROOT"))
            .map(|(_, value)| value.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        said(os::Flavor::Unix, None, &[("CTXLOOM_ROOT", "/own")]),
        ["/own"]
    );
    assert_eq!(
        said(os::Flavor::Unix, Some("/r"), &[("CTXLOOM_ROOT", "/own")]),
        ["/r"]
    );
    assert_eq!(
        said(os::Flavor::Windows, Some("/r"), &[("ctxloom_root", "/own")]),
        ["/r"]
    );
    assert_eq!(said(os::Flavor::Unix, Some("/r"), &[("A", "1")]), ["/r"]);
}

// The note on stderr follows --format: text under text, and under json one
// document of the diagnostics path, carrying its stable code, its args and
// the catalog's words.
#[test]
fn the_waiting_note_is_text_under_text() {
    let mut out = Vec::new();
    super::write_waiting(Phase::Warming, presentation::Format::Text, &mut out);
    let said = String::from_utf8(out).unwrap();
    assert!(
        said.contains("waiting for the ctxloom daemon to warm up"),
        "{said}"
    );
    assert!(
        serde_json::from_str::<serde_json::Value>(&said).is_err(),
        "{said}"
    );
}

// Under a structured format the note is not words on the error stream: it is
// kept for the document the command prints as it ends, with the notes the
// daemon's answers carried.
#[test]
fn the_waiting_note_is_a_note_of_the_document_under_json() {
    let mut out = Vec::new();
    super::write_waiting(Phase::Warming, presentation::Format::Json, &mut out);
    assert!(out.is_empty(), "nothing on the error stream");
    let heard = super::heard::take_heard();
    assert_eq!(heard.len(), 1);
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&heard[0]),
        "ctxloom-compose-daemon-waiting"
    );
    let args = coded_diagnostic::Diagnostic::args(&heard[0]);
    assert_eq!(args.len(), 1);
    assert_eq!(args[0].0, "phase");
}

#[test]
fn the_format_a_note_follows_is_the_one_the_command_set() {
    super::note_in(presentation::Format::Json);
    assert_eq!(super::noting_in(), presentation::Format::Json);
    super::note_in(presentation::Format::Text);
    assert_eq!(super::noting_in(), presentation::Format::Text);
}

// ---------------------------------------------------------------- real-home guard
//
// A test that reaches the developer's real ~/.ctxloom writes into their store
// and talks to their daemon (2026-11-12: 11 fixture sessions seeded into the
// real store). A test build whose harness declared itself refuses such a home.

fn real_ctxloom_home() -> std::path::PathBuf {
    os::host()
        .user_home()
        .expect("the account has a home")
        .join(".ctxloom")
}

fn harnessed(pairs: &[(&str, &str)]) -> process_env::EnvSnapshot {
    let mut all = vec![(super::HARNESS_VARIABLE, "1")];
    all.extend_from_slice(pairs);
    process_env::EnvSnapshot::of(all)
}

#[test]
fn test_the_real_ctxloom_home_is_refused_under_a_declared_harness() {
    let real = real_ctxloom_home();
    assert_eq!(
        super::refuse_real_home(&harnessed(&[]), &real),
        Err(LibError::RealHomeInTest {
            home: real.display().to_string()
        })
    );
}

#[test]
fn test_a_home_under_the_real_ctxloom_home_is_refused_under_a_declared_harness() {
    let under = real_ctxloom_home().join("projects").join("x");
    assert!(matches!(
        super::refuse_real_home(&harnessed(&[]), &under),
        Err(LibError::RealHomeInTest { .. })
    ));
}

#[test]
fn test_a_temporary_home_is_allowed_under_a_declared_harness() {
    assert_eq!(
        super::refuse_real_home(&harnessed(&[]), Path::new("/tmp/x/.ctxloom")),
        Ok(())
    );
    // A sibling that merely shares the prefix is not under it.
    let sibling = format!("{}-other", real_ctxloom_home().display());
    assert_eq!(
        super::refuse_real_home(&harnessed(&[]), Path::new(&sibling)),
        Ok(())
    );
}

#[test]
fn test_the_real_home_is_allowed_when_no_harness_declared_itself() {
    let none = process_env::EnvSnapshot::of([("HOME", "/tmp")]);
    assert_eq!(super::refuse_real_home(&none, &real_ctxloom_home()), Ok(()));
}

// The account's lock and discovery file live under `account_data_dir`: with
// the process's HOME (or the test's account-home variable) the real account's,
// a test would put the account's single-instance lock in the developer's own
// `~/.ctxloom`. The account's home is then none, as the real home is refused
// for a wiring.
#[test]
fn test_the_account_home_is_none_where_it_would_be_the_real_one_under_a_declared_harness() {
    let real_account = real_ctxloom_home()
        .parent()
        .expect("the real ctxloom home has a parent")
        .to_path_buf();
    let real = real_account.to_str().unwrap();
    for pairs in [
        vec![("HOME", real)],
        vec![(super::ACCOUNT_HOME_VARIABLE, real), ("HOME", "/tmp")],
    ] {
        let env = harnessed(&pairs);
        assert_eq!(super::account_home(&env), None, "{pairs:?}");
        assert_eq!(super::account_data_dir(&env), None, "{pairs:?}");
    }
    let temp = harnessed(&[("HOME", "/tmp/a-test-home")]);
    assert_eq!(
        super::account_data_dir(&temp),
        Some(std::path::PathBuf::from("/tmp/a-test-home/.ctxloom")),
        "a test's temporary home is still the account's"
    );
}

#[test]
fn test_opening_a_wiring_over_the_real_home_is_refused_under_a_declared_harness() {
    let real = real_ctxloom_home();
    let env = harnessed(&[
        ("CTXLOOM_DATA_DIR", real.to_str().unwrap()),
        ("HOME", "/tmp"),
    ]);
    let opened = crate::Wiring::new(std::sync::Arc::new(env));
    assert_eq!(
        opened.err(),
        Some(LibError::RealHomeInTest {
            home: real.display().to_string()
        })
    );
}

// A survivor of an install (an older `mcp serve`, a frontend renewing its
// lease) spawns the daemon from `current_exe()`, which Linux names
// "<path> (deleted)" once the installer renamed the new binary over it. It
// must spawn what stands at <path>: the new binary.
#[test]
fn test_a_replaced_executable_is_spawned_at_its_path() {
    let named = std::path::PathBuf::from("/home/u/.local/lib/ctxloom/ctxloom (deleted)");
    assert_eq!(
        replaced_at_its_path(named),
        std::path::PathBuf::from("/home/u/.local/lib/ctxloom/ctxloom")
    );
}

#[test]
fn test_an_executable_that_was_not_replaced_is_spawned_as_it_is() {
    let kept = std::path::PathBuf::from("/home/u/.local/lib/ctxloom/ctxloom");
    assert_eq!(replaced_at_its_path(kept.clone()), kept);
}

/// A warming daemon that says it is draining is one a call is made to, for
/// the call is what is refused (the draining refusal): a client does not wait
/// for it as it waits for a start-up. Forced: the daemon's answer is the
/// closure's.
#[test]
fn a_warming_daemon_that_says_it_drains_is_called_not_waited_for() {
    assert_eq!(super::callable(Health::Warming, || true), Health::Ready);
}

/// A warming daemon that does not say it drains is warming: waited for.
#[test]
fn a_warming_daemon_that_does_not_say_it_drains_is_waited_for() {
    assert_eq!(super::callable(Health::Warming, || false), Health::Warming);
}

/// Only a warming daemon is asked whether it drains: a ready, a stalled and
/// an absent one are what their health says, with no call made.
#[test]
fn only_a_warming_daemon_is_asked_whether_it_drains() {
    for health in [Health::Ready, Health::Stalled, Health::Down] {
        let said = super::callable(health, || panic!("asked a {health:?} daemon"));
        assert_eq!(said, health);
    }
}

/// A daemon says it drains by its phase, and by nothing else: a starting,
/// serving or stopping one, or one that told no phase, does not.
#[test]
fn a_daemon_says_it_drains_by_its_phase_alone() {
    use daemon_proto::v1::daemon::Phase;
    let in_phase = |phase: Phase| daemon_proto::v1::Daemon {
        phase: phase as i32,
        ..daemon_proto::v1::Daemon::default()
    };
    assert!(super::in_draining_phase(&in_phase(Phase::Draining)));
    for phase in [
        Phase::Unspecified,
        Phase::Starting,
        Phase::Serving,
        Phase::Stopping,
    ] {
        assert!(!super::in_draining_phase(&in_phase(phase)), "{phase:?}");
    }
}

// A client waiting on a daemon that is gone, its supervisor having given up
// and left its record, stops waiting at once: no replacement is started and
// the deadline is not run out.
#[test]
fn a_holder_that_gave_up_ends_the_wait_without_a_replacement() {
    let started = Instant::now();
    let waited = wait_for_daemon(
        (patience(30_000, 1, 4, None), true),
        || Health::Down,
        || None,
        || Holder::GaveUp,
        died,
        std::thread::sleep,
        |_| {},
    );
    assert_eq!(waited, Waited::GaveUp);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "it did not wait"
    );
}

fn recorded(world: &crate::fixtures::World, stamp: &str) -> super::DaemonFiles {
    let files = super::files_of(&world.wiring());
    files
        .record_give_up(&super::giveup::GiveUp {
            stamp: stamp.to_string(),
            at_unix_seconds: 1_796_638_500,
            why: "5 crashes in a row".to_string(),
        })
        .unwrap();
    files
}

// A record of this build refuses, naming why and when; one of another build
// is stale, removed, and refuses nothing; none refuses nothing.
#[test]
fn a_give_up_of_this_build_refuses_and_one_of_another_is_removed() {
    let world = crate::fixtures::World::new("give-up-refusal");
    let files = recorded(&world, "v-own");
    assert_eq!(
        give_up_refusal(&files, "v-own"),
        Some(LibError::DaemonGaveUp {
            why: "5 crashes in a row".to_string(),
            at: "2026-12-07T10:15:00Z".to_string(),
        })
    );
    assert!(files.give_up().is_some(), "a refusal leaves the record");
    assert_eq!(give_up_refusal(&files, "v-new"), None);
    assert_eq!(files.give_up(), None, "the stale record was removed");
    assert_eq!(give_up_refusal(&files, "v-new"), None, "none refuses none");
}

// The autostart is refused while this build's give-up stands, whoever the
// client: a command's reach and a hook's both come through `ensure`. (A unit
// test's harness names no executable to spawn, so an autostart that was NOT
// refused would answer none.)
#[test]
fn an_autostart_is_refused_while_this_builds_give_up_stands() {
    let world = crate::fixtures::World::new("give-up-ensure");
    let wiring = world.wiring();
    super::declare_build("v-own");
    let files = recorded(&world, "v-own");
    let refused = super::ensure(&wiring, wiring.env());
    assert!(
        matches!(&refused, Some(NotServing::GaveUp(LibError::DaemonGaveUp { why, .. })) if why == "5 crashes in a row"),
        "{refused:?}"
    );
    assert_eq!(
        super::ensure_within(&wiring, wiring.env(), Duration::from_millis(50)),
        refused,
        "a hook's autostart is refused as a command's"
    );
    assert!(files.give_up().is_some());
}

// A give-up of another build does not refuse: it is removed and the start
// goes on (here to the harness, which names nothing to spawn).
#[test]
fn an_autostart_removes_a_give_up_of_another_build_and_goes_on() {
    let world = crate::fixtures::World::new("give-up-stale");
    let wiring = world.wiring();
    super::declare_build("v-own");
    let files = recorded(&world, "v-older");
    assert_eq!(super::ensure(&wiring, wiring.env()), None);
    assert_eq!(files.give_up(), None, "the stale record is gone");
}

// A hook that finds no daemon and a refused autostart is where it is with no
// daemon serving: it is handed none, and says nothing.
#[test]
fn a_hook_with_a_refused_autostart_finds_no_daemon() {
    let world = crate::fixtures::World::new("give-up-hook");
    super::declare_build("v-own");
    recorded(&world, "v-own");
    assert_eq!(
        super::hook_daemon(&world.env(), Duration::from_millis(50)),
        None
    );
}

// Owner, 2026-12-05: a hook never starts a daemon. A hook run inside a
// session (CTXLOOM_SESSION set) that finds none is handed none (its callers
// then hold their facts) and makes no start attempt. The attempt shows as a
// side effect: a start removes the give-up record of another build (see
// `an_autostart_removes_a_give_up_of_another_build_and_goes_on`), so the
// child's hook leaves it standing, and creates no discovery file, log or lock.
#[test]
fn a_hook_of_a_session_with_no_daemon_finds_none_and_spawns_nothing() {
    let mut child = crate::fixtures::World::new("hook-child-connect-only");
    child.set(run_ports::SESSION_VARIABLE, "projects/p/sessions/s");
    child.set(WAIT_VARIABLE, "600");
    super::declare_build("v-own");
    let files = recorded(&child, "v-older");
    let wiring = child.wiring();
    let started = Instant::now();
    assert_eq!(
        super::hook_daemon(&child.env(), Duration::from_millis(50)),
        None
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "a hook never waits the child's quarter hour"
    );
    assert!(files.give_up().is_some(), "no start was attempted");
    assert!(!crate::fixtures::exists(files.discovery_path()));
    assert!(!crate::fixtures::exists(files.log_path()));
    assert!(!crate::fixtures::exists(instance_lock(&wiring)));
}

// What a client finds of the lock holder it waited on: the lock still held is
// no change; free, with the holder's give-up standing, no daemon is started;
// free and no give-up, the next is started, while the client holds the lock.
#[test]
fn a_holder_that_left_is_replaced_unless_it_gave_up() {
    let world = crate::fixtures::World::new("holder-left");
    let files = super::files_of(&world.wiring());
    let refused = || {
        Some(LibError::DaemonGaveUp {
            why: "w".to_string(),
            at: "t".to_string(),
        })
    };
    let started = std::cell::Cell::new(0);
    let start = |ok: bool| {
        let (files, started) = (&files, &started);
        move || {
            started.set(started.get() + 1);
            assert!(
                files.hold_instance(Duration::ZERO).is_none(),
                "the lock is held while the next is started"
            );
            ok
        }
    };
    let held = files
        .hold_instance(Duration::ZERO)
        .expect("another holds it");
    assert_eq!(holder_left(&files, || None, start(true)), Holder::Stays);
    assert_eq!(started.get(), 0, "no start while the lock is held");
    drop(held);
    let supervising = files
        .take_supervision(Duration::ZERO)
        .expect("a supervisor in its server's backoff");
    assert_eq!(holder_left(&files, || None, start(true)), Holder::Stays);
    assert_eq!(started.get(), 0, "no start while a supervisor runs");
    drop(supervising);
    assert_eq!(holder_left(&files, refused, start(true)), Holder::GaveUp);
    assert_eq!(started.get(), 0, "no start after a give-up");
    assert_eq!(holder_left(&files, || None, start(true)), Holder::Replaced);
    assert_eq!(holder_left(&files, || None, start(false)), Holder::Stays);
    assert_eq!(started.get(), 2);
}
