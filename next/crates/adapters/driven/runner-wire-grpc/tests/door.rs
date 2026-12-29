//! The runner's questions over the runners' door, against a real door: the one key of a run, a daemon that is started again on another
//! port with another certificate, a door that is slow, a request of more than gRPC's default message, and the keys that are refused.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures::future::BoxFuture;
use runner_door::{open, RunDoorKeys, RunnersDoor};
use runner_wire::wire::{
    ChildCleared, ChildClosed, ChildOpened, ChildStopped, ClearChild, CloseChild, OpenChild,
    SendMessage, Sent, StopChild, Text, TextHeld, WhatToStart, WorkerInfo, Workers,
};
use runner_wire::{AskError, DaemonAnswers, Refusal, RunnerAsks, ToStart, Who};
use runner_wire_grpc::GrpcAsks;
use test_dir::TestDir;
use worker_ports::RunDoor as _;

/// The daemon as far as these tests go: it names who asked, counts what it was asked, and can be slow.
#[derive(Default)]
struct Daemon {
    asked: AtomicU32,
    slow: std::sync::Mutex<Option<Arc<tokio::sync::Notify>>>,
}

impl DaemonAnswers for Daemon {
    fn what_to_start(&self, _: Who, _: WhatToStart) -> BoxFuture<'_, Result<ToStart, Refusal>> {
        Box::pin(async { Err(Refusal::Unavailable { why: "no".into() }) })
    }
    fn open_child(&self, who: Who, _: OpenChild) -> BoxFuture<'_, Result<ChildOpened, Refusal>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(ChildOpened {
                worker: format!("child-of-{}-{}", who.worker, who.call),
                notes: Vec::new(),
            })
        })
    }
    fn send_message(&self, _: Who, _: SendMessage) -> BoxFuture<'_, Result<Sent, Refusal>> {
        unreachable!()
    }
    fn stop_child(&self, _: Who, _: StopChild) -> BoxFuture<'_, Result<ChildStopped, Refusal>> {
        unreachable!()
    }
    fn clear_child(&self, _: Who, _: ClearChild) -> BoxFuture<'_, Result<ChildCleared, Refusal>> {
        unreachable!()
    }
    fn close_child(&self, _: Who, _: CloseChild) -> BoxFuture<'_, Result<ChildClosed, Refusal>> {
        unreachable!()
    }
    fn list_workers(&self, who: Who) -> BoxFuture<'_, Result<Workers, Refusal>> {
        let slow = self.slow.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(wait) = slow {
                wait.notified().await;
            }
            Ok(Workers {
                workers: vec![WorkerInfo {
                    name: who.worker,
                    ..WorkerInfo::default()
                }],
            })
        })
    }
    fn text(&self, _: Who, ask: Text) -> BoxFuture<'_, Result<TextHeld, Refusal>> {
        Box::pin(async move {
            Ok(TextHeld {
                run: ask.run,
                turn: ask.turn,
                have: ask.text.len() as u64,
            })
        })
    }
}

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("a file system"))
}

fn keys_in(dir: &TestDir) -> Arc<RunDoorKeys> {
    let next = Arc::new(AtomicU32::new(1));
    Arc::new(RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(move || Ok([u8::try_from(next.fetch_add(1, Ordering::SeqCst)).unwrap(); 32])),
        1,
    ))
}

async fn door(keys: &Arc<RunDoorKeys>, daemon: Arc<Daemon>) -> RunnersDoor {
    let door = open(keys.keys(), daemon, SystemTime::now(), |b| b)
        .await
        .expect("a door");
    keys.opened(&door.endpoint(), door.cert().clone())
        .expect("records");
    door
}

fn record(dir: &TestDir, run: &str) -> PathBuf {
    dir.path().join("runners").join(format!("{run}.door"))
}

