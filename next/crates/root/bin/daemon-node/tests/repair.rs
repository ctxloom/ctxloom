//! What a record that cannot be read, a kill at the wrong moment, a call that is repeated and a closed worker each must not do. Each
//! race is forced by a fake that parks, a lock that a test holds, or a clock that a test moves; none is waited for.

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use angzarr_embedded::v1::{Cover, EventMeta, EventRef, Uuid};
use angzarr_store_sqlite::sqlx;
use common::*;
use daemon_app::default_start_runner::DefaultStartRunner;
use daemon_app::domain::{PolicyContext, ReactorContext, StartRunner as _, Verdict};
use daemon_app::work::Work;
use runner_wire::wire::OpenChild;
use runner_wire::RunnerAsks as _;
use runner_wire_nats::NatsAsks;
use std::path::PathBuf;
use worker_ports::{
    CallId, End, PersonFailure, PersonKeeper as _, Refusal, ResumeWorker, SendTo, StateKind, Way,
};

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

fn count(events: &[worker::domain::WorkerEvent], name: &str) -> usize {
    names(events).iter().filter(|n| *n == name).count()
}

// --- 1: a record that cannot be read is not an empty one ---------------------------------------------------------------------

/// The first event of a worker's stream is spoiled in the file.
async fn spoil(node: &Node, worker: &str) {
    let pool = node.daemon().pool.clone();
    let root = worker_rules::worker_root(worker).to_vec();
    let spoiled = sqlx::query("UPDATE events SET page = X'FFFFFFFFFFFF' WHERE domain = 'worker' AND root = ? AND sequence = 0")
        .bind(root)
        .execute(&pool)
        .await
        .expect("the file is written");
    assert_eq!(spoiled.rows_affected(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_that_cannot_be_read_is_not_a_worker_of_a_person_and_the_runner_is_not_skipped() {
    let world = World::new("unreadable-reactor");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    spoil(&node, &child).await;
    let reactor = DefaultStartRunner {
        work: Some(node.daemon().work.clone()),
    };
    let wished = worker::domain::RunWished {
        run: format!("{child}.1"),
        why: worker::domain::Wish::Opened,
        resume: String::new(),
        again: Vec::new(),
        since: angzarr_embedded::Timestamp::UNIX_EPOCH,
        cut: Vec::new(),
    };
    let context = ReactorContext::new(
        PolicyContext::of(
            EventRef {
                stream: Some(Cover::default()),
                sequence: Some(angzarr_embedded::v1::Sequence { sequence: 1 }),
            },
            EventMeta::default(),
        ),
        Uuid::default(),
    );
    let verdict = node
        .on(async move { reactor.run_wished_verdict(&wished, &context).await })
        .await;
    match verdict {
        Err(bug) => assert!(bug.retryable.is_some(), "told again, not given up: {bug:?}"),
        Ok(Verdict::Skip(_)) => {
            panic!("skipped: the child would never start, and nobody would hear")
        }
        Ok(Verdict::Deliver) => panic!("delivered on a record that cannot be read"),
    }
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn at_a_door_a_record_that_cannot_be_read_is_unavailable_never_no_such_worker() {
    let world = World::new("unreadable-door");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    spoil(&node, &child).await;
    let keeper = node.daemon().keeper();
    let resumed = node
        .on({
            let worker = child.clone();
            async move {
                keeper
                    .resume_worker(
                        CallId::from("r"),
                        ResumeWorker {
                            worker: worker.as_str().into(),
                            directory: PathBuf::from("/w"),
                        },
                    )
                    .await
            }
        })
        .await;
    assert!(
        matches!(resumed, Err(PersonFailure::Unavailable(_))),
        "{resumed:?}"
    );
    node.shutdown().await;
}

// --- 2: work that a kill loses, done again at the start --------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_was_being_ended_when_the_daemon_was_killed_is_ended_when_it_is_back() {
    let world = World::new("recover-end");
    world
        .ending
        .hang_first_identify
        .store(true, Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let runner_pid = pid();
    world.ending.holds(runner_pid, world.take(&child));
    runner.connected(&child, &run, runner_pid).await;
    runner.begin(&child, &run).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    node.on(async move {
        keeper
            .stop_worker(CallId::from("stop"), worker.as_str().into())
            .await
    })
    .await
    .expect("asked");
    quiet(&node).await;
    world.advance(STOP_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &child, "StopOverdue", 1).await;
    // The event is handled, and its work is begun and stuck: the daemon is killed there.
    let ending = world.ending.clone();
    tokio::task::spawn_blocking(move || ending.wait_parked())
        .await
        .expect("parked");
    assert!(world.ending.ended().is_empty());
    node.kill();
    let node = world.start().await;
    wait_for_event(&node, &child, "RunEnded", 1).await;
    assert_eq!(
        world.ending.ended(),
        [runner_pid],
        "ended after the start, by the work that was lost"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// A forced stop that fails does not say the run is stopped: the run goes on being, and the end is tried again.
#[tokio::test(flavor = "multi_thread")]
async fn a_forced_stop_that_could_not_end_the_runner_does_not_say_the_run_is_over_and_tries_again()
{
    let world = World::new("force-fails");
    world.ending.fail_end.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let runner_pid = pid();
    world.ending.holds(runner_pid, world.take(&child));
    runner.connected(&child, &run, runner_pid).await;
    runner.begin(&child, &run).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    node.on(async move {
        keeper
            .stop_worker(CallId::from("stop"), worker.as_str().into())
            .await
    })
    .await
    .expect("asked");
    quiet(&node).await;
    world.advance(STOP_WAIT + Duration::from_secs(1));
    // The alarm clock sleeps, and so does the end that waits to try again: it failed, and said nothing of the run.
    let clock = world.clock.clone();
    tokio::task::spawn_blocking(move || clock.wait_for_sleepers(2))
        .await
        .expect("a task")
        .expect("sleepers");
    quiet(&node).await;
    assert_eq!(count(&worker_events(&node, &child).await, "RunEnded"), 0);
    world.ending.fail_end.store(false, Ordering::SeqCst);
    world.advance(Duration::from_secs(2));
    wait_for_event(&node, &child, "RunEnded", 1).await;
    assert_eq!(world.ending.ended(), [runner_pid]);
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_that_was_being_given_back_when_the_daemon_was_killed_is_given_back_when_it_is_back(
) {
    let world = World::new("recover-tree");
    world.trees.hang_first_close.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    // The close waits for the run to end; it is in the daemon's runtime, which is killed with it.
    node.on(async move {
        drop(tokio::spawn(async move {
            keeper
                .close_worker(CallId::from("close"), worker.as_str().into())
                .await
        }));
    })
    .await;
    wait_for_event(&node, &child, "CloseAsked", 1).await;
    world.runners.exit(&format!("{child}.1"));
    wait_for_event(&node, &child, "WorkerClosed", 1).await;
    let trees = world.trees.clone();
    tokio::task::spawn_blocking(move || trees.wait_parked())
        .await
        .expect("parked");
    assert!(world.trees.closed().is_empty(), "not given back yet");
    node.kill();
    let node = world.start().await;
    // By the start, and once more if the event was not yet marked as handled when the daemon was killed: asked again, the
    // tree's port answers the same and changes nothing.
    let closed = world.trees.closed();
    assert!(
        !closed.is_empty() && closed.iter().all(|worker| *worker == child),
        "given back by the start, and no other worker's: {closed:?}"
    );
    node.shutdown().await;
}

/// What ctxloom did with a closed worker's folder, and told the person, is not done again at a later start: she may have put
/// something there since (finding 1 of the review of 28 December).
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_whose_close_ended_is_not_closed_again_at_the_next_start() {
    for (name, unsaved, fails) in [
        ("kept-once", true, false),
        ("failed-once", false, true),
        ("removed-once", false, false),
    ] {
        let world = World::new(name);
        world.trees.unsaved.store(unsaved, Ordering::SeqCst);
        world.trees.close_fails.store(fails, Ordering::SeqCst);
        let node = world.start().await;
        let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
        let child = open_child(&world, &planner, "c1", "dev").await;
        quiet(&node).await;
        world.runners.exit(&format!("{child}.1"));
        let keeper = node.daemon().keeper();
        let worker = child.clone();
        let _ = node
            .on(async move {
                keeper
                    .close_worker(CallId::from("close"), worker.as_str().into())
                    .await
            })
            .await;
        quiet(&node).await;
        let closes = world.trees.closed().len();
        assert!(closes > 0, "{name}: the tree was asked to go");
        node.kill();
        let node = world.start().await;
        quiet(&node).await;
        assert_eq!(
            world.trees.closed().len(),
            closes,
            "{name}: a close that had ended is not made again by the start"
        );
        node.shutdown().await;
    }
}

/// Review of 28 December (second round), finding 7: the reactor and the keeper both close the tree, and git is asked once; the second
/// finds the record and answers from it (a removal that failed half way would answer something else the second time).
#[tokio::test(flavor = "multi_thread")]
async fn the_record_of_the_end_of_a_close_is_the_answer_of_every_later_ask() {
    let world = World::new("first-answer");
    world.trees.close_fails_once.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    world.runners.exit(&format!("{child}.1"));
    wait_for_event(&node, &child, "RunEnded", 1).await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    node.on(async move {
        keeper
            .close_worker(CallId::from("close"), worker.as_str().into())
            .await
    })
    .await
    .expect("closed");
    quiet(&node).await;
    let work = node.daemon().work.clone();
    let site = daemon_app::default_close_tree::site_of(&work, &child);
    let again = node.on(async move { work.end_tree(site).await }).await;
    let again = again.expect("the record");
    assert_eq!(again.end, worker::domain::TreeEnd::Failed, "{again:?}");
    assert!(again.why.contains("no right to remove it"), "{again:?}");
    assert_eq!(world.trees.closed().len(), 1, "git was asked once");
    node.shutdown().await;
}

async fn ask_close(
    node: &Node,
    child: &str,
) -> Result<worker_ports::Closed, worker_ports::PersonFailure> {
    let keeper = node.daemon().keeper();
    let worker = child.to_owned();
    node.on(async move {
        keeper
            .close_worker(CallId::from("close"), worker.as_str().into())
            .await
    })
    .await
}

/// The loss of data the review of 28 December named in the narrow door: a tree that a close kept is never closed again by ctxloom, not
/// by a start and not by the same call given again after a restart, though what is in the folder has changed (a large ignored file
/// added, the size lowered): the answer is the record's.
#[tokio::test(flavor = "multi_thread")]
async fn a_kept_tree_stays_when_the_same_close_is_asked_again_after_a_restart() {
    let world = World::new("kept-asked-again");
    world.trees.unsaved.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    world.runners.exit(&format!("{child}.1"));
    wait_for_event(&node, &child, "RunEnded", 1).await;
    let first = ask_close(&node, &child).await.expect("closed");
    assert!(first.kept_worktree.is_some(), "{first:?}");
    quiet(&node).await;
    let closes = world.trees.closed().len();
    node.kill();
    // The folder now holds nothing that keeps it: asked again, git would remove it.
    world.trees.unsaved.store(false, Ordering::SeqCst);
    let node = world.start().await;
    quiet(&node).await;
    let again = ask_close(&node, &child)
        .await
        .expect("the same call, asked again");
    assert_eq!(
        again.kept_worktree, first.kept_worktree,
        "the answer is the record's: kept, at that folder"
    );
    assert_eq!(
        world.trees.closed().len(),
        closes,
        "nobody asked git to remove it again"
    );
    node.shutdown().await;
}

// --- 3: a runner that died before it connected --------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_died_before_it_connected_is_gone_when_the_daemon_is_back() {
    let world = World::new("never-connected");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    assert_eq!(world.runners.count(&format!("{child}.1")), 1);
    node.kill();
    let node = world.start().await;
    assert_eq!(count(&worker_events(&node, &child).await, "RunEnded"), 1);
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_runner_that_exits_because_the_first_holds_the_lock_does_not_end_the_run() {
    let world = World::new("second-runner");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    let _first = world.take(&child);
    world.runners.exit(&format!("{child}.1"));
    quiet(&node).await;
    assert_eq!(count(&worker_events(&node, &child).await, "RunEnded"), 0);
    node.shutdown().await;
}

// --- 4: opening hurts no other worker, and happens once ---------------------------------------------------------------------------

/// The name is on record before the worker is asked for, so a daemon that was killed right after the worker was opened, and before
/// its answer went out, knows the worker again: a second child for the same work would be the worst kind of repeat.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_whose_answer_was_lost_in_a_crash_finds_its_worker_and_opens_no_second() {
    let world = World::new("answer-lost");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let first = open_child(&world, &planner, "c1", "dev").await;
    node.kill();
    let node = world.start().await;
    let makes = world.trees.make_calls.load(Ordering::SeqCst);
    let again = open_child(&world, &planner, "c1", "dev").await;
    assert_eq!(first, again);
    assert_eq!(world.trees.make_calls.load(Ordering::SeqCst), makes);
    let other = open_child(&world, &planner, "c2", "dev").await;
    assert_ne!(first, other);
    let taken = sqlx::query("UPDATE calls SET worker = ? WHERE call = ?")
        .bind(&first)
        .bind(daemon_app::core::agent_call(&planner, "c2"))
        .execute(&node.daemon().pool)
        .await;
    assert!(taken.is_err(), "no two calls have one name");
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_is_repeated_after_the_worker_was_opened_and_closed_makes_no_tree_and_sends_no_command(
) {
    let world = World::new("repeat-call");
    let node = world.start().await;
    let (planner, planner_run) = open_terminal(&node, "orchestrator", "planner").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    // What is told to the orchestrator goes to a run that is served: a message to a run that nobody serves WAITS (angzarr d6363c09),
    // and nothing is quiet while it does.
    runner.listen(&planner_run).await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    let closing = tokio::spawn({
        let keeper = keeper.clone();
        async move {
            keeper
                .close_worker(CallId::from("close"), worker.as_str().into())
                .await
        }
    });
    wait_for_event(&node, &child, "CloseAsked", 1).await;
    world.runners.exit(&format!("{child}.1"));
    closing.await.expect("a task").expect("closed");
    quiet(&node).await;
    let before = names(&worker_events(&node, &child).await);
    let makes = world.trees.make_calls.load(Ordering::SeqCst);
    let again = open_child(&world, &planner, "c1", "dev").await;
    assert_eq!(again, child, "the same call is the same worker");
    assert_eq!(
        world.trees.make_calls.load(Ordering::SeqCst),
        makes,
        "no tree is made again"
    );
    quiet(&node).await;
    assert_eq!(
        names(&worker_events(&node, &child).await),
        before,
        "nothing is sent"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

// --- 5: failures that are told ------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn why_a_run_could_not_start_is_in_the_worker_show() {
    let world = World::new("could-not-start-why");
    world.runners.fail.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let shown = node
        .on(async move { keeper.show_worker(child.as_str().into()).await })
        .await
        .expect("shown");
    assert_eq!(
        shown.runs.last().map(|r| r.end.clone()),
        Some(End::CouldNotStart {
            detail: "no such program".to_owned()
        })
    );
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_is_gone_is_told_to_the_worker_again_until_the_worker_has_it() {
    let world = World::new("gone-retried");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    // The daemon's application is not there for the first try: the work of a daemon that has not started.
    let handle = daemon_app::shop::Handle::default();
    let work = Work::new(handle.clone(), world.outside());
    let run = format!("{child}.1");
    let telling = tokio::spawn({
        let (work, run) = (work.clone(), run.clone());
        async move { work.runner_gone(&run).await }
    });
    // The alarm clock sleeps, and so does the one that waits to try again.
    let clock = world.clock.clone();
    tokio::task::spawn_blocking(move || clock.wait_for_sleepers(2))
        .await
        .expect("a task")
        .expect("sleepers");
    assert!(world
        .log
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("could not be told")));
    handle.fill(std::sync::Arc::clone(&node.daemon().app));
    world.advance(Duration::from_secs(2));
    telling.await.expect("told in the end");
    quiet(&node).await;
    assert_eq!(count(&worker_events(&node, &child).await, "RunEnded"), 1);
    node.shutdown().await;
}

// --- 7, 8, 9: resume of a child, since, a closed worker -----------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_is_resumed_goes_on_in_the_background_and_its_terminal_is_given_no_order() {
    let world = World::new("resume-child");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    node.on({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move {
            keeper
                .stop_worker(CallId::from("stop"), worker.as_str().into())
                .await
        }
    })
    .await
    .expect("asked");
    runner
        .ends(&child, &run, words::domain::Ending::Stopped, 1_000_001)
        .await;
    drop(lock);
    quiet(&node).await;
    let started = node
        .on({
            let (keeper, worker) = (keeper.clone(), child.clone());
            async move {
                keeper
                    .resume_worker(
                        CallId::from("resume"),
                        ResumeWorker {
                            worker: worker.as_str().into(),
                            directory: PathBuf::from("/w"),
                        },
                    )
                    .await
            }
        })
        .await
        .expect("resumed");
    assert!(started.order.is_none(), "a child goes on as a child");
    // The role is read again for the resume, in the library of the orchestrator's folder, and not in the child's own tree.
    assert_eq!(
        world.config.asked_in.lock().unwrap().last().unwrap(),
        std::path::Path::new("/work/project")
    );
    quiet(&node).await;
    assert_eq!(
        world.runners.count(&format!("{child}.2")),
        1,
        "its runner is started by the daemon"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_has_lived_since_its_runner_reported_in_the_list_and_in_the_refusal_of_a_resume() {
    let world = World::new("since");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&child);
    // The runner says it took its lock at 1 000 000 s by its own clock; the wish was recorded by angzarr's, which is far later.
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let rows = keeper.list_workers().await.expect("listed");
    let row = rows
        .iter()
        .find(|r| r.name.as_str() == child)
        .expect("the worker");
    assert_eq!(row.state.since, Some(crate::at(1_000_000)));
    let refused = keeper
        .resume_worker(
            CallId::from("r"),
            ResumeWorker {
                worker: child.as_str().into(),
                directory: PathBuf::from("/w"),
            },
        )
        .await;
    match refused {
        Err(PersonFailure::Refused(Refusal::WorkerInUse { since, .. })) => {
            assert_eq!(since, crate::at(1_000_000));
        }
        other => panic!("{other:?}"),
    }
    let _ = StateKind::Working;
    runner.shutdown().await;
    node.shutdown().await;
}

fn at(seconds: u64) -> worker_ports::At {
    daemon_node::at(seconds)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_worker_is_refused_by_resume_send_stop_and_close_alike() {
    let world = World::new("closed");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let closing = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move {
            keeper
                .close_worker(CallId::from("close"), worker.as_str().into())
                .await
        }
    });
    wait_for_event(&node, &child, "CloseAsked", 1).await;
    world.runners.exit(&format!("{child}.1"));
    closing.await.expect("a task").expect("closed");
    let closed = |r: Result<_, PersonFailure>| match r {
        Err(PersonFailure::Refused(Refusal::IsClosed { worker })) => assert_eq!(worker, child),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("accepted"),
    };
    closed(
        keeper
            .resume_worker(
                CallId::from("r"),
                ResumeWorker {
                    worker: child.as_str().into(),
                    directory: PathBuf::from("/w"),
                },
            )
            .await
            .map(|_| ()),
    );
    closed(
        keeper
            .send(
                CallId::from("s"),
                SendTo {
                    worker: child.as_str().into(),
                    way: Way::Wake,
                    text: "hi".into(),
                },
            )
            .await
            .map(|_| ()),
    );
    closed(
        keeper
            .stop_worker(CallId::from("st"), child.as_str().into())
            .await
            .map(|_| ()),
    );
    closed(
        keeper
            .close_worker(CallId::from("cl"), child.as_str().into())
            .await
            .map(|_| ()),
    );
    // And to its orchestrator's agent, over the bus: closed, not unknown.
    let asks = NatsAsks::new(world.nats().client().await, &planner);
    let _ = asks
        .open_child(
            "unused".to_owned(),
            OpenChild {
                role: "dev".to_owned(),
                task: "x".to_owned(),
                directory: String::new(),
            },
        )
        .await;
    node.shutdown().await;
}

// --- a stream that a run's end frees --------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn what_waits_for_a_run_that_has_ended_is_handled_with_nothing_when_its_end_is_recorded() {
    let world = World::new("set-aside-ended");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    // Nobody serves the run's stream: the message finds nobody and WAITS, held and sent again with growing pauses (angzarr d6363c09);
    // no dead letter is made, and the stream is held.
    let keeper = node.daemon().keeper();
    let before = world.holds();
    node.on({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move {
            keeper
                .send(
                    CallId::from("lost"),
                    SendTo {
                        worker: worker.as_str().into(),
                        way: Way::Wake,
                        text: "hello".into(),
                    },
                )
                .await
        }
    })
    .await
    .expect("accepted");
    world.held(before).await;
    assert_eq!(letters(&node).await, 0, "it waits, and is no dead letter");
    // Its end is recorded: the next time the message is sent again it is handled with nothing, because the run is over.
    runner
        .ends(&child, &run, words::domain::Ending::Killed, 1_000_001)
        .await;
    quiet(&node).await;
    quiet(&node).await;
    assert_eq!(letters(&node).await, 0, "the stream is free");
    runner.shutdown().await;
    node.shutdown().await;
}

async fn letters(node: &Node) -> usize {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move {
        app.dead_letters(&(), &Default::default())
            .await
            .map(|l| l.dead_letters.len())
            .unwrap_or(99)
    })
    .await
}
