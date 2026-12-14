//! The steps of the leases' spec (`cli/leases.feature`, P5): a run held by
//! recorded lease facts, a frontend stopped and told by commands, a watch
//! recorded as a fact. Each scenario is red today because the record holds
//! none of those events (a lock file and a `<pid>.stop` stand in), not
//! because a step is missing: the steps read `ctxloom test record`, which
//! exists. The lease's time reaches the daemon and the frontend as
//! `CTXLOOM_TEST_LEASE_SECONDS`, which nothing reads yet.

use std::time::{Duration, Instant};

use cucumber::{given, then, when};
use serde_json::Value;

use super::World;

const LEASE_SECONDS: &str = "CTXLOOM_TEST_LEASE_SECONDS";
const WAIT: Duration = Duration::from_secs(15);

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

/// The root of the session `harp`, from its mint.
fn session_root(record: &[Value], harp: &str) -> Option<String> {
    record
        .iter()
        .filter(|s| s["domain"] == "sessions")
        .find(|s| {
            s["events"].as_array().is_some_and(|e| {
                e.iter()
                    .any(|e| e["type"] == "SessionMinted" && e["harp"] == harp)
            })
        })
        .and_then(|s| s["root"].as_str().map(str::to_string))
}

fn events_of(stream: &Value) -> Vec<Value> {
    stream["events"].as_array().cloned().unwrap_or_default()
}

/// The events of the session `harp`'s own stream.
fn session_events(record: &[Value], harp: &str) -> Vec<Value> {
    let root = session_root(record, harp);
    record
        .iter()
        .filter(|s| s["domain"] == "sessions" && s["root"].as_str() == root.as_deref())
        .flat_map(events_of)
        .collect()
}

/// The events of the session `harp`'s latest run.
fn run_events(record: &[Value], harp: &str) -> Vec<Value> {
    let Some(root) = session_root(record, harp) else {
        return Vec::new();
    };
    // The run of the highest incarnation: a seeded session's earlier runs
    // are streams of their own, in no order of the record's.
    let incarnation = |stream: &Value| {
        events_of(stream)
            .iter()
            .find(|e| e["type"] == "RunEnqueued" && e["session"] == root.as_str())
            .map(|e| e["incarnation"].as_u64().unwrap_or(0))
    };
    record
        .iter()
        .filter(|s| s["domain"] == "runs")
        .filter_map(|s| incarnation(s).map(|n| (n, s)))
        .max_by_key(|(n, _)| *n)
        .map(|(_, s)| events_of(s))
        .unwrap_or_default()
}

fn types(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| e["type"].as_str().map(str::to_string))
        .collect()
}

fn position(events: &[Value], kind: &str) -> Option<usize> {
    types(events).iter().position(|t| t == kind)
}