fn asks(dir: &TestDir, worker: &str, run: &str) -> GrpcAsks {
    GrpcAsks::new(fs(), record(dir, run), worker).within(Duration::from_secs(3))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_is_answered_as_the_worker_its_runs_key_names() {
    let dir = TestDir::new("grpc-asks");
    let keys = keys_in(&dir);
    let door = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    let listed = asks(&dir, "amber-quiet-heron", "amber-quiet-heron.1")
        .list_workers()
        .await
        .expect("answered");
    assert_eq!(listed.workers[0].name, "amber-quiet-heron");
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// The runner started before its key was made, or the daemon is not there: it is told that the daemon is away, and asks again.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_with_no_record_yet_finds_the_daemon_away_and_is_answered_when_the_record_is_there() {
    let dir = TestDir::new("grpc-no-record");
    let keys = keys_in(&dir);
    let asking = asks(&dir, "amber-quiet-heron", "amber-quiet-heron.1");
    assert_eq!(asking.list_workers().await, Err(AskError::DaemonAway));
    let door = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    assert!(asking.list_workers().await.is_ok());
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// A daemon that was killed and started again has another port and another certificate, and writes them into the record: the runner,
/// which asks again as it always does, reads the record anew and is answered by the new one without being started again.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_started_again_on_another_port_and_certificate_is_found_by_the_same_runner() {
    let dir = TestDir::new("grpc-moved");
    let keys = keys_in(&dir);
    let first = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    let asking = asks(&dir, "amber-quiet-heron", "amber-quiet-heron.1");
    assert!(asking.list_workers().await.is_ok());
    let before = first.endpoint();
    first
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
    // The daemon is away: nothing answers, and the runner says so.
    assert!(matches!(
        asking.list_workers().await,
        Err(AskError::DaemonAway | AskError::Connection { .. })
    ));
    // A new daemon: its keys are the records' (restored), its door is another.
    let restarted = keys_in(&dir);
    assert_eq!(restarted.restore(), 1);
    let second = door(&restarted, Arc::new(Daemon::default())).await;
    assert_ne!(second.endpoint(), before, "another port");
    assert!(asking.list_workers().await.is_ok());
    second
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_the_door_does_not_know_is_refused() {
    let dir = TestDir::new("grpc-foreign");
    let keys = keys_in(&dir);
    let door = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    // The run's key ends: the next question of its runner is refused.
    let asking = asks(&dir, "amber-quiet-heron", "amber-quiet-heron.1");
    assert!(asking.list_workers().await.is_ok());
    let bytes = fs()
        .read(&record(&dir, "amber-quiet-heron.1"))
        .expect("the record");
    keys.revoke("amber-quiet-heron.1");
    // The record that was kept (a copy of it) shows a key that is no more.
    fs().create_dir_all(&dir.path().join("runners"), os::Mode::from_bits(0o700))
        .expect("dir");
    fs().write_atomic(
        &record(&dir, "amber-quiet-heron.1"),
        &bytes,
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("a stale record");
    let refused = asking.list_workers().await.expect_err("refused");
    assert!(
        matches!(refused, AskError::Connection { .. }),
        "{refused:?}"
    );
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// A runner reads the record of its own run: a record that names another worker is not used for this one.
#[tokio::test(flavor = "multi_thread")]
async fn a_record_of_another_worker_is_not_used() {
    let dir = TestDir::new("grpc-other");
    let keys = keys_in(&dir);
    let door = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("brisk-copper-moth", "brisk-copper-moth.1")
        .expect("a key");
    let asking = GrpcAsks::new(
        fs(),
        record(&dir, "brisk-copper-moth.1"),
        "amber-quiet-heron",
    )
    .within(Duration::from_secs(3));
    let refused = asking.list_workers().await.expect_err("refused");
    assert!(
        matches!(refused, AskError::Connection { .. }),
        "{refused:?}"
    );
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// A door that is slow gives the asker its limit and no more; the repeat is answered once the door is quick.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_door_is_waited_for_a_limit_and_the_repeat_is_answered() {
    let dir = TestDir::new("grpc-slow");
    let keys = keys_in(&dir);
    let daemon = Arc::new(Daemon::default());
    let wait = Arc::new(tokio::sync::Notify::new());
    *daemon.slow.lock().unwrap() = Some(Arc::clone(&wait));
    let door = door(&keys, Arc::clone(&daemon)).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    let asking = GrpcAsks::new(
        fs(),
        record(&dir, "amber-quiet-heron.1"),
        "amber-quiet-heron",
    )
    .within(Duration::from_millis(300));
    assert!(matches!(
        asking.list_workers().await,
        Err(AskError::NoAnswer { .. })
    ));
    *daemon.slow.lock().unwrap() = None;
    assert!(asking.list_workers().await.is_ok());
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// The same call asked twice is answered the same, by the daemon's own rule of the call id: the door adds none and loses none.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_call_asked_twice_is_one_call_of_the_daemon_with_the_same_answer() {
    let dir = TestDir::new("grpc-twice");
    let keys = keys_in(&dir);
    let door = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    let asking = asks(&dir, "amber-quiet-heron", "amber-quiet-heron.1");
    let ask = || OpenChild {
        role: "dev".into(),
        task: "t".into(),
        directory: String::new(),
    };
    let first = asking
        .open_child("call-1".into(), ask())
        .await
        .expect("answered");
    let second = asking
        .open_child("call-1".into(), ask())
        .await
        .expect("answered");
    assert_eq!(first, second);
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// Above gRPC's default of 4 MiB, in the one direction that carries texts.
#[tokio::test(flavor = "multi_thread")]
async fn a_text_above_four_mebibytes_crosses() {
    let dir = TestDir::new("grpc-big");
    let keys = keys_in(&dir);
    let door = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    let held = asks(&dir, "amber-quiet-heron", "amber-quiet-heron.1")
        .text(Text {
            run: "amber-quiet-heron.1".into(),
            turn: 1,
            offset: 0,
            text: "x".repeat(5 * 1024 * 1024),
        })
        .await
        .expect("answered");
    assert_eq!(held.have, 5 * 1024 * 1024);
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// The protocol of the daemon is what its answer says, and asking it needs no more than a question.
#[tokio::test(flavor = "multi_thread")]
async fn the_daemons_protocol_is_asked_of_the_connection() {
    let dir = TestDir::new("grpc-protocol");
    let keys = keys_in(&dir);
    let door = door(&keys, Arc::new(Daemon::default())).await;
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("a key");
    let protocol = asks(&dir, "amber-quiet-heron", "amber-quiet-heron.1")
        .daemon_protocol()
        .await
        .expect("asked");
    assert_eq!(protocol, runner_wire::spoken());
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}
