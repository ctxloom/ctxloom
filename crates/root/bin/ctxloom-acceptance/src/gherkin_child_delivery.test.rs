//! The steps of `cli/session_child_delivery.feature`: a message sent to a
//! child reaches its engine once, over claude-code and opencode alike.
//!
//! The two engines are the daemon spec's stand-ins: the stub `claude`
//! (`fake-claude/`, one line in `turns` a prompt, one in `child-args` a
//! start) and the stub `opencode acp` (`fake-opencode/`, one line in
//! `prompts` a prompt, one in `starts` a start). A step names the engine
//! once, in its Given; the assertions count lines and know no engine.

use std::time::{Duration, Instant};

use cucumber::{given, then, when};

use super::daemon_spec::{self, run_events, until, DAEMON_WAIT};
use super::World;
use crate::tests::files;

/// The owner every delivery child is launched for: the harness's own.
const OWNER: &str = "amber-quiet-heron";

/// The agent the project says is on opencode.
const OPENCODE_AGENT: &str = "fixer";

/// The harness hosts its claude child under this name alone.
const CLAUDE_CHILD: &str = "brisk-copper-moth";

/// The harness hosts its opencode child under this name alone.
const OPENCODE_CHILD: &str = "quiet-silver-fern";

/// The child the scenario hosts, by its engine.
fn child_harp(w: &World) -> &'static str {
    if daemon_spec::opencode_logs(w).is_some() {
        OPENCODE_CHILD
    } else {
        CLAUDE_CHILD
    }
}