/// Poll `ready` until it answers, bounded.
fn eventually<T>(what: &str, within: Duration, mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = ready() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never came");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The harp of the scenario's session: the one its step named last.
fn harp_of(record: &[Value]) -> String {
    record
        .iter()
        .filter(|s| s["domain"] == "sessions")
        .flat_map(events_of)
        .filter(|e| e["type"] == "SessionMinted")
        .filter_map(|e| e["harp"].as_str().map(str::to_string))
        .next_back()
        .expect("a session was minted")
}

fn signal(pid: u32, name: &str) {
    let status = std::process::Command::new("kill")
        .args([&format!("-{name}"), &pid.to_string()])
        .status()
        .expect("kill runs");
    assert!(status.success(), "kill -{name} {pid}");
}

// ------------------------------------------------------------------ given

#[given(expr = "the lease of a run lasts {int} seconds")]
fn lease_lasts(w: &mut World, seconds: u32) {
    w.common.set_env(LEASE_SECONDS, seconds.to_string());
}

#[given("the session's run records a lease taken by its frontend")]
fn lease_taken(w: &mut World) {
    let record_now = || record(w);
    let held = eventually("the run's lease taken", WAIT, || {
        let record = record_now();
        let harp = harp_of(&record);
        position(&run_events(&record, &harp), "LeaseTaken")
    });
    assert!(held < 3, "taken with the first facts after the enqueue");
}

// The frontend takes the lease, spawns its TUI, and only then reports the
// start (`frontend.rs`). A lapse ends a run RunnerLoss only when that report is
// recorded; frozen before it, the run is still owed a runner and ends
// LaunchOrphaned. A scenario that freezes the frontend waits for the report.
#[given("the session's run records its runner started")]
fn runner_started(w: &mut World) {
    let record_now = || record(w);
    eventually("the run's runner started", WAIT, || {
        let record = record_now();
        let harp = harp_of(&record);
        position(&run_events(&record, &harp), "RunnerStartedRecorded")
    });
}

// ------------------------------------------------------------------- when

#[when("the session's frontend is frozen, its file locks still held")]
fn frontend_frozen(w: &mut World) {
    signal(super::daemon_spec::frontend_pid(w), "STOP");
}

/// How far each move of the daemon's clock goes: past any lease the scenarios take.
const SKEW_STEP: u64 = 7200;

/// How long a frozen frontend may take to be found: its `WatchRun` stream stays open to a
/// peer that answers nothing until the server's HTTP/2 keepalive (a PING after 30 s quiet, 10 s
/// to answer) closes the connection, and only then does its lease's time start.
const FROZEN_FOUND: Duration = Duration::from_secs(120);

/// The daemon's clock, moved on past the lease's time until its liveness has judged the frozen
/// frontend, which renews no more, lapsed: it ends the run. The liveness stamps a lease at the
/// clock's reading the first time it sees it, so one moved on before that sight is stamped late;
/// each move is therefore another whole step on, and the first after the sight lapses it. The
/// moves are driven by the run's own end, not by time (test-support reads the file at each reading
/// of the clock). A frozen frontend holds its stream open, so the first thing that ends is the
/// stream, by keepalive ([`FROZEN_FOUND`]).
#[when("the daemon's clock passes the lease's time")]
fn clock_passes_the_lease(w: &mut World) {
    let skew = w
        .common
        .project
        .home()
        .join(".ctxloom/daemon/test-clock-skew");
    let mut moved = 0;
    eventually(
        "the run's end after the clock moved on",
        FROZEN_FOUND,
        || {
            moved += SKEW_STEP;
            crate::tests::files::put(&skew, moved.to_string());
            let record = record(w);
            let harp = harp_of(&record);
            position(&run_events(&record, &harp), "RunEnded")
        },
    );
}

/// A station that never renews (the stub link) is lapsed by the daemon's own watch once the
/// lease's time has passed: the site's status then says no station holds it.
#[when("the daemon has lapsed the site's station")]
fn station_lapsed(w: &mut World) {
    eventually("the site's station lapsed", WAIT, || {
        let ran = run_now(w, &["station", "status", "--format", "json"]);
        assert_eq!(ran.code, 0, "{}", ran.said());
        // proto3 JSON leaves a false field out: held is `true`, free is absent. The answer
        // must still be the status document, or absence would read as free.
        let document = ran.json();
        let status = &document;
        assert!(
            status["site"].is_string(),
            "not a status document: {document}"
        );
        (status["attached"] != true).then_some(())
    });
}

#[when("the daemon is killed and the next command starts another")]
fn daemon_restarted(w: &mut World) {
    super::daemon_spec::kill_daemon(w);
    let ran = run_now(w, &["session", "list", "--ended"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
}

#[given("the daemon is killed")]
fn daemon_killed(w: &mut World) {
    super::daemon_spec::kill_daemon(w);
}

#[then("the session's run records the stop requested")]
fn stop_recorded(w: &mut World) {
    eventually("the run's stop", WAIT, || {
        let record = record(w);
        position(&run_events(&record, &harp_of(&record)), "StopRequested")
    });
}

#[when("her engine ends and its server's input closes")]
fn her_engine_ends(w: &mut World) {
    super::daemon_spec::end_her_server(w);
}

// ------------------------------------------------------------------- then

#[then(
    expr = "within {int} seconds the session's run is ended for runner loss, its detail saying the lease expired"
)]
fn ended_by_lapse(w: &mut World, seconds: u64) {
    let ended = eventually("the run's end", Duration::from_secs(seconds), || {
        let record = record(w);
        let harp = harp_of(&record);
        run_events(&record, &harp)
            .into_iter()
            .find(|e| e["type"] == "RunEnded")
    });
    // Thaw the frontend, so its process can be ended with the scenario.
    signal(super::daemon_spec::frontend_pid(w), "CONT");
    assert_eq!(ended["cause"], "RunnerLoss", "{ended}");
    assert_eq!(ended["detail"], "lease expired", "{ended}");
}

#[then("the run's stream records no lease released")]
fn no_release(w: &mut World) {
    let record = record(w);
    let events = run_events(&record, &harp_of(&record));
    assert_eq!(
        position(&events, "LeaseReleased"),
        None,
        "{:?}",
        types(&events)
    );
}

#[then("the run's stream records the lease released, then the run's end for its runner's exit")]
fn released_then_ended(w: &mut World) {
    let record = eventually("the run's end", WAIT, || {
        let record = record(w);
        let events = run_events(&record, &harp_of(&record));
        position(&events, "RunEnded").map(|_| record)
    });
    let events = run_events(&record, &harp_of(&record));
    let released = position(&events, "LeaseReleased");
    let ended = position(&events, "RunEnded").expect("ended");
    assert!(released.is_some_and(|r| r < ended), "{:?}", types(&events));
    assert_eq!(events[ended]["cause"], "RunnerExit", "{:?}", events[ended]);
}

#[then(expr = "the session's run is still not ended after {int} seconds")]
fn not_ended_after(w: &mut World, seconds: u64) {
    std::thread::sleep(Duration::from_secs(seconds));
    not_ended(w);
}

#[then("the session's run records no renewal and no grace")]
fn no_renewal_or_grace(w: &mut World) {
    let record = record(w);
    let events = run_events(&record, &harp_of(&record));
    for liveness in ["LeaseRenewed", "LeaseGraced"] {
        assert_eq!(position(&events, liveness), None, "{:?}", types(&events));
    }
}

#[then("the session's run has not ended")]
fn not_ended(w: &mut World) {
    let record = record(w);
    let events = run_events(&record, &harp_of(&record));
    assert_eq!(position(&events, "RunEnded"), None, "{:?}", types(&events));
}

#[then("the session's run records the holder told, then the stop requested, in that order")]
fn told_then_stopped(w: &mut World) {
    let events = eventually("the run's stop", WAIT, || {
        let record = record(w);
        let events = run_events(&record, &harp_of(&record));
        position(&events, "StopRequested").map(|_| events)
    });
    let told = position(&events, "HolderNotified");
    let stop = position(&events, "StopRequested").expect("a stop");
    assert!(told.is_some_and(|t| t < stop), "{:?}", types(&events));
}

#[then("the session's stream records a watch opened")]
fn watch_opened(w: &mut World) {
    eventually("a watch opened", WAIT, || {
        let record = record(w);
        position(&session_events(&record, &harp_of(&record)), "WatchOpened")
    });
}

/// A session no server watches has no watch recorded: its wakeability, where an engine's run is
/// hosted by a runner, does not ride on one.
#[then("the session's stream records no watch opened")]
fn no_watch_opened(w: &mut World) {
    let record = record(w);
    let events = session_events(&record, &harp_of(&record));
    assert_eq!(
        position(&events, "WatchOpened"),
        None,
        "{:?}",
        types(&events)
    );
}

#[then("the session's stream records that watch closed")]
fn watch_closed(w: &mut World) {
    eventually("the watch closed", WAIT, || {
        let record = record(w);
        position(&session_events(&record, &harp_of(&record)), "WatchClosed")
    });
}

#[then("the session's stream records that watch closed by the daemon's start")]
fn watch_closed_by_start(w: &mut World) {
    eventually("the watch closed by the daemon's start", WAIT, || {
        let record = record(w);
        session_events(&record, &harp_of(&record))
            .into_iter()
            .find(|e| e["type"] == "WatchClosed" && e["cause"] == "daemon-start")
    });
}

fn wakeable(w: &World, harp: &str) -> bool {
    let ran = run_now(w, &["session", "show", harp, "--format", "json"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    ran.json()["session"]["wakeable"] == true
}

#[then(expr = "{string} is wakeable")]
fn is_wakeable(w: &mut World, harp: String) {
    assert!(wakeable(w, &harp), "{harp} is not wakeable");
}

#[then(expr = "{string} is not wakeable")]
fn is_not_wakeable(w: &mut World, harp: String) {
    eventually("the session unwakeable", WAIT, || {
        (!wakeable(w, &harp)).then_some(())
    });
}
