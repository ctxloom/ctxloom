//! The steps of the watches' spec (`cli/watches.feature`, P4): a run watched
//! through the test build's `ctxloom test watch-run`, which does not exist
//! yet, so every scenario is red. The run is the last `runs` stream of
//! `ctxloom test record`; a watch's output is kept beside the scenario's home
//! so a later step reads what an earlier one heard.

use cucumber::{then, when};
use serde_json::Value;

use super::World;
use crate::tests::files;

fn run_now(w: &World, args: &[&str]) -> crate::tests::Ran {
    let env = super::daemon_spec::env_of(w);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    w.common.project.run_with(&env, args)
}

/// The root of the last run stream the record holds.
fn run_root(w: &World) -> String {
    let ran = run_now(w, &["test", "record"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    ran.json()
        .as_array()
        .and_then(|streams| streams.iter().rev().find(|s| s["domain"] == "runs"))
        .and_then(|s| s["root"].as_str().map(str::to_string))
        .expect("the record holds a run stream")
}

fn kept(w: &World, name: &str) -> std::path::PathBuf {
    w.common.project.home().join("..").join(name)
}

/// The lines of a watch's output: `(position, event)`.
fn heard(text: &str) -> Vec<(u64, Value)> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|line| {
            (
                line["position"].as_u64().expect("a position"),
                line["event"].clone(),
            )
        })
        .collect()
}

fn watch(w: &World, from: Option<u64>, keep: &str) {
    let run = run_root(w);
    let from = from.map(|n| n.to_string());
    let mut args = vec!["test", "watch-run", run.as_str()];
    if let Some(from) = from.as_deref() {
        args.extend(["--from", from]);
    }
    let ran = run_now(w, &args);
    assert_eq!(ran.code, 0, "{}", ran.said());
    files::put(kept(w, keep), ran.stdout.clone());
}

#[when("Alice watches the run her one-shot made")]
fn watches(w: &mut World) {
    watch(w, None, "first-watch.jsonl");
}

fn last_page(w: &World) -> u64 {
    let first = heard(&files::read(kept(w, "first-watch.jsonl")).expect("a first watch"));
    first.last().expect("the first watch heard events").0
}

#[when("Alice resumes her watch of the run at the page of its last event")]
fn resumes_at(w: &mut World) {
    let page = last_page(w);
    watch(w, Some(page), "resumed-watch.jsonl");
}

#[when("Alice resumes her watch of the run after the page of its last event")]
fn resumes_after(w: &mut World) {
    let page = last_page(w);
    watch(w, Some(page + 1), "resumed-watch.jsonl");
}

#[then(expr = "the watch reports the reply {string}, then the run's end, each once, in order")]
fn reports_reply_then_end(w: &mut World, reply: String) {
    let text = files::read(kept(w, "first-watch.jsonl")).unwrap_or_default();
    let events = heard(&text);
    let kinds: Vec<&str> = events
        .iter()
        .map(|(_, e)| {
            e.as_object()
                .and_then(|o| o.keys().next())
                .map_or("", String::as_str)
        })
        .collect();
    assert_eq!(kinds, vec!["reply", "end"], "{text}");
    assert_eq!(events[0].1["reply"], reply, "{text}");
    assert!(events[0].0 <= events[1].0, "positions never fall: {text}");
}

#[then("the resumed watch reports the whole page again, the reply then the run's end")]
fn resumed_reports_the_page(w: &mut World) {
    let text = files::read(kept(w, "resumed-watch.jsonl")).unwrap_or_default();
    let first = heard(&files::read(kept(w, "first-watch.jsonl")).unwrap_or_default());
    let resumed = heard(&text);
    let page = last_page(w);
    let told: Vec<_> = first.iter().filter(|(p, _)| *p == page).collect();
    assert_eq!(resumed.len(), told.len(), "{text}");
    assert!(resumed.iter().all(|(p, _)| *p == page), "{text}");
    assert!(
        resumed.last().is_some_and(|(_, e)| e.get("end").is_some()),
        "{text}"
    );
}

#[then("the resumed watch reports nothing")]
fn resumed_reports_nothing(w: &mut World) {
    let text = files::read(kept(w, "resumed-watch.jsonl")).unwrap_or_default();
    assert!(heard(&text).is_empty(), "{text}");
}
