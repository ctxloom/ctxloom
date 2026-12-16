//! Watches tail the stream (P4, pattern 2 of the messages-only design): every
//! server-streaming read follows the events it reports from a position, and
//! no thread is parked per watch. These are the structural half of the spec
//! (what is gone); the behaviour is `daemon-application`'s `tail.test.rs`,
//! `daemon-api`'s `watch.test.rs` and `features/cli/watches.feature`. Each
//! fails today. Words are spelled in pieces so this file does not hold them.

use crate::tests::files;

fn source(rel: &str) -> String {
    files::read(super::repo_root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn count(text: &str, word: &str) -> usize {
    text.matches(word).count()
}

/// Row removed: the pump per watch. A `spawn_blocking` thread parked on a
/// watch's iterator is what multiplied the WatchSession hang: every watch
/// held one of the blocking pool's threads for its life.
#[test]
fn test_no_watch_parks_a_blocking_thread() {
    let text = source("crates/adapters/serving/daemon-api-grpc/src/lib.rs");
    let from = text.find("async fn watch_run(").expect("watch_run");
    let to = text
        .find("async fn delete_session(")
        .expect("delete_session");
    let watches = &text[from..to];
    let word = ["spawn", "_blocking"].concat();
    assert_eq!(
        count(watches, &word),
        0,
        "WatchRun, WatchLibrary, WatchSession and WatchTop pump through the blocking pool"
    );
}

/// A watch is a stream awaited on a task, never an `Iterator` a thread
/// pulls: the sync iterators are what force the thread.
#[test]
fn test_no_watch_is_an_iterator_a_blocking_thread_pulls() {
    let word = ["impl ", "Iterator for"].concat();
    let dyn_word = ["dyn ", "Iterator"].concat();
    let mut held = Vec::new();
    for rel in [
        "crates/core/application/daemon-api/src/watch.rs",
        "crates/core/application/daemon-api/src/runs.rs",
        "crates/core/application/daemon-api/src/top.rs",
        "crates/core/application/daemon-application/src/watches.rs",
        "crates/core/application/daemon-application/src/one_shot.rs",
        "crates/core/application/daemon-application/src/terminal.rs",
    ] {
        let text = source(rel);
        if text.contains(&word) || text.contains(&dyn_word) {
            held.push(rel);
        }
    }
    assert!(
        held.is_empty(),
        "watches still pulled as iterators: {held:?}"
    );
}

/// Rows removed: one_shot.rs's `table`, `ended` and `changed` (row 2 and
/// row 16), terminal.rs's `changed`: the watchers' event list, its ended
/// list and its wake channel. A one-shot's events are its run stream's.
#[test]
fn test_the_one_shot_and_terminal_tables_keep_no_event_list_or_wake_channel() {
    let condvar = ["Cond", "var"].concat();
    // A list of events kept under a lock: the watchers' list. `create`'s
    // answer (`Created::Ended`) is a value returned to its caller, not held.
    let events = ["Mutex<Vec<v1::", "RunEvent>>"].concat();
    let ended = ["VecDeque", "<String>"].concat();
    let one_shot = source("crates/core/application/daemon-application/src/one_shot.rs");
    let terminal = source("crates/core/application/daemon-application/src/terminal.rs");
    assert_eq!(
        count(&one_shot, &condvar),
        0,
        "one_shot.rs wakes watchers on a condvar"
    );
    assert_eq!(
        count(&one_shot, &events),
        0,
        "one_shot.rs holds the events in a list"
    );
    assert_eq!(
        count(&one_shot, &ended),
        0,
        "one_shot.rs keeps an ended list"
    );
    assert_eq!(
        count(&terminal, &condvar),
        0,
        "terminal.rs wakes watchers on a condvar"
    );
}

/// Row removed: serve.rs's `done` counter (row 14). `Hosting::fresh` waited
/// for the loop's next round; a read waits on the projection's position.
#[test]
fn test_no_read_waits_on_the_loops_round_counter() {
    let serve = source("crates/root/daemon/ctxloom-daemon/src/serve.rs");
    let counter = ["watch::", "Sender<u64>"].concat();
    assert_eq!(
        count(&serve, &counter),
        0,
        "serve.rs still counts rounds for reads to wait on"
    );
    let api = source("crates/core/application/daemon-api/src/server.rs");
    let fresh = ["fn ", "fresh(&self) -> Pin<Box<dyn Future"].concat();
    assert_eq!(
        count(&api, &fresh),
        0,
        "Hosting still has a fresh-round wait"
    );
}

/// WatchLibrary is a reader of the library stream from a position, not a
/// callback the catch-up calls: no `Wake` type.
#[test]
fn test_no_watch_is_woken_through_a_callback() {
    let reactions = source("crates/core/application/daemon-api/src/reactions.rs");
    let wake = ["pub type ", "Wake"].concat();
    assert_eq!(
        count(&reactions, &wake),
        0,
        "daemon-api still hands a wake callback"
    );
}

/// The allow file's P4 rows go with the code: each ended with
/// `(pattern 2, P4)`, and the file holds none once P4 lands.
#[test]
fn test_the_handoff_allow_file_holds_no_pattern_two_row() {
    let allow = source("scripts/handoff-allow.txt");
    let marker = ["(pattern 2", ", P4)"].concat();
    let rows: Vec<&str> = allow.lines().filter(|l| l.contains(&marker)).collect();
    assert!(rows.is_empty(), "P4 rows left: {rows:#?}");
}

/// D4 (owner 2026-11-27): a one-shot's stop follows its own run stream
/// (`StopRequested`), so `OneShots` holds no stop-handle table: no control
/// trait, no `stop`/`stop_all`/`unstopped` over a table of handles.
#[test]
fn test_no_one_shot_stop_is_a_handle_in_a_table() {
    let one_shot = source("crates/core/application/daemon-application/src/one_shot.rs");
    for word in [
        ["trait One", "ShotControl"].concat(),
        ["Box<dyn One", "ShotControl>"].concat(),
        ["fn unst", "opped("].concat(),
        ["Mutex<BTree", "Map<String, Arc<Entry>>>"].concat(),
    ] {
        assert_eq!(
            count(&one_shot, &word),
            0,
            "one_shot.rs still holds `{word}`"
        );
    }
}

/// The allow file names no DEBT row of one_shot.rs once P4 lands (D4: the
/// phase's rows end at zero, none relabelled to a later phase); the hosting
/// threads' handle list is the runner's own state, listed as such.
#[test]
fn test_the_handoff_allow_file_names_no_one_shot_debt_row() {
    let allow = source("scripts/handoff-allow.txt");
    let rows: Vec<&str> = allow
        .lines()
        .filter(|l| {
            l.starts_with("crates/core/application/daemon-application/src/one_shot.rs")
                && l.contains("| debt:")
        })
        .collect();
    assert!(rows.is_empty(), "one_shot.rs rows left: {rows:#?}");
}

/// The text of `message <name> { ... }` in a proto source.
fn message<'a>(proto: &'a str, name: &str) -> &'a str {
    let start = proto
        .find(&format!("message {name} {{"))
        .unwrap_or_else(|| panic!("message {name}"));
    let rest = &proto[start..];
    &rest[..rest.find("\n}\n").expect("its end")]
}

/// D3 and D2 (owner 2026-11-27), additive wire: the run's end carries its
/// diagnostic (`code`, `args`, `refusals`), its notices ride the turn's end
/// and the run's end, and a watch names and resumes from a position.
#[test]
fn test_the_wire_carries_the_end_the_notices_and_the_positions_a_tail_needs() {
    let runs = source("proto/ctxloom/runs/v1/runs.proto");
    let daemon = source("proto/ctxloom/v1/daemon.proto");
    let mut missing = Vec::new();
    let mut need = |proto: &str, name: &str, field: &str| {
        if !message(proto, name).contains(&format!(" {field} = ")) {
            missing.push(format!("{name}.{field}"));
        }
    };
    for field in ["code", "args", "refusals", "notices"] {
        need(&runs, "RunEnded", field);
    }
    need(&runs, "TurnCompletedRecorded", "notices");
    need(&daemon, "WatchRunRequest", "from_position");
    need(&daemon, "RunEvent", "position");
    // Q5: WatchTop resumes a session's log from the timeline's `seq`.
    need(&daemon, "WatchTopRequest", "log_from_seq");
    assert!(missing.is_empty(), "fields missing: {missing:?}");
}
