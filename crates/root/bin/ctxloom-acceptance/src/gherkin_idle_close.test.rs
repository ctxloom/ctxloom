//! The steps of `cli/idle_close.feature`: the daemon closes a session quiet
//! past its period, on the hosted-child harness of the daemon's spec. The
//! periods are the configuration's environment overrides, read by the daemon
//! at each look; a scenario never sleeps: it waits, with a bound, for what the
//! daemon records.

use cucumber::{given, then, when};
use serde_json::Value;

use super::daemon_spec::{
    end_seeded_run, first_turn_told, idle_on_a_claude_terminal, run_now, sent_texts,
    session_events, shown, until, user_launches,
};
use super::World;

/// How long a scenario waits for a close: a period is seconds, and the daemon
/// looks twice within it.
const LOOKS: std::time::Duration = std::time::Duration::from_secs(60);

fn set_period(w: &mut World, key: &str, value: &str) {
    w.common.set_env(key, value.to_string());
}

#[given(
    expr = "the idle periods are {string} for a child, {string} for an orphan and {string} for a primary"
)]
fn idle_periods(w: &mut World, owned: String, orphan: String, primary: String) {
    set_period(w, "CTXLOOM_CONFIG__SESSION_IDLE_CLOSE", &owned);
    set_period(w, "CTXLOOM_CONFIG__SESSION_IDLE_CLOSE_ORPHAN", &orphan);
    set_period(w, "CTXLOOM_CONFIG__SESSION_IDLE_CLOSE_PRIMARY", &primary);
}

/// Set one period in the home's configuration. The daemon reads it at each
/// look, so a period is shortened only once the scenario's sessions stand and
/// are pinned: a session idle while the scenario is still being built would be
/// closed before it could be kept.
fn shorten(w: &mut World, key: &str, period: &str) {
    let ran = run_now(w, &["config", "set", key, period, "--home"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
}

#[given(expr = "the primary idle period is then shortened to {string}")]
fn primary_period_shortened(w: &mut World, period: String) {
    shorten(w, "session_idle_close_primary", &period);
}

#[given(expr = "the child idle period is then shortened to {string}")]
fn child_period_shortened(w: &mut World, period: String) {
    shorten(w, "session_idle_close", &period);
}

/// A child's period, from the daemon's start: long enough that the scenario
/// can build its sessions and pin one before any is due, short enough to wait
/// for. The daemon looks twice within it.
#[given(expr = "a child is closed after {string} idle")]
fn child_period(w: &mut World, period: String) {
    set_period(w, "CTXLOOM_CONFIG__SESSION_IDLE_CLOSE", &period);
}

#[given(expr = "the primary {string} is attached on a terminal")]
fn primary_attached(w: &mut World, harp: String) {
    idle_on_a_claude_terminal(w, harp);
}

#[given(expr = "its owner {string} has ended")]
fn owner_ended(w: &mut World, owner: String) {
    end_seeded_run(w, &owner);
}

#[given(expr = "another child {string} of {string} that is open and idle")]
fn another_child(w: &mut World, child: String, owner: String) {
    user_launches(w, &owner, &child, None);
    first_turn_told(w, &owner, &child);
}

#[given(expr = "the session {string} is kept")]
fn kept(w: &mut World, harp: String) {
    let ran = run_now(w, &["session", "keep", &harp]);
    assert_eq!(ran.code, 0, "{}", ran.said());
}

#[when(expr = "the daemon has closed {string} for being idle")]
fn closed_for_idle(w: &mut World, harp: String) {
    until(w, &format!("{harp} closed for being idle"), LOOKS, |w| {
        idle_closes(w, &harp).then_some(())
    });
}

fn idle_closes(w: &World, harp: &str) -> bool {
    session_events(w, harp)
        .iter()
        .any(|event| event["type"] == "SessionClosed" && event["cause"] == "idle")
}

#[then(expr = "{string} is closed with the cause {string}")]
fn is_closed_with(w: &mut World, harp: String, cause: String) {
    let closes: Vec<Value> = session_events(w, &harp)
        .into_iter()
        .filter(|event| event["type"] == "SessionClosed")
        .collect();
    assert_eq!(closes.len(), 1, "{closes:?}");
    assert_eq!(closes[0]["cause"], cause.as_str());
    // The close is the daemon's own command, recorded in the store (read above); the read model
    // behind `session show` follows it and nothing promises it is there at once, so wait for it.
    until(w, &format!("{harp} shown closed"), LOOKS, |w| {
        (shown(w, &harp)["closed"] == Value::Bool(true)).then_some(())
    });
}

#[then(expr = "{string} is still open")]
fn still_open(w: &mut World, harp: String) {
    assert_ne!(shown(w, &harp)["closed"], Value::Bool(true));
    assert!(!idle_closes(w, &harp), "{harp} was closed for being idle");
}

#[then(expr = "{string} is told once that {string} was closed as idle")]
fn owner_told(w: &mut World, owner: String, _child: String) {
    let told = |w: &World| {
        sent_texts(w, &owner)
            .into_iter()
            .filter(|text| text.contains("(idle)"))
            .count()
    };
    // The close is recorded before the owner's notice of it is delivered:
    // wait for the notice, which a loaded machine delays, then count it.
    until(w, &format!("{owner} told of the idle close"), LOOKS, |w| {
        (told(w) > 0).then_some(())
    });
    assert_eq!(told(w), 1);
}

/// The session's output directory, as `session show` has it.
fn output_dir(w: &World, harp: &str) -> std::path::PathBuf {
    let shown = shown(w, harp);
    let dir = shown["output_dir"]
        .as_str()
        .or_else(|| shown["outputDir"].as_str())
        .unwrap_or_else(|| panic!("no output dir in {shown}"));
    std::path::PathBuf::from(dir)
}

const PLAN: &str = "plan.md";

#[given(expr = "the output directory of {string} holds a plan of the person's")]
fn plan_in_output(w: &mut World, harp: String) {
    crate::tests::files::put(output_dir(w, &harp).join(PLAN), "the person's plan");
}

#[then(expr = "the output directory of {string} still holds that plan")]
fn output_kept(w: &mut World, harp: String) {
    let plan = output_dir(w, &harp).join(PLAN);
    assert!(
        crate::tests::files::exists(&plan),
        "{} was removed by the close",
        plan.display()
    );
}
