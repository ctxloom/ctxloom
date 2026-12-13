//! The steps of `cli/session_child_delivery.feature`: a message sent to a
//! child reaches its engine once, over claude-code and opencode alike.
//!
//! The two engines are the daemon spec's stand-ins: the stub `claude`
//! (`fake-claude/`, one line in `turns` a prompt, one in `child-args` a
//! start) and the stub `opencode acp` (`fake-opencode/`, one line in
//! `prompts` a prompt, one in `starts` a start). A step names the engine
//! once, in its Given; the assertions count lines and know no engine.

use std::time::Duration;

use cucumber::{given, then};

use super::daemon_spec::{self, run_events, until, DAEMON_WAIT};
use super::World;
use crate::tests::files;

/// The owner every delivery child is launched for: the harness's own.
const OWNER: &str = "amber-quiet-heron";

/// The agent the project says is on opencode.
const OPENCODE_AGENT: &str = "fixer";

/// The harness hosts its claude child under this name alone.
const CLAUDE_CHILD: &str = "brisk-copper-moth";

/// How long a count is held after it reached the number a step wants: a
/// message told twice is told a moment after it was told once, never before
/// the stand-in has written its first line.
const SETTLE: Duration = Duration::from_secs(3);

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

#[given("the child's engine holds the turn of its next prompt open")]
fn engine_holds_next_turn(w: &mut World) {
    let dir = match daemon_spec::opencode_logs(w) {
        Some((prompts, ..)) => prompts.parent().expect("beside its program").to_path_buf(),
        None => daemon_spec::stub_dir(w),
    };
    files::put(dir.join("hold"), "once");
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

/// `text` reached the engine, and then reached it no more.
fn received_exactly_once(w: &World, text: &str) {
    until(w, &format!("a prompt holding {text:?}"), DAEMON_WAIT, |w| {
        (receipts(w, text) >= 1).then_some(())
    });
    std::thread::sleep(SETTLE);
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

#[then(expr = "the child's engine is started again, and it received {string} exactly once")]
fn engine_restarted_received_once(w: &mut World, text: String) {
    until(w, "the child's engine started again", DAEMON_WAIT, |w| {
        (starts(w) >= 2).then_some(())
    });
    received_exactly_once(w, &text);
}

#[then(expr = "the child has not received {string}")]
fn child_has_not_received(w: &mut World, text: String) {
    std::thread::sleep(SETTLE);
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
        &format!("{count} {text}"),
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
    std::thread::sleep(SETTLE);
    assert_eq!(
        told(&log),
        count,
        "its refusals: {:?}; its prompts: {:?}; starts: {}",
        files::read(&log).unwrap_or_default(),
        prompts_of(w),
        starts(w)
    );
}