/// The types of the events of the child's run `run` (an incarnation), oldest
/// first; none while the run is not recorded.
fn run_event_types(w: &World, harp: &str, run: usize) -> Vec<String> {
    let ran = daemon_spec::run_now(
        w,
        &["test", "session-events", harp, "--run", &run.to_string()],
    );
    if ran.code != 0 {
        return Vec::new();
    }
    ran.json()["events"]
        .as_array()
        .map(|events| {
            events
                .iter()
                .filter_map(|e| e["type"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the child's newest run has nothing left that could tell a message
/// again (see [`owes_nothing`]). A message told twice is told by a turn queued
/// after its first, so a run in this state tells nothing more.
fn run_has_nothing_owed(w: &World) -> bool {
    let harp = child_harp(w);
    let mut run = 1;
    let mut newest = run_event_types(w, harp, run);
    loop {
        let next = run_event_types(w, harp, run + 1);
        if next.is_empty() {
            break;
        }
        run += 1;
        newest = next;
    }
    owes_nothing(&newest, run == 1 && turn_held(w))
}

/// Whether a run whose events are `types` owes nothing more: its runner is up, every turn queued
/// was fed to the engine, every turn queued was started by it and every turn it started has
/// ended, save a turn the scenario holds open. A turn fed and received by the engine whose start
/// the daemon has not yet recorded is still in flight: the run's loss then owes its message
/// again, as a retry of a lost turn.
fn owes_nothing(types: &[String], held: bool) -> bool {
    let count = |kind: &str| types.iter().filter(|t| *t == kind).count();
    let ended = count("TurnConcluded");
    count("RunnerStartedRecorded") >= 1
        && count("RunEnded") == 0
        && count("TurnFed") >= count("TurnQueued")
        && (held
            || (count("TurnStartedRecorded") >= count("TurnQueued")
                && ended >= count("TurnStartedRecorded")))
}

/// Wait until the child's newest run has nothing owed (see
/// [`run_has_nothing_owed`]).
fn until_nothing_owed(w: &World) {
    until(w, "the child's run to owe nothing more", DAEMON_WAIT, |w| {
        run_has_nothing_owed(w).then_some(())
    });
}

#[given(expr = "an open, idle child {string} on engine {string}")]
fn open_idle_child(w: &mut World, child: String, engine: String) {
    match engine.as_str() {
        "claude-code" => {
            assert_eq!(child, CLAUDE_CHILD, "the child the harness hosts on claude");
            daemon_spec::idle_child(w);
        }
        "opencode" => {
            // The owner is the daemon's to know before a child is launched
            // for it; a claude child's harness seeds it, this one's does not.
            daemon_spec::hosting_daemon(w);
            daemon_spec::seed_owner(w);
            daemon_spec::child_on_agent(w, &child, OWNER, OPENCODE_AGENT, None, "opencode");
        }
        other => panic!("no stand-in for the engine {other:?}"),
    }
}

/// Where the child's stand-in engine reads what a scenario tells it.
fn engine_dir(w: &World) -> std::path::PathBuf {
    match daemon_spec::opencode_logs(w) {
        Some((prompts, ..)) => prompts.parent().expect("beside its program").to_path_buf(),
        None => daemon_spec::stub_dir(w),
    }
}

/// Whether the scenario told the engine to hold its next turn open (the stub
/// consumes `hold`; `held` stays, saying the scenario did).
fn turn_held(w: &World) -> bool {
    files::exists(engine_dir(w).join("held"))
}

#[given("the child's engine holds the turn of its next prompt open")]
fn engine_holds_next_turn(w: &mut World) {
    let dir = engine_dir(w);
    files::put(dir.join("hold"), "once");
    files::put(dir.join("held"), "by the scenario");
}

/// The prompts the child's engine received, one line each, oldest first.
fn prompts(w: &World) -> Vec<String> {
    let log = match daemon_spec::opencode_logs(w) {
        Some((prompts, ..)) => prompts,
        None => daemon_spec::stub_dir(w).join("turns"),
    };
    files::read(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// The prompts the child's engine received.
fn prompts_of(w: &World) -> Vec<String> {
    prompts(w)
}

/// How many times the child's engine was started, whichever engine it is.
fn starts(w: &World) -> usize {
    let log = match daemon_spec::opencode_logs(w) {
        Some((_, starts, _)) => starts,
        None => daemon_spec::stub_dir(w).join("child-args"),
    };
    files::read(log).unwrap_or_default().lines().count()
}

/// How many of the prompts hold `text`.
fn receipts(w: &World, text: &str) -> usize {
    prompts(w).iter().filter(|line| line.contains(text)).count()
}

/// What a message not received is judged by: the session's events and its first run's (which
/// hand-off never came), the prompts received, and the daemon's log.
fn where_it_stands(w: &World) -> String {
    let harp = child_harp(w);
    let session: Vec<String> = daemon_spec::session_events(w, harp)
        .iter()
        .map(|e| e["type"].as_str().unwrap_or("?").to_string())
        .collect();
    format!(
        "the session's events: {session:?}; its first run's: {:?}; the prompts: {:?}; the daemon's log:\n{}",
        run_event_types(w, harp, 1),
        prompts(w),
        daemon_spec::daemon_log_text(w)
    )
}

/// `text` reached the engine, and then reached it no more.
fn received_exactly_once(w: &World, text: &str) {
    let deadline = Instant::now() + DAEMON_WAIT;
    while receipts(w, text) == 0 {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for a prompt holding {text:?}; {}",
            where_it_stands(w)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    until_nothing_owed(w);
    let seen = prompts(w);
    assert_eq!(
        receipts(w, text),
        1,
        "the engine received {text:?} other than once; its prompts: {seen:?}"
    );
}

#[then(expr = "the child received {string} exactly once")]
fn child_received_once(w: &mut World, text: String) {
    received_exactly_once(w, &text);
}

/// The child's run is listed among what the serving daemon hosts: its runner outlived the daemon
/// before it and the next adopted the run.
fn hosted_by_the_next_daemon(w: &World) {
    let child = child_harp(w);
    until(
        w,
        "the next daemon hosting the child's run",
        DAEMON_WAIT,
        |w| {
            let status = daemon_spec::run_now(w, &["daemon", "status", "--format", "json"]);
            (status.code == 0).then_some(())?;
            status.json()["daemons"][0]["runs"]
                .as_array()?
                .iter()
                .any(|run| run["harp"] == child)
                .then_some(())
        },
    );
}

/// Where the scenario notes how many times the child's engine was started.
fn starts_noted(w: &World) -> std::path::PathBuf {
    engine_dir(w).join("starts-noted")
}

#[when("the number of times the child's engine was started is noted")]
fn starts_are_noted(w: &mut World) {
    files::put(starts_noted(w), starts(w).to_string());
}

/// The child's engine was started no more often than the scenario noted.
fn not_started_again(w: &World) {
    let noted: usize = files::read(starts_noted(w))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .expect("the scenario noted the starts before the kill");
    assert_eq!(starts(w), noted, "the child's engine was started again");
}

#[then("the child's run is hosted by the next daemon, and its engine was not started again")]
fn hosted_and_not_started_again(w: &mut World) {
    hosted_by_the_next_daemon(w);
    not_started_again(w);
}

#[then(
    expr = "the child's run is hosted by the next daemon, its engine was not started again, and it received {string} exactly once"
)]
fn hosted_not_started_again_received_once(w: &mut World, text: String) {
    hosted_by_the_next_daemon(w);
    received_exactly_once(w, &text);
    not_started_again(w);
}

#[then(expr = "the child's engine is started again, and it received {string} exactly once")]
fn engine_restarted_received_once(w: &mut World, text: String) {
    until(w, "the child's engine started again", DAEMON_WAIT, |w| {
        (starts(w) >= 2).then_some(())
    });
    received_exactly_once(w, &text);
}

#[given("the daemon's rounds are held")]
fn rounds_held(w: &mut World) {
    daemon_spec::hold_rounds(w);
}

#[when("the daemon's rounds are let go")]
fn rounds_let_go(w: &mut World) {
    daemon_spec::release_rounds(w);
}

/// The runner the child's engine runs under: the process that started the engine, as the stand-in
/// recorded it at its last start.
fn runner_pid(w: &World) -> u32 {
    files::read(engine_dir(w).join("runner-pid"))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .expect("the stand-in engine recorded the runner that started it")
}

#[given("the child's runner is killed outright")]
#[when("the child's runner is killed outright")]
fn runner_killed(w: &mut World) {
    let pid = runner_pid(w);
    assert!(
        daemon_spec::kill_outright(pid),
        "the runner {pid} was killed"
    );
}

#[then(expr = "{string}'s stream records {string} sent, and its engine has not received it")]
fn recorded_sent_not_received(w: &mut World, harp: String, text: String) {
    until(w, &format!("{text:?} recorded sent"), DAEMON_WAIT, |w| {
        daemon_spec::session_events(w, &harp)
            .iter()
            .any(|e| e["type"] == "MessageSent" && e["text"] == text.as_str())
            .then_some(())
    });
    let seen = prompts(w);
    assert_eq!(receipts(w, &text), 0, "its prompts: {seen:?}");
}

#[then(
    expr = "the child's engine has been started {int} times, and it received {string} exactly once"
)]
fn engine_started_times_received_once(w: &mut World, times: usize, text: String) {
    until(w, "the child's engine started again", DAEMON_WAIT, |w| {
        (starts(w) >= times).then_some(())
    });
    received_exactly_once(w, &text);
}

#[then(expr = "the child has not received {string}")]
fn child_has_not_received(w: &mut World, text: String) {
    if turn_held(w) {
        // The message waits: the daemon lists it pending, and holds it from
        // the engine while its turn is in flight.
        until(w, &format!("{text:?} listed pending"), DAEMON_WAIT, |w| {
            daemon_spec::shown(w, child_harp(w))["pending"]
                .as_array()
                .is_some_and(|pending| pending.iter().any(|m| m["text"] == text.as_str()))
                .then_some(())
        });
    } else {
        // Nothing holds it: it was told and answered with an error, and the
        // run owes it no more.
        until_nothing_owed(w);
    }
    let seen = prompts(w);
    assert_eq!(receipts(w, &text), 0, "its prompts: {seen:?}");
}

/// A child, whatever its engine, runs under a runner process: its run issued a bootstrap credential, the one a
/// runner is started with, which the daemon issues for a child it hosts under a runner and never for one it
/// hosts itself.
#[then(expr = "the run of {string} issued its runner a bootstrap credential")]
fn run_issued_a_bootstrap(w: &mut World, child: String) {
    until(w, "the child's runner credential", DAEMON_WAIT, |w| {
        run_events(w, &child)
            .contains(&"RunCredentialIssued".to_string())
            .then_some(())
    });
}

/// How many times the child's engine was asked to load its session.
fn loads(w: &World) -> usize {
    let log = daemon_spec::opencode_logs(w).map(|(_, _, loads)| loads);
    log.map_or(0, |log| {
        files::read(log).unwrap_or_default().lines().count()
    })
}

#[then("the child's engine loaded its session again, and replayed what it had received")]
fn engine_loaded_and_replayed(w: &mut World) {
    until(w, "the engine's session loaded again", DAEMON_WAIT, |w| {
        (loads(w) >= 1).then_some(())
    });
}

/// The stand-in `opencode acp` answers its next `count` prompts holding `text` with an error and records none of
/// them as received.
#[given(expr = "the child's engine refuses its next {int} prompts holding {string}")]
fn engine_refuses_prompts(w: &mut World, count: u32, text: String) {
    let (prompts, ..) = daemon_spec::opencode_logs(w).expect("an opencode stand-in");
    files::put(
        prompts.parent().expect("beside its program").join("refuse"),
        format!("{count} {text}"),
    );
}

/// How many times the child's engine refused a prompt holding `text`.
#[then(expr = "the child's engine refused {string} {int} times")]
fn engine_refused_times(w: &mut World, text: String, count: usize) {
    let (prompts, ..) = daemon_spec::opencode_logs(w).expect("an opencode stand-in");
    let log = prompts
        .parent()
        .expect("beside its program")
        .join("refused");
    let told = |log: &std::path::Path| {
        files::read(log)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains(&text))
            .count()
    };
    let started = std::time::Instant::now();
    while told(&log) < count && started.elapsed() < DAEMON_WAIT {
        std::thread::sleep(Duration::from_millis(200));
    }
    until_nothing_owed(w);
    assert_eq!(
        told(&log),
        count,
        "its refusals: {:?}; its prompts: {:?}; starts: {}",
        files::read(&log).unwrap_or_default(),
        prompts_of(w),
        starts(w)
    );
}

#[cfg(test)]
mod owed_tests {
    use super::owes_nothing;

    fn events(kinds: &[&str]) -> Vec<String> {
        kinds.iter().map(|k| k.to_string()).collect()
    }

    /// The engine has the second prompt and the daemon has not yet recorded its turn started:
    /// the run still owes the turn's end, and the runner killed now loses the turn.
    #[test]
    fn a_turn_fed_and_not_yet_started_is_still_owed() {
        let types = events(&[
            "RunnerStartedRecorded",
            "TurnQueued",
            "TurnFed",
            "TurnStartedRecorded",
            "TurnConcluded",
            "TurnQueued",
            "TurnFed",
        ]);
        assert!(!owes_nothing(&types, false));
    }

    /// A run whose every turn queued was fed, started and ended owes nothing.
    #[test]
    fn every_turn_started_and_ended_owes_nothing() {
        let types = events(&[
            "RunnerStartedRecorded",
            "TurnQueued",
            "TurnFed",
            "TurnStartedRecorded",
            "TurnConcluded",
        ]);
        assert!(owes_nothing(&types, false));
    }
}
