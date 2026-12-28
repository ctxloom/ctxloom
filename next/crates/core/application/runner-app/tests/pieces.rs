//! What the pieces of an agent's text cost the run's record: the events, the file, the time that reading the agent's output is held
//! up by recording, and the time of a command to a run that has many turns. Measured with `--run-ignored only`, which prints its
//! numbers; the rules (gathering loses nothing, orders pieces before a turn's end) are the tests below it.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: a measurement reads the clock, the environment and the size of its own file"
)]

mod support;

use std::sync::Arc;
use std::time::Instant;

use support::{command, open, root, text, LIMIT};
use test_dir::TestDir;
use words::domain::Way;
use worker_ports::{Process, RunRecord, Seen, TurnEnd};

/// The numbers go to a file as well, since a run that nextest ends prints nothing.
fn say(line: &str) {
    println!("{line}");
    if let Ok(path) = std::env::var("PIECES_OUT") {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{line}");
        }
    }
}

const DELTA: usize = 20;
const TURN_BYTES: usize = 200 * 1000;

fn started() -> Seen {
    Seen::AgentStarted {
        conversation: "c1".into(),
        process: Process {
            pid: 7,
            started: "t".into(),
            place: String::new(),
        },
    }
}

/// One turn of `TURN_BYTES` in deltas of `DELTA` bytes, told as the body tells them, one at a time.
async fn a_turn(record: &Arc<dyn RunRecord>, n: usize) -> std::time::Duration {
    record
        .tell(Seen::TurnStarted { messages: vec![] })
        .await
        .expect("started");
    let delta = "x".repeat(DELTA);
    let began = Instant::now();
    for _ in 0..TURN_BYTES / DELTA {
        record
            .tell(Seen::Wrote {
                text: delta.clone(),
            })
            .await
            .expect("wrote");
    }
    let read = began.elapsed();
    record
        .tell(Seen::TurnEnded {
            messages: vec![],
            how: TurnEnd::Answered,
            text: format!("turn {n}"),
        })
        .await
        .expect("ended");
    read
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, which prints"]
async fn measure_one_turn_and_fifty() {
    let dir = TestDir::new("runner-app");
    let file = dir.path().join("run.db");
    let rig = open(&file, false).await;
    rig.begin(vec![]).await;
    let record = support::recorder(&rig);
    record.tell(started()).await.expect("started");
    let read = a_turn(&record, 1).await;
    rig.quiet().await;
    let events = rig.recorded().await.len();
    let size: u64 = ["", "-wal"]
        .iter()
        .filter_map(|s| std::fs::metadata(format!("{}{s}", file.display())).ok())
        .map(|m| m.len())
        .sum();
    say(&format!(
        "ONE TURN: events {events}, file {size} bytes, output read in {read:?}"
    ));
    let turns: usize = std::env::var("PIECES_TURNS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(50);
    for n in 2..=turns {
        a_turn(&record, n).await;
    }
    rig.quiet().await;
    let began = Instant::now();
    rig.client()
        .stop_run(root())
        .send(command(9), LIMIT * 60)
        .await
        .expect("stopped");
    say(&format!(
        "{turns} TURNS: events {}, a stop took {:?}",
        rig.recorded().await.len(),
        began.elapsed()
    ));
    let _ = text("m", Way::Wake);
}

fn wrote(text: &str) -> Seen {
    Seen::Wrote { text: text.into() }
}

/// The text that the record holds as pieces, in order, and how many events hold it.
async fn pieces_on_record(rig: &support::Rig) -> (String, usize) {
    let mut text = String::new();
    let mut events = 0;
    for event in rig.recorded().await {
        if let run::domain::RunEvent::TextWritten(piece) = event {
            text.push_str(&piece.text);
            events += 1;
        }
    }
    (text, events)
}

async fn in_a_turn() -> (TestDir, support::Rig) {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), false).await;
    rig.begin(vec![]).await;
    rig.facts.tell(started()).await.expect("started");
    (dir, rig)
}

/// The first piece of a turn is on record at once; what follows is gathered and is on record when a second of ctxloom's clock has
/// passed, and not before; the daemon's tail has every piece the moment it comes.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_piece_is_recorded_at_once_and_the_rest_after_a_second() {
    let (_dir, rig) = in_a_turn().await;
    let (gathering, record, tail) = support::gathering(&rig);
    record
        .tell(Seen::TurnStarted { messages: vec![] })
        .await
        .unwrap();
    record.tell(wrote("one ")).await.unwrap();
    record.tell(wrote("two ")).await.unwrap();
    record.tell(wrote("three")).await.unwrap();
    gathering_queue_is_empty(&gathering).await;
    assert_eq!(pieces_on_record(&rig).await, ("one ".to_owned(), 1));
    assert_eq!(tail.snapshot().2, "one two three");
    rig.clock.pass(std::time::Duration::from_secs(1));
    gathering.timer_done().await;
    gathering_queue_is_empty(&gathering).await;
    assert_eq!(
        pieces_on_record(&rig).await,
        ("one two three".to_owned(), 2)
    );
}

/// The queue's end, which a flush waits for; the timer's piece is queued by a task that the clock woke, so the barrier follows it.
async fn gathering_queue_is_empty(gathering: &Arc<runner_app::Gathering>) {
    gathering.flush_all_queued().await;
}

/// 4 KiB gathered are recorded without the clock.
#[tokio::test(flavor = "multi_thread")]
async fn four_kib_gathered_are_recorded_together_without_the_clock() {
    let (_dir, rig) = in_a_turn().await;
    let (gathering, record, _) = support::gathering(&rig);
    record
        .tell(Seen::TurnStarted { messages: vec![] })
        .await
        .unwrap();
    record.tell(wrote("first")).await.unwrap();
    for _ in 0..runner_app::GATHER_BYTES / 16 {
        record.tell(wrote(&"y".repeat(16))).await.unwrap();
    }
    gathering_queue_is_empty(&gathering).await;
    let (text, events) = pieces_on_record(&rig).await;
    assert_eq!((text.len(), events), (5 + runner_app::GATHER_BYTES, 2));
}

/// Nothing gathered is lost at the end of a turn, at the agent's exit or before an ask, and it is on record before what follows it.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_gathered_is_recorded_before_the_turns_end_and_the_exit() {
    let (_dir, rig) = in_a_turn().await;
    let (_gathering, record, _) = support::gathering(&rig);
    record
        .tell(Seen::TurnStarted { messages: vec![] })
        .await
        .unwrap();
    record.tell(wrote("a")).await.unwrap();
    record.tell(wrote("b")).await.unwrap();
    record
        .tell(Seen::TurnEnded {
            messages: vec![],
            how: TurnEnd::Answered,
            text: "ab".into(),
        })
        .await
        .unwrap();
    let names = rig.names().await;
    let wrote_at = names.iter().rposition(|n| *n == "TextWritten").unwrap();
    let ended_at = names.iter().position(|n| *n == "TurnEnded").unwrap();
    assert!(wrote_at < ended_at, "{names:?}");
    assert_eq!(pieces_on_record(&rig).await.0, "ab");
    record
        .tell(Seen::TurnStarted { messages: vec![] })
        .await
        .unwrap();
    record.tell(wrote("c")).await.unwrap();
    record.tell(wrote("d")).await.unwrap();
    record
        .tell(Seen::AgentExited {
            code: Some(0),
            signal: None,
            detail: String::new(),
        })
        .await
        .unwrap();
    assert_eq!(pieces_on_record(&rig).await.0, "abcd");
}
