//! The steps of `cli/idle_close.feature`: the daemon closes a session quiet
//! past its period, on the hosted-child harness of the daemon's spec. The
//! periods are the configuration's environment overrides, read by the daemon
//! at each look; a scenario never sleeps: it waits, with a bound, for what the
//! daemon records.

use cucumber::{given, then, when};
use serde_json::Value;

use super::daemon_spec::{
    end_seeded_run, first_turn_told, run_now, sent_texts, session_events, shown, until,
    user_launches, DAEMON_WAIT,
};
use super::World;

/// Long enough for any scenario's own work to be done before it is due.
const FAR: &str = "30d";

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

#[given(expr = "only a child's idle period is short")]
fn only_children_are_short(w: &mut World) {
    set_period(w, "CTXLOOM_CONFIG__SESSION_IDLE_CLOSE", "2s");
    set_period(w, "CTXLOOM_CONFIG__SESSION_IDLE_CLOSE_ORPHAN", FAR);
    set_period(w, "CTXLOOM_CONFIG__SESSION_IDLE_CLOSE_PRIMARY", "2s");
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
    until(
        w,
        &format!("{harp} closed for being idle"),
        DAEMON_WAIT,
        |w| idle_closes(w, &harp).then_some(()),
    );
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
    assert_eq!(shown(w, &harp)["closed"], Value::Bool(true));
}

#[then(expr = "{string} is still open")]
fn still_open(w: &mut World, harp: String) {
    assert_ne!(shown(w, &harp)["closed"], Value::Bool(true));
    assert!(!idle_closes(w, &harp), "{harp} was closed for being idle");
}

#[then(expr = "{string} is told once that {string} was closed as idle")]
fn owner_told(w: &mut World, owner: String, _child: String) {
    let told = sent_texts(w, &owner)
        .into_iter()
        .filter(|text| text.contains("(idle)"))
        .count();
    assert_eq!(told, 1);
}

#[then(expr = "the output directory of {string} still exists")]
fn output_kept(w: &mut World, harp: String) {
    let shown = shown(w, &harp);
    let dir = shown["output_dir"]
        .as_str()
        .or_else(|| shown["outputDir"].as_str())
        .unwrap_or_else(|| panic!("no output dir in {shown}"));
    assert!(
        std::path::Path::new(dir).exists(),
        "{dir} was removed by the close"
    );
}
