//! The steps of the launch spec's spec (`cli/launch_spec.feature`, P3, owner
//! rulings 2026-11-25): what the daemon's record says of a run, its turns,
//! the library's files and the user's settings. The record is read as
//! `ctxloom test record` and `ctxloom test library-events` print it; the rows
//! carry each event's fields as JSON (the test build's, additive: a run's
//! `RunEnqueued` row has its `spec` and `grant`, a `TurnCompletedRecorded` row
//! its `answer`, a library `TreeObserved` row its changes by content id: the
//! stream holds ids, never bytes). Written first, RED: no row says any of it yet.

use cucumber::gherkin::Step;
use cucumber::{given, then};
use serde_json::Value;

use super::World;
use crate::tests::files;
use crate::tests::gherkin_common::doc;

/// `ctxloom args`, now, with the scenario's environment.
fn run_now(w: &World, args: &[&str]) -> crate::tests::Ran {
    let env = super::daemon_spec::env_of(w);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    w.common.project.run_with(&env, args)
}

/// Every stream of the one store, as `ctxloom test record` prints it.
fn record(w: &World) -> Vec<Value> {
    let ran = run_now(w, &["test", "record"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    ran.json().as_array().cloned().unwrap_or_default()
}

/// The events of each stream of `domain`, as (root, events).
fn streams<'a>(record: &'a [Value], domain: &str) -> Vec<(&'a str, &'a [Value])> {
    record
        .iter()
        .filter(|s| s["domain"] == domain)
        .map(|s| {
            (
                s["root"].as_str().unwrap_or_default(),
                s["events"].as_array().map_or(&[][..], Vec::as_slice),
            )
        })
        .collect()
}

/// The event of type `kind` of the (last) run stream that has one.
fn run_event(record: &[Value], kind: &str) -> Option<Value> {
    streams(record, "runs")
        .into_iter()
        .filter_map(|(_, events)| events.iter().find(|e| e["type"] == kind))
        .next_back()
        .cloned()
}

/// The value at the dotted `path` of `value` (an index is a number).
fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .try_fold(value, |value, step| match step.parse::<usize>() {
            Ok(n) => value.get(n),
            Err(_) => value.get(step),
        })
}

