//! The person's answer to an ask: recorded by the worker, then passed on to the run by the daemon itself, from the record. What cannot
//! be sent (the runner is away) waits, held and sent again by angzarr with growing pauses, with its alert, and leaves no dead letter
//! (angzarr d6363c09); a daemon that died between the record and the sending sends it when it
//! is back; a repeat changes nothing. The person's call waits for how the run took it, a short time of ctxloom's clock, and then
//! says that the answer waits. Each race is forced by what a test does, not waited for.
//!
//! Rules: RUN-ASK-001, RUN-ASK-002.

mod common;

use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use common::*;
use run::domain::RunRoot;
use worker_ports::{CallId, EntryDone, PersonFailure, PersonKeeper as _, Reply};
use worker_rules::run_root;

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

fn root_of(run: &str) -> RunRoot {
    RunRoot::of(Uuid::from_bytes(run_root(run)))
}

/// An ask of the agent of a run: raised in the run (the runner's own store) and told to the worker as a fact, keyed by the call.
async fn raised(runner: &Runner, worker: &str, run: &str, call: &str) {
    let options = vec!["allow-once".to_owned(), "deny".to_owned()];
    let at = angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_000);
    let until = angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_300);
    let asked = runner
        .run()
        .ask_permission(root_of(run))
        .call(call)
        .tool("Bash")
        .input(br#"{"command":"rm -rf build/"}"#.to_vec())
        .options(options.clone())
        .at(at)
        .until(until)
        .send(Uuid::from_bytes(run_root(&format!("ask-{call}"))), LIMIT)
        .await;
    assert!(asked.is_ok(), "{asked:?}");
    let told = runner
        .worker()
        .record_asked(daemon_app::shop::root(worker))
        .run(run)
        .call(call)
        .tool("Bash")
        .input(br#"{"command":"rm -rf build/"}"#.to_vec())
        .options(options)
        .at(at)
        .until(until)
        .send(&fact_id(&format!("asked-{call}")), LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
}

/// What the run's policy tells the worker when the run has ended the ask.
async fn told_ended(
    runner: &Runner,
    worker: &str,
    run: &str,
    call: &str,
    how: worker::domain::AskHow,
) {
    let ended = runner
        .worker()
        .record_ask_ended(daemon_app::shop::root(worker))
        .run(run)
        .call(call)
        .how(how)
        .option(if how == worker::domain::AskHow::Answered {
            "allow-once"
        } else {
            ""
        })
        .at(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_100))
        .send(&fact_id(&format!("ended-{call}")), LIMIT)
        .await;
    assert!(ended.is_ok(), "{ended:?}");
}

/// The person answers, in a call of its own that goes on while the test does what it forces.
async fn answering(
    node: &Node,
    call: &str,
    name: &str,
) -> tokio::sync::oneshot::Receiver<Reply<EntryDone>> {
    let keeper = node.daemon().keeper();
    let (call, name) = (call.to_owned(), name.to_owned());
    // Started on the daemon's own runtime and not awaited here: the call goes on while the test forces what it forces.
    let (told, heard) = tokio::sync::oneshot::channel();
    node.on(async move {
        drop(tokio::spawn(async move {
            let _ = told.send(
                keeper
                    .answer_entry(CallId::from(call), name, "allow-once".into())
                    .await,
            );
        }));
    })
    .await;
    heard
}

/// Until the worker has recorded the answer: the record is what is waited for, never the clock.
async fn recorded(node: &Node, worker: &str) {
    for _ in 0..2000 {
        if names(&worker_events(node, worker).await).contains(&"AskAnswered".to_owned()) {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the answer was never recorded");
}

/// Until the run has ended its ask: told by the app's own quiet, looked at between.
async fn run_ended_the_ask(runner: &Runner, node: &Node, run: &str) {
    for _ in 0..2000 {
        quiet(node).await;
        if runner
            .run_events(run)
            .await
            .contains(&"PermissionEnded".to_owned())
        {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the run never ended the ask");
}

async fn the_name(node: &Node) -> String {
    let keeper = node.daemon().keeper();
    node.on(async move {
        keeper.list_inbox(false).await.expect("the inbox")[0]
            .name
            .clone()
    })
    .await
}

/// A worker of a person whose runner lives (its run begun in a scripted runner) and whose agent has asked once.
async fn asking(
    world: &World,
    node: &Node,
    runner: &mut Runner,
    listen: bool,
) -> (String, String, worker_ports::Held) {
    let (worker, run) = open_terminal(node, "own", "planner").await;
    let lock = world.take(&worker);
    runner.connected(&worker, &run, pid()).await;
    runner.begin(&worker, &run).await;
    if listen {
        runner.listen(&run).await;
    }
    raised(runner, &worker, &run, "ask-1").await;
    quiet(node).await;
    (worker, run, lock)
}

/// RUN-ASK-001: the answer is recorded, passed on by the daemon from the record, and the call says how the run took it.
#[tokio::test(flavor = "multi_thread")]
async fn a_recorded_answer_reaches_the_run_by_itself_and_the_call_hears_how_it_was_taken() {
    let world = World::new("answer-reaches");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (worker, run, _lock) = asking(&world, &node, &mut runner, true).await;
    let name = the_name(&node).await;
    let keeper = node.daemon().keeper();
    let wrong = keeper
        .answer_entry(CallId::from("a0"), name.clone(), "maybe".into())
        .await;
    assert!(
        matches!(
            wrong,
            Err(PersonFailure::Refused(
                worker_ports::Refusal::NotAnOption { .. }
            ))
        ),
        "{wrong:?}"
    );
    let call = answering(&node, "a1", &name).await;
    run_ended_the_ask(&runner, &node, &run).await;
    // The run tells the worker how it ended the ask, as its policy does; then the call has its answer.
    told_ended(
        &runner,
        &worker,
        &run,
        "ask-1",
        worker::domain::AskHow::Answered,
    )
    .await;
    let done = call.await.expect("the call ends").expect("answered");
    assert_eq!((done.waits, done.late), (false, false));
    // The entry has ended, once, and says how.
    quiet(&node).await;
    let ended = keeper
        .answer_entry(CallId::from("a3"), name.clone(), "deny".into())
        .await;
    match ended {
        Err(PersonFailure::Refused(worker_ports::Refusal::EntryEnded { how, .. })) => {
            assert_eq!(how, "answered");
        }
        other => panic!("{other:?}"),
    }
    assert!(keeper
        .list_inbox(false)
        .await
        .expect("the inbox")
        .is_empty());
    assert_eq!(
        keeper.list_inbox(true).await.expect("the inbox")[0]
            .how
            .as_deref(),
        Some("answered")
    );
    // The person cannot put an ask away.
    assert!(keeper.dismiss_entry(CallId::from("d"), name).await.is_err());
    runner.shutdown().await;
}

/// RUN-ASK-002: a yes after the run declined is refused by the run; the call says that it came too late once the run has told the worker.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_after_the_run_declined_is_told_it_came_too_late() {
    let world = World::new("answer-late");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (worker, run, _lock) = asking(&world, &node, &mut runner, true).await;
    let declined = runner
        .run()
        .decline_permission(root_of(&run))
        .call("ask-1")
        .send(Uuid::from_bytes(run_root("decline-1")), LIMIT)
        .await;
    assert!(declined.is_ok(), "{declined:?}");
    let name = the_name(&node).await;
    let call = answering(&node, "a1", &name).await;
    recorded(&node, &worker).await;
    quiet(&node).await;
    told_ended(
        &runner,
        &worker,
        &run,
        "ask-1",
        worker::domain::AskHow::Declined,
    )
    .await;
    let done = call.await.expect("the call ends").expect("recorded");
    assert!(done.late, "{done:?}");
    runner.shutdown().await;
}

/// The runner is away: the answer is recorded, the call says that it waits once the short time of the clock has passed, and when the
/// runner is there again the answer is passed on, without the person doing anything.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_waits_while_the_runner_is_away_and_is_passed_on_when_it_is_back() {
    let world = World::new("answer-away");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (worker, run, _lock) = asking(&world, &node, &mut runner, false).await;
    let name = the_name(&node).await;
    let call = answering(&node, "a1", &name).await;
    recorded(&node, &worker).await;
    // The answer cannot be sent: it WAITS (held, with its alert) and nothing is quiet while it does.
    world.held().await;
    world.advance(Duration::from_secs(6));
    let done = call.await.expect("the call ends").expect("recorded");
    assert!(done.waits && !done.late, "{done:?}");
    assert!(!runner
        .run_events(&run)
        .await
        .contains(&"PermissionEnded".to_owned()));
    // The runner is there again: the answer that waited is sent again by angzarr itself, with no put-back and no call of ours.
    runner.listen(&run).await;
    run_ended_the_ask(&runner, &node, &run).await;
    runner.shutdown().await;
}

/// The daemon dies after the answer was recorded and before it was sent: a new daemon passes it on.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_killed_between_the_record_and_the_sending_has_its_successor_pass_the_answer_on() {
    let world = World::new("answer-killed");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (worker, run, _lock) = asking(&world, &node, &mut runner, false).await;
    let name = the_name(&node).await;
    let _call = answering(&node, "a1", &name).await;
    recorded(&node, &worker).await;
    world.held().await;
    assert!(!runner
        .run_events(&run)
        .await
        .contains(&"PermissionEnded".to_owned()));
    node.kill();
    runner.listen(&run).await;
    let node = world.start().await;
    run_ended_the_ask(&runner, &node, &run).await;
    let all = names(&worker_events(&node, &worker).await);
    assert_eq!(
        all.iter().filter(|n| *n == "AskAnswered").count(),
        1,
        "{all:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// An answer that is passed twice (the put-back and a catch-up, or a daemon that sends it again) ends the ask once.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_is_passed_twice_ends_the_ask_once() {
    let world = World::new("answer-twice");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (worker, run, _lock) = asking(&world, &node, &mut runner, true).await;
    let name = the_name(&node).await;
    let _call = answering(&node, "a1", &name).await;
    run_ended_the_ask(&runner, &node, &run).await;
    // Passed again by hand, as a second delivery of the same event would: the run takes it and records nothing more.
    let again = runner
        .run()
        .answer_permission(root_of(&run))
        .call("ask-1")
        .option("allow-once")
        .send(Uuid::from_bytes(run_root("again")), LIMIT)
        .await
        .expect("the kernel answers");
    assert!(again.accepted().is_some());
    // And the daemon, put back and caught up, sends nothing that changes the record.
    let (work, back) = (node.daemon().work.clone(), worker.clone());
    node.on(async move { daemon_app::default_watch_runner::put_back_worker(&work, &back).await })
        .await;
    quiet(&node).await;
    let ended = runner
        .run_events(&run)
        .await
        .iter()
        .filter(|e| *e == "PermissionEnded")
        .count();
    assert_eq!(ended, 1);
    runner.shutdown().await;
    node.shutdown().await;
}