/// The text of the JSON value `found`, as a person would write it.
fn text_of(found: &Value) -> String {
    match found {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The root of the session `harp`, as its stream names it: the one whose `SessionMinted` says the
/// harp.
fn session_root(record: &[Value], harp: &str) -> Option<String> {
    streams(record, "sessions")
        .into_iter()
        .find(|(_, events)| {
            events
                .iter()
                .any(|e| e["type"] == "SessionMinted" && e["harp"] == harp)
        })
        .map(|(root, _)| root.to_string())
}

/// The event of type `kind` of the run of the session `harp`: a scenario with several sessions (an
/// owner whose own run is enqueued beside its child's) names the one it speaks of, and does not
/// read whichever run stream the store lists last.
fn run_event_of(record: &[Value], harp: &str, kind: &str) -> Value {
    let session =
        session_root(record, harp).unwrap_or_else(|| panic!("the record holds no session {harp}"));
    streams(record, "runs")
        .into_iter()
        .flat_map(|(_, events)| events.iter())
        .find(|e| e["type"] == kind && e["session"] == session.as_str())
        .cloned()
        .unwrap_or_else(|| panic!("no run of {harp} ({session}) recorded a {kind}"))
}

#[then(expr = "the record's {word} event of {string} says {string} is {string}")]
fn event_of_says(w: &mut World, kind: String, harp: String, path: String, expected: String) {
    let record = record(w);
    let event = run_event_of(&record, &harp, &kind);
    let found =
        at(&event, &path).unwrap_or_else(|| panic!("the {kind} row says no {path}: {event}"));
    assert_eq!(text_of(found), expected, "{kind} {path}: {event}");
}

#[then(expr = "the record's RunEnqueued event of {string} names the environment variable {string}")]
fn event_of_names_variable(w: &mut World, harp: String, name: String) {
    let record = record(w);
    let event = run_event_of(&record, &harp, "RunEnqueued");
    let names: Vec<&str> = at(&event, "spec.env")
        .and_then(Value::as_array)
        .map_or(Vec::new(), |env| {
            env.iter().filter_map(|e| e["name"].as_str()).collect()
        });
    assert!(names.contains(&name.as_str()), "{names:?}: {event}");
}

#[then(expr = "the record's {word} event says {string} is {string}")]
fn event_says(w: &mut World, kind: String, path: String, expected: String) {
    let record = record(w);
    let event = run_event(&record, &kind)
        .unwrap_or_else(|| panic!("no run recorded a {kind}: {}", w.common.ran().said()));
    let found =
        at(&event, &path).unwrap_or_else(|| panic!("the {kind} row says no {path}: {event}"));
    assert_eq!(text_of(found), expected, "{kind} {path}: {event}");
}

/// A stand-in `opencode` that answers nothing and exits, set as the engine's command in her home
/// config: a launch reaches it only after the plan has decided what it carries.
const OPENCODE_STAND_IN: &str = "#!/bin/sh\nexit 0\n";

#[given("a stand-in opencode that ends its turn at once")]
fn stand_in_opencode(w: &mut World) {
    let program = files::put_program(
        w.common
            .project
            .home()
            .join("fake-opencode")
            .join("opencode"),
        OPENCODE_STAND_IN,
    );
    let kept = w
        .common
        .project
        .read_home(".ctxloom/library/config.yaml")
        .unwrap_or_else(|| "schema_version: 9\n".to_string());
    w.common.project.write_home(
        ".ctxloom/library/config.yaml",
        &format!(
            "{kept}\nengines:\n  opencode:\n    command: {}\n",
            program.display()
        ),
    );
}

/// The bundle's MCP server, which reads `variable` of the caller's environment (`${env:NAME}`).
#[given(expr = "the bundle {string} ships the MCP server {string} reading the variable {string}")]
fn bundle_ships_reading_server(w: &mut World, bundle: String, server: String, variable: String) {
    w.common.project.write(
        &format!(".ctxloom/content/bundles/v2/{bundle}/mcp/{server}.yaml"),
        &format!("command: j-reading-server\nenv:\n  KEY: \"${{env:{variable}}}\"\n"),
    );
}

#[then(expr = "the record's {word} event says {string} does not contain {string}")]
fn event_lacks(w: &mut World, kind: String, path: String, unexpected: String) {
    let record = record(w);
    let event = run_event(&record, &kind)
        .unwrap_or_else(|| panic!("no run recorded a {kind}: {}", w.common.ran().said()));
    let found =
        at(&event, &path).unwrap_or_else(|| panic!("the {kind} row says no {path}: {event}"));
    assert!(
        !text_of(found).contains(&unexpected),
        "{kind} {path} holds {unexpected:?}: {event}"
    );
}

#[then(expr = "the record's {word} event says {string} contains {string}")]
fn event_contains(w: &mut World, kind: String, path: String, expected: String) {
    let record = record(w);
    let event = run_event(&record, &kind)
        .unwrap_or_else(|| panic!("no run recorded a {kind}: {}", w.common.ran().said()));
    let found =
        at(&event, &path).unwrap_or_else(|| panic!("the {kind} row says no {path}: {event}"));
    assert!(
        text_of(found).contains(&expected),
        "{kind} {path} lacks {expected:?}: {event}"
    );
}

/// The environment's variable NAMES, as the spec says them.
#[then(expr = "the record's RunEnqueued event names the environment variable {string}")]
fn event_names_variable(w: &mut World, name: String) {
    let record = record(w);
    let event = run_event(&record, "RunEnqueued").expect("a run was enqueued");
    let names: Vec<&str> = at(&event, "spec.env")
        .and_then(Value::as_array)
        .map_or(Vec::new(), |env| {
            env.iter().filter_map(|e| e["name"].as_str()).collect()
        });
    assert!(names.contains(&name.as_str()), "{names:?}: {event}");
}

/// A secret rides a message only sealed (angzarr-sealed): its plain text is
/// in no event of any stream, as text or as the bytes the store holds.
#[then(expr = "the record holds {string} in no event, in the clear")]
fn record_holds_no_secret(w: &mut World, secret: String) {
    let record = record(w);
    let hex: String = secret.bytes().map(|b| format!("{b:02x}")).collect();
    let text = serde_json::to_string(&record).expect("JSON");
    assert!(!text.contains(&secret), "the record says {secret:?}");
    assert!(!text.contains(&hex), "an event's bytes hold {secret:?}");
}

/// ctxloom's own key of the project, generated when it is first needed: one
/// file `keys/<id>/seal.key` in its home (the project's id names the
/// directory), private to its owner, and none in the project's repository.
#[then("ctxloom keeps a generated seal key for the project, private to its owner")]
fn generated_seal_key(w: &mut World) {
    let projects = w.common.project.home().join(".ctxloom/keys");
    let keys: Vec<std::path::PathBuf> = files::children(&projects)
        .into_iter()
        .map(|dir| dir.join("seal.key"))
        .filter(|key| files::read(key).is_ok())
        .collect();
    assert_eq!(keys.len(), 1, "one project, one key: {keys:?}");
    let text = files::read(&keys[0]).expect("the key");
    assert_eq!(text.trim().len(), 64, "a 256-bit key as 64 hex digits");
    assert!(text.trim().chars().all(|c| c.is_ascii_hexdigit()));
    // where the host keeps modes (none on Windows)
    let mode = files::mode_of(&keys[0]);
    assert!(mode.is_none_or(|mode| mode & 0o777 == 0o600), "{mode:?}");
    let repository = w.common.project.dir();
    assert!(
        !files::read(repository.join(".env"))
            .unwrap_or_default()
            .contains(text.trim()),
        "the key is in no file of the project"
    );
}

// ------------------------------------------------------- the library's ids

/// The library tree's record, as `ctxloom test library-events` prints it.
fn library_events(w: &World) -> Value {
    let ran = run_now(w, &["test", "library-events", "--format", "json"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    ran.json()
}

/// The content id each recorded change gave the path ending `suffix`, in order.
fn ids_of(events: &Value, suffix: &str) -> Vec<String> {
    events["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["changes"].as_array())
        .flatten()
        .filter(|c| c["path"].as_str().is_some_and(|p| p.ends_with(suffix)))
        .filter_map(|c| c["oid"].as_str().map(str::to_string))
        .collect()
}

#[then(expr = "the library's record names {string} by one content id")]
fn library_names_by_id(w: &mut World, suffix: String) {
    let events = library_events(w);
    let ids = ids_of(&events, &suffix);
    assert!(
        !ids.is_empty(),
        "the record names no id of {suffix}: {events}"
    );
    assert!(
        ids.iter().all(|id| id.len() == 64),
        "an id is the SHA-256: {ids:?}"
    );
}

#[then(expr = "the library's record names {string} once")]
fn library_names_once(w: &mut World, suffix: String) {
    let events = library_events(w);
    let count = ids_of(&events, &suffix).len();
    assert_eq!(count, 1, "{suffix} recorded {count} times: {events}");
}

#[then(expr = "the library's record names {string} by {int} different content ids")]
fn library_names_by_ids(w: &mut World, suffix: String, different: usize) {
    let events = library_events(w);
    let mut ids = ids_of(&events, &suffix);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), different, "{suffix}: {events}");
}

#[then(expr = "the library's record holds no byte of {string}")]
fn library_holds_no_byte(w: &mut World, text: String) {
    let events = library_events(w);
    assert!(
        !events.to_string().contains(&text),
        "{text:?} is in the record: {events}"
    );
    assert!(
        events["events"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|e| e.get("contents").is_none()),
        "the record carries no contents: {events}"
    );
}

// ------------------------------------------------------- the user's settings

#[given(expr = "Alice's claude settings, in her own home, say:")]
fn claude_settings(w: &mut World, step: &Step) {
    files::put(
        w.common.project.home().join(".claude/settings.json"),
        doc(step),
    );
}

#[then(expr = "the record holds a {string} stream whose event says {string} is {string}")]
fn settings_stream(w: &mut World, domain: String, path: String, expected: String) {
    let record = record(w);
    let found = streams(&record, &domain)
        .into_iter()
        .flat_map(|(_, events)| events.iter())
        .find_map(|event| at(event, &path).map(text_of));
    assert_eq!(found.as_deref(), Some(expected.as_str()), "{record:?}");
}

#[then(expr = "the record's RunEnqueued event names the user settings it read")]
fn run_names_settings(w: &mut World) {
    let record = record(w);
    let event = run_event(&record, "RunEnqueued").expect("a run was enqueued");
    assert!(
        at(&event, "spec.user_settings_sequence").is_some(),
        "the spec names no user-settings sequence: {event}"
    );
}

// ------------------------------------------------------------------ hand-off

#[then(expr = "no hand-off file is kept for {string}")]
fn no_hand_off_file(w: &mut World, _harp: String) {
    let launch = w.common.project.home().join(".ctxloom/daemon/launch");
    let kept = files::children(&launch);
    assert!(
        kept.is_empty(),
        "a child's launch inputs are in its stream, not a file: {kept:?}"
    );
}
