//! Both doors to the daemon: the person's (`PersonKeeper`) and the runner's (the requests over the bus). Who sends is set by the
//! daemon from the door, a request that changes something is done once under its id, and a refusal is typed.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::*;
use runner_wire::wire::{CloseChild, OpenChild, SendMessage, StopChild, WhatToStart};
use runner_wire::{AskError, Refusal, RunnerAsks as _, ToStart};
use worker_ports::{
    CallId, OpenWorker, PersonFailure, PersonKeeper as _, ResumeWorker, SendTo, StateKind, Way,
};

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

fn open(role: &str) -> OpenWorker {
    OpenWorker {
        role: role.to_owned(),
        title: Some("lid".to_owned()),
        directory: PathBuf::from("/work/project"),
        one_off: None,
        degraded: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_was_opened_is_in_the_list_at_once_and_a_repeat_of_the_call_opens_no_second()
{
    let world = World::new("open-list");
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let first = node
        .on({
            let keeper = keeper.clone();
            async move {
                keeper
                    .open_worker(CallId::from("one"), open("planner"))
                    .await
            }
        })
        .await
        .expect("opened");
    let again = node
        .on({
            let keeper = keeper.clone();
            async move {
                keeper
                    .open_worker(CallId::from("one"), open("planner"))
                    .await
            }
        })
        .await
        .expect("opened");
    assert_eq!(
        first.worker, again.worker,
        "the same call is the same worker"
    );
    assert_eq!(first.run.to_string(), format!("{}.1", first.worker));
    let rows = node
        .on(async move { keeper.list_workers().await })
        .await
        .expect("listed");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title.as_deref(), Some("lid"));
    assert_eq!(rows[0].state.kind, StateKind::Starting);
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_request_is_opened_for_its_run_given_the_request_and_is_in_no_list() {
    let world = World::new("one-off");
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let started = node
        .on({
            let keeper = keeper.clone();
            async move {
                keeper
                    .open_worker(
                        CallId::from("req"),
                        OpenWorker {
                            one_off: Some("check the tests".to_owned()),
                            degraded: false,
                            title: None,
                            ..open("planner")
                        },
                    )
                    .await
            }
        })
        .await
        .expect("opened");
    // Its order is for this process, which is its runner; nothing of it is in a list.
    assert!(started.order.is_some());
    let rows = node
        .on({
            let keeper = keeper.clone();
            async move { keeper.list_workers().await }
        })
        .await
        .expect("listed");
    assert!(rows.is_empty(), "{rows:?}");
    // The runner is given the request, as its first message, from the person.
    let run = started.run.to_string();
    let asks = world.asks(started.worker.as_str()).await;
    let ToStart::Order(order) = asks
        .what_to_start(WhatToStart { run })
        .await
        .expect("an order")
    else {
        panic!("nothing to start")
    };
    assert_eq!(order.texts.len(), 1);
    assert_eq!(order.texts[0].text, "check the tests");
    assert_eq!(order.texts[0].from, "you");
    // The daemon starts no runner of its own for it, and tells it nothing of being a child.
    assert!(!order.loadout.expect("a loadout").guidance.contains("child"));
    // A worker of a person's that is opened after it is the only one in the list.
    node.on({
        let keeper = keeper.clone();
        async move {
            keeper
                .open_worker(CallId::from("worker"), open("planner"))
                .await
        }
    })
    .await
    .expect("opened");
    let rows = node
        .on(async move { keeper.list_workers().await })
        .await
        .expect("listed");
    assert_eq!(rows.len(), 1);
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_names_a_test_home_gives_are_the_workers_names_in_order_and_none_is_used_twice() {
    let mut world = World::new("open-names");
    world.names = std::sync::Arc::new(ScriptedNames(vec!["brisk-copper-moth", "calm-amber-wren"]));
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let mut names = Vec::new();
    for call in ["one", "two", "three"] {
        let keeper = keeper.clone();
        let started = node
            .on(async move {
                keeper
                    .open_worker(CallId::from(call), open("planner"))
                    .await
            })
            .await
            .expect("opened");
        names.push(started.worker.to_string());
    }
    assert_eq!(names[0], "brisk-copper-moth");
    assert_eq!(names[1], "calm-amber-wren");
    assert!(
        !names[2].is_empty() && !names[..2].contains(&names[2]),
        "the names of the script are used up: the daemon makes one up, another than before: {}",
        names[2]
    );
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_that_cannot_be_opened_is_refused_with_its_name() {
    let world = World::new("open-refused");
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let missing = node
        .on({
            let keeper = keeper.clone();
            async move { keeper.open_worker(CallId::from("a"), open("nobody")).await }
        })
        .await;
    assert!(matches!(
        missing,
        Err(PersonFailure::Refused(worker_ports::Refusal::NoSuchRole { ref role, .. })) if role == "nobody"
    ));
    let bold = node
        .on(async move { keeper.open_worker(CallId::from("b"), open("bold")).await })
        .await;
    assert!(
        matches!(bold, Err(PersonFailure::Refused(worker_ports::Refusal::PromptsOff { ref role })) if role == "bold"),
        "{bold:?}"
    );
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_in_use_cannot_be_resumed_and_says_since_when_and_whose_it_is() {
    let world = World::new("resume-busy");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let keeper = node.daemon().keeper();
    let refused = node
        .on({
            let worker = child.clone();
            async move {
                keeper
                    .resume_worker(
                        CallId::from("r"),
                        ResumeWorker {
                            worker: worker.as_str().into(),
                            directory: PathBuf::from("/work"),
                        },
                    )
                    .await
            }
        })
        .await;
    match refused {
        Err(PersonFailure::Refused(worker_ports::Refusal::WorkerInUse {
            worker,
            orchestrator,
            ..
        })) => {
            assert_eq!(worker.as_str(), child);
            assert_eq!(orchestrator.map(|o| o.to_string()), Some(planner));
        }
        other => panic!("{other:?}"),
    }
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_waits_is_over_when_the_run_ends_and_a_stopped_worker_is_resumed_by_a_message()
{
    let world = World::new("stop-wait");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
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
    let waiting = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move { keeper.wait_stopped(worker.as_str().into()).await }
    });
    runner
        .ends(&child, &run, words::domain::Ending::Stopped, 1_000_000)
        .await;
    assert!(
        waiting.await.expect("a task").expect("answered"),
        "the stop is over, not out of time"
    );
    drop(lock);
    quiet(&node).await;
    let rows = keeper.list_workers().await.expect("listed");
    let row = rows
        .iter()
        .find(|r| r.name.as_str() == child)
        .expect("the worker");
    assert_eq!(row.state.kind, StateKind::Stopped);
    // The person writes to it: it is resumed. Anybody else's message would wait.
    let sent = node
        .on({
            let (keeper, worker) = (keeper.clone(), child.clone());
            async move {
                keeper
                    .send(
                        CallId::from("wake"),
                        SendTo {
                            worker: worker.as_str().into(),
                            way: Way::Wake,
                            text: "again".into(),
                        },
                    )
                    .await
            }
        })
        .await
        .expect("sent");
    assert!(sent.resumed);
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_is_not_confirmed_in_time_is_ended_by_force_and_is_then_over() {
    let world = World::new("stop-late");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let _lock = world.take(&child);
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
    let waiting = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move { keeper.wait_stopped(worker.as_str().into()).await }
    });
    world.advance(STOP_WAIT + Duration::from_secs(1));
    // The time passed: the daemon ends the runner and its agent by force, and the run's end, a stop, is on its way. A wait whose
    // time is over gives that end a moment, so a stop that is done is not said to be "not over" for the clock's jump.
    assert!(waiting.await.expect("a task").expect("answered"));
    runner.shutdown().await;
    node.shutdown().await;
}

/// The worker says whether there was a run to stop, from what it holds and not from the list: a stop of a worker with a run that lives
/// is asked for and says so, and a second stop of the same worker finds none.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_says_whether_the_worker_had_a_run_by_what_the_worker_holds() {
    let world = World::new("stop-had-run");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let mut said = Vec::new();
    for call in ["first", "second"] {
        said.push(
            node.on({
                let (keeper, worker) = (keeper.clone(), child.clone());
                async move {
                    keeper
                        .stop_worker(CallId::from(call), worker.as_str().into())
                        .await
                }
            })
            .await
            .expect("answered")
            .had_run,
        );
    }
    assert_eq!(said, [true, false]);
    runner.shutdown().await;
    node.shutdown().await;
}

/// Review 4. `daemon stop --with-agents` stops a child whose restart is due as well as one that lives: it would run again at the daemon's
/// next start otherwise. A worker that is closed meanwhile does not end the loop, and a child opened after the list was read is stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_with_agents_stops_a_child_whose_restart_is_due_and_goes_on_past_a_closed_worker() {
    let world = World::new("stop-due");
    world
        .runners
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let node = world.start().await;
    let (planner, planner_run) = open_terminal(&node, "orchestrator", "planner").await;
    // The orchestrator's run takes the stop that is asked of it, and does not end.
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&planner_run).await;
    let due = open_child(&world, &planner, "c1", "dev").await;
    let closed = open_child(&world, &planner, "c2", "dev").await;
    quiet(&node).await;
    assert!(
        names(&worker_events(&node, &due).await).contains(&"RestartDue".to_owned()),
        "the child's restart is due"
    );
    let keeper = node.daemon().keeper();
    // One worker is closed before the stop of the daemon looks at it.
    node.on({
        let (keeper, worker) = (keeper.clone(), closed.clone());
        async move {
            keeper
                .close_worker(CallId::from("close"), worker.as_str().into())
                .await
        }
    })
    .await
    .expect("closed");
    // The worker of the orchestrator has a run that nobody will end: its stop is overdue when the clock has passed the time for it.
    let stopping = tokio::spawn({
        let keeper = keeper.clone();
        async move { keeper.stop_daemon(CallId::from("daemon"), true).await }
    });
    // Both stops are recorded before the clock moves: the restart (5 s) is due before the overdue stop (10 s), and a clock moved
    // while the spawned stop has not reached the child lets the restart run it again.
    wait_for_event(&node, &due, "WorkerStopped", 1).await;
    wait_for_event(&node, &planner, "StopWished", 1).await;
    world.advance(STOP_WAIT + Duration::from_secs(1));
    let _stopped = stopping
        .await
        .expect("a task")
        .expect("answered, though a worker is closed");
    quiet(&node).await;
    let events = names(&worker_events(&node, &due).await);
    assert!(events.contains(&"WorkerStopped".to_owned()), "{events:?}");
    // Its restart is void: when the time comes nothing is wished again.
    world.advance(Duration::from_secs(3600));
    quiet(&node).await;
    let wished = names(&worker_events(&node, &due).await)
        .iter()
        .filter(|n| *n == "RunWished")
        .count();
    assert_eq!(wished, 1, "no second run is wished for a stopped child");
    runner.shutdown().await;
    node.shutdown().await;
}

/// A restart that falls due between the stop's reading of the list and its stop of the worker: the worker was not running when it was
/// read, and runs when it is stopped. The stop of the daemon waits for that run as for any other; it does not leave it running.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_with_agents_waits_for_a_run_that_a_restart_wished_after_the_list_was_read() {
    let world = World::new("stop-listed");
    world
        .runners
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let node = world.start().await;
    let (planner, planner_run) = open_terminal(&node, "orchestrator", "planner").await;
    // The runs of the orchestrator and of the restart take the stop that is asked of them, and do not end.
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&planner_run).await;
    let due = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    assert!(
        names(&worker_events(&node, &due).await).contains(&"RestartDue".to_owned()),
        "the child's restart is due"
    );
    world
        .runners
        .fail
        .store(false, std::sync::atomic::Ordering::SeqCst);
    world.moments.hold("daemon-stop-listed").expect("held");
    let keeper = node.daemon().keeper();
    let stopping = tokio::spawn({
        let keeper = keeper.clone();
        async move { keeper.stop_daemon(CallId::from("daemon"), true).await }
    });
    // The list is read, and nothing is stopped yet: the restart falls due now.
    world
        .moments
        .wait_held("daemon-stop-listed", 1)
        .expect("reached");
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &due, "RunWished", 2).await;
    runner.listen(&format!("{due}.2")).await;
    world.moments.release("daemon-stop-listed").expect("let go");
    wait_for_event(&node, &due, "StopWished", 1).await;
    wait_for_event(&node, &planner, "StopWished", 1).await;
    world.advance(STOP_WAIT + Duration::from_secs(1));
    let stopped = stopping.await.expect("a task").expect("answered");
    assert_eq!(
        stopped.ended + stopped.running,
        2,
        "the child's new run and the orchestrator's were both waited for: {stopped:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// Review of 28 December, finding 8. A second clear of a worker whose run is being cleared says that the run is there (it ends with its
/// turn), not that the worker "has no run".
#[tokio::test(flavor = "multi_thread")]
async fn a_second_clear_of_a_run_that_is_being_cleared_still_says_that_it_has_a_run() {
    let world = World::new("clear-twice");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let mut said = Vec::new();
    for call in ["first", "second"] {
        said.push(
            node.on({
                let (keeper, worker) = (keeper.clone(), child.clone());
                async move {
                    keeper
                        .clear_worker(CallId::from(call), worker.as_str().into())
                        .await
                }
            })
            .await
            .expect("answered")
            .had_run,
        );
    }
    assert_eq!(said, [true, true]);
    runner.shutdown().await;
    node.shutdown().await;
}

/// Review of 28 December, finding 5. A worker that is already stopping (its stop is recorded, its agent still takes its grace to end) is
/// waited for and counted by `daemon stop --with-agents`: it is not "none runs", with the daemon gone and the one that would end it by
/// force with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_with_agents_waits_for_a_worker_that_is_already_stopping() {
    let world = World::new("stop-stopping");
    let node = world.start().await;
    let (planner, planner_run) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    runner.listen(&planner_run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    // The child's stop is recorded; its runner does not end it.
    node.on({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move {
            keeper
                .stop_worker(CallId::from("stop"), worker.as_str().into())
                .await
        }
    })
    .await
    .expect("stopped");
    wait_for_event(&node, &child, "WorkerStopped", 1).await;
    let stopping = tokio::spawn({
        let keeper = keeper.clone();
        async move { keeper.stop_daemon(CallId::from("daemon"), true).await }
    });
    wait_for_event(&node, &planner, "StopWished", 1).await;
    world.advance(STOP_WAIT + Duration::from_secs(1));
    let stopped = stopping.await.expect("a task").expect("answered");
    assert_eq!(
        stopped.ended + stopped.running,
        2,
        "the child that was stopping was waited for and counted with the orchestrator: {stopped:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_of_a_persons_run_leaves_nothing_in_the_inbox_and_the_message_goes_to_the_run_she_starts(
) {
    let world = World::new("inbox");
    let node = world.start().await;
    let (person_worker, run) = open_terminal(&node, "own", "planner").await;
    let (boss, boss_run) = open_terminal(&node, "boss", "planner").await;
    let boss_door = world.asks(&boss).await;
    let mut runner = Runner::start(&world, "runner.db").await;
    // The runs are served: a message to a run that nobody serves WAITS (angzarr d6363c09), and nothing is quiet while it does.
    runner.listen(&run).await;
    runner.listen(&boss_run).await;
    let _lock = world.take(&person_worker);
    runner.connected(&person_worker, &run, pid()).await;
    quiet(&node).await;
    // An orchestrator writes to the person's worker; the agent was given it, and the run is killed before any turn answered.
    boss_door
        .send_message(
            "m1".to_owned(),
            SendMessage {
                to: person_worker.clone(),
                text: "check the tests".to_owned(),
                way: 1,
            },
        )
        .await
        .expect("sent");
    let told = runner
        .worker()
        .record_handed_over(daemon_app::shop::root(&person_worker))
        .run(&run)
        .message(daemon_app::core::agent_call(&boss, "m1"))
        .send("handed", LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
    runner
        .ends(
            &person_worker,
            &run,
            words::domain::Ending::Killed,
            1_000_000,
        )
        .await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    // "Can't say is deliver": nothing is perhaps lost, so the inbox is empty and nobody is told; the message waits for the run that she
    // starts, which asks its conversation and gives it again when that does not hold it.
    let list = node
        .on({
            let keeper = keeper.clone();
            async move { keeper.list_inbox(false).await.expect("the inbox") }
        })
        .await;
    assert!(list.is_empty(), "{list:?}");
    node.on({
        let (keeper, worker) = (keeper.clone(), person_worker.clone());
        async move {
            keeper
                .resume_worker(
                    CallId::from("resume"),
                    ResumeWorker {
                        worker: worker.as_str().into(),
                        directory: PathBuf::from("/work"),
                    },
                )
                .await
        }
    })
    .await
    .expect("resumed");
    quiet(&node).await;
    let events = worker_events(&node, &person_worker).await;
    let again: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::RunWished(w) => Some(w.again.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(
        again,
        [daemon_app::core::agent_call(&boss, "m1").to_string()],
        "the run she starts is given what the run before was handed, to ask its conversation of"
    );
    assert!(!events
        .iter()
        .any(|e| matches!(e, worker::domain::WorkerEvent::MessageMaybeLost(_))));
    runner.shutdown().await;
    node.shutdown().await;
}

/// Review of 28 December, suspicion 11 (RUN-FEED-003), with the daemon: a person's worker whose run ended before the daemon was told that
/// its agent had been handed a message. The hand-over comes late, with run 2 wished: it changes nothing (run 2 asks its conversation and
/// gives the message when it does not hold it): nothing is in her inbox and the agent that sent it is told nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_hand_over_that_is_told_after_its_run_ended_changes_nothing() {
    let world = World::new("inbox-late");
    let node = world.start().await;
    let (person_worker, run) = open_terminal(&node, "own", "planner").await;
    let (boss, boss_run) = open_terminal(&node, "boss", "planner").await;
    let boss_door = world.asks(&boss).await;
    let mut runner = Runner::start(&world, "runner.db").await;
    // The runs are served: a message to a run that nobody serves WAITS (angzarr d6363c09), and nothing is quiet while it does.
    runner.listen(&run).await;
    runner.listen(&boss_run).await;
    let _lock = world.take(&person_worker);
    runner.connected(&person_worker, &run, pid()).await;
    quiet(&node).await;
    boss_door
        .send_message(
            "m1".to_owned(),
            SendMessage {
                to: person_worker.clone(),
                text: "check the tests".to_owned(),
                way: 1,
            },
        )
        .await
        .expect("sent");
    runner
        .ends(
            &person_worker,
            &run,
            words::domain::Ending::Killed,
            1_000_000,
        )
        .await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    node.on({
        let (keeper, worker) = (keeper.clone(), person_worker.clone());
        async move {
            keeper
                .resume_worker(
                    CallId::from("resume"),
                    ResumeWorker {
                        worker: worker.as_str().into(),
                        directory: PathBuf::from("/work"),
                    },
                )
                .await
        }
    })
    .await
    .expect("resumed");
    quiet(&node).await;
    let told = runner
        .worker()
        .record_handed_over(daemon_app::shop::root(&person_worker))
        .run(&run)
        .message(daemon_app::core::agent_call(&boss, "m1"))
        .send("handed", LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
    quiet(&node).await;
    let list = node
        .on({
            let keeper = keeper.clone();
            async move { keeper.list_inbox(false).await.expect("the inbox") }
        })
        .await;
    assert!(list.is_empty(), "{list:?}");
    let notices: Vec<String> = worker_events(&node, &boss)
        .await
        .into_iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::MessageAccepted(m) => Some(m.text.text),
            _ => None,
        })
        .collect();
    assert!(
        !notices
            .iter()
            .any(|t| t.contains("may have lost your message")),
        "the sender is told nothing: {notices:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// Review of 28 December (second round), finding 6: run 2 was given the message already, and the late hand-over of run 1 comes after.
/// Nothing is told of it: not to the person, not to the sender (a repeat is known by its id).
#[tokio::test(flavor = "multi_thread")]
async fn a_late_hand_over_of_a_message_that_the_next_run_was_given_tells_its_sender_nothing() {
    let world = World::new("inbox-late-twice");
    let node = world.start().await;
    let (person_worker, run) = open_terminal(&node, "own", "planner").await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let boss_door = world.asks(&boss).await;
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&person_worker);
    runner.connected(&person_worker, &run, pid()).await;
    quiet(&node).await;
    boss_door
        .send_message(
            "m1".to_owned(),
            SendMessage {
                to: person_worker.clone(),
                text: "check the tests".to_owned(),
                way: 1,
            },
        )
        .await
        .expect("sent");
    runner
        .ends(
            &person_worker,
            &run,
            words::domain::Ending::Killed,
            1_000_000,
        )
        .await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    node.on({
        let (keeper, worker) = (keeper.clone(), person_worker.clone());
        async move {
            keeper
                .resume_worker(
                    CallId::from("resume"),
                    ResumeWorker {
                        worker: worker.as_str().into(),
                        directory: PathBuf::from("/work"),
                    },
                )
                .await
        }
    })
    .await
    .expect("resumed");
    quiet(&node).await;
    let run2 = format!("{person_worker}.2");
    runner.connected(&person_worker, &run2, pid()).await;
    let id = daemon_app::core::agent_call(&boss, "m1");
    for (call, run) in [("handed-2", &run2), ("handed-1", &run)] {
        let told = runner
            .worker()
            .record_handed_over(daemon_app::shop::root(&person_worker))
            .run(run)
            .message(&id)
            .send(call, LIMIT)
            .await;
        assert!(told.is_ok(), "{told:?}");
    }
    quiet(&node).await;
    let events = worker_events(&node, &person_worker).await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, worker::domain::WorkerEvent::MessageMaybeLost(_))),
        "nothing is told of it: {:?}",
        names(&events)
    );
    let notices: Vec<String> = worker_events(&node, &boss)
        .await
        .into_iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::MessageAccepted(m) => Some(m.text.text),
            _ => None,
        })
        .collect();
    assert!(
        !notices
            .iter()
            .any(|t| t.contains("may have lost your message")),
        "the sender is not advised to send it again: {notices:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_turn_is_in_the_transcript_with_the_messages_it_answered() {
    let world = World::new("transcript");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let task_id = daemon_app::core::agent_call(&boss, "c1");
    let task_id = task_id.as_str();
    let told = runner
        .worker()
        .record_handed_over(daemon_app::shop::root(&child))
        .run(&run)
        .message(task_id)
        .send("h", LIMIT)
        .await;
    assert!(told.is_ok());
    let told = runner
        .worker()
        .record_turn_done(daemon_app::shop::root(&child))
        .run(&run)
        .messages(vec![task_id.to_owned()])
        .how(words::domain::TurnEnd::Answered)
        .text("all green")
        .turn(1)
        .pieces(0)
        .send("t", LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let turns = keeper
        .transcript(child.as_str().into())
        .await
        .expect("a transcript");
    assert!(!turns.behind);
    let turns = turns.turns;
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].text, "all green");
    assert_eq!(turns[0].messages[0].text, "check the tests");
    assert_eq!(
        turns[0].messages[0].from.as_ref().map(ToString::to_string),
        Some(boss)
    );
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_runner_is_given_the_loadout_the_conversation_and_the_texts_and_none_is_marked() {
    let world = World::new("what-to-start");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    let asks = world.asks(&child).await;
    let ToStart::Order(order) = asks
        .what_to_start(WhatToStart { run: run.clone() })
        .await
        .expect("an order")
    else {
        panic!("nothing to start")
    };
    let loadout = order.loadout.expect("a loadout");
    assert!(
        loadout.guidance.ends_with("be the dev"),
        "{}",
        loadout.guidance
    );
    assert!(loadout.prompts_on);
    assert_eq!(order.texts.len(), 1);
    assert_eq!(order.texts[0].text, "check the tests");
    assert!(!order.texts[0].retry);
    // The run was handed the task and was cut off in its turn: the next run is given it again, the same text under the same id.
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    let told = runner
        .worker()
        .record_handed_over(daemon_app::shop::root(&child))
        .run(&run)
        .message(daemon_app::core::agent_call(&boss, "c1"))
        .send("h", LIMIT)
        .await;
    assert!(told.is_ok());
    drop(lock);
    wait_for_event(&node, &child, "RunEnded", 1).await;
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &child, "RunWished", 2).await;
    // The next run's runner has a key of its own: the first run's ended with it.
    let asks = world.asks_run(&child, &format!("{child}.2")).await;
    let ToStart::Order(next) = asks
        .what_to_start(WhatToStart {
            run: format!("{child}.2"),
        })
        .await
        .expect("an order")
    else {
        panic!("nothing to start")
    };
    assert_eq!(next.texts.len(), 1);
    assert_eq!(
        next.texts[0].id, order.texts[0].id,
        "given again after a crash, by the same id"
    );
    assert!(!next.texts[0].retry, "and no mark says so");
    // The first run is not the worker's any more (it asks by its own key: a key is of one run, and asks of no other).
    let old = world
        .asks_run(&child, &run)
        .await
        .what_to_start(WhatToStart { run })
        .await
        .expect("an answer");
    assert!(matches!(old, ToStart::Nothing(_)));
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_stops_and_closes_its_own_children_and_nobody_elses() {
    let world = World::new("own-children");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let (other, _) = open_terminal(&node, "other", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&format!("{child}.1")).await;
    let mine = world.asks(&boss).await;
    let theirs = world.asks(&other).await;
    let refused = theirs
        .stop_child(
            "s1".to_owned(),
            StopChild {
                worker: child.clone(),
            },
        )
        .await;
    assert!(
        matches!(
            refused,
            Err(AskError::Refused(Refusal::NotYourChild { .. }))
        ),
        "{refused:?}"
    );
    let refused = theirs
        .close_child(
            "c-1".to_owned(),
            CloseChild {
                worker: child.clone(),
                with_children: false,
            },
        )
        .await;
    assert!(matches!(
        refused,
        Err(AskError::Refused(Refusal::NotYourChild { .. }))
    ));
    mine.stop_child(
        "s2".to_owned(),
        StopChild {
            worker: child.clone(),
        },
    )
    .await
    .expect("its own child");
    let workers = mine.list_workers().await.expect("a list");
    assert_eq!(workers.workers.len(), 3);
    runner.shutdown().await;
    node.shutdown().await;
}

/// Review of 28 December (second round), finding 8: the agent that closes a child with an uncommitted worktree is told where it is kept.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_that_closes_a_child_is_told_where_its_worktree_is_kept() {
    let world = World::new("close-tells-kept");
    world
        .trees
        .unsaved
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    // No run lives: its runner never connected and exits, so that the close is final at once.
    world.runners.exit(&format!("{child}.1"));
    wait_for_event(&node, &child, "RunEnded", 1).await;
    let mine = world.asks(&boss).await;
    let closed = mine
        .close_child(
            "close-1".to_owned(),
            CloseChild {
                worker: child.clone(),
                with_children: false,
            },
        )
        .await
        .expect("closed");
    assert_eq!(closed.kept.len(), 1, "{closed:?}");
    assert_eq!(closed.kept[0].worker, child);
    assert!(
        closed.kept[0].folder.ends_with(&child),
        "the folder is named: {closed:?}"
    );
    node.shutdown().await;
}

/// Review of 28 December (second round), finding 11: the runner of an earlier run holds the worker's lock a moment longer, and its record
/// is not opened in the daemon's form (and so not brought forward) while that lock is held; which run's runner holds it is not known,
/// so no record of the worker is.
#[tokio::test(flavor = "multi_thread")]
async fn no_record_of_a_worker_is_brought_forward_while_a_runner_holds_the_workers_lock() {
    let world = World::new("record-lock");
    let node = world.start().await;
    let (person_worker, run) = open_terminal(&node, "own", "planner").await;
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&person_worker);
    runner.connected(&person_worker, &run, pid()).await;
    quiet(&node).await;
    runner
        .ends(
            &person_worker,
            &run,
            words::domain::Ending::Killed,
            1_000_000,
        )
        .await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    node.on({
        let (keeper, worker) = (keeper.clone(), person_worker.clone());
        async move {
            keeper
                .resume_worker(
                    CallId::from("resume"),
                    ResumeWorker {
                        worker: worker.as_str().into(),
                        directory: PathBuf::from("/work"),
                    },
                )
                .await
        }
    })
    .await
    .expect("resumed");
    quiet(&node).await;
    // Run 1 is not the latest, and its runner still holds the lock: its record is in an older form, and is left alone.
    keeper
        .transcript(person_worker.as_str().into())
        .await
        .expect("a transcript");
    let asked = world.records.asked();
    assert!(
        asked.contains(&(run.clone(), worker_ports::Runner::Lives)),
        "the record of run 1 is not opened under its runner: {asked:?}"
    );
    drop(lock);
    keeper
        .transcript(person_worker.as_str().into())
        .await
        .expect("a transcript");
    let asked = world.records.asked();
    assert!(
        asked.contains(&(run.clone(), worker_ports::Runner::Gone)),
        "with the lock free it is the daemon's to read: {asked:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// A child whose worker is refused after its worktree was made leaves no worktree behind, and the repeat of the request makes no
/// second.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_is_refused_after_its_worktree_was_made_leaves_none_and_a_repeat_makes_no_second(
) {
    let world = World::new("tree-cleanup");
    // The role says that its prompts are on, though they are off: the worker refuses it, and only after the tree was made.
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    world
        .config
        .claim_prompts_on
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let asks = world.asks(&boss).await;
    let ask = || OpenChild {
        role: "bold".to_owned(),
        task: "x".to_owned(),
        directory: String::new(),
    };
    for _ in 0..2 {
        let refused = asks.open_child("same-call".to_owned(), ask()).await;
        assert!(
            matches!(refused, Err(AskError::Refused(Refusal::PromptsOff { .. }))),
            "{refused:?}"
        );
    }
    assert_eq!(world.trees.made().len(), 1, "one tree for the one call");
    // The tree that was made goes again. The repeat is answered by the daemon's own rule of the call (no second tree is made), and finds
    // the tree gone: what is closed is that one tree, however often the daemon looks at it.
    let closed: std::collections::BTreeSet<String> = world.trees.closed().into_iter().collect();
    assert_eq!(
        closed.len(),
        1,
        "the tree that was made goes again: {:?}",
        world.trees.closed()
    );
    assert_eq!(closed, world.trees.made().into_iter().collect());
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_left_out_of_a_childs_tree_is_told_to_its_orchestrator_in_the_answer_of_its_tool()
{
    let world = World::new("left-out");
    world
        .trees
        .left_out
        .lock()
        .unwrap()
        .push("src/new.rs".to_owned());
    let node = world.start().await;
    let (boss, boss_run) = open_terminal(&node, "boss", "planner").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&boss_run).await;
    let answer = world
        .asks(&boss)
        .await
        .open_child(
            "c1".to_owned(),
            OpenChild {
                role: "dev".to_owned(),
                task: "check the tests".to_owned(),
                directory: String::new(),
            },
        )
        .await
        .expect("the child opens");
    quiet(&node).await;
    assert!(
        answer.notes.iter().any(|n| n.contains("src/new.rs")),
        "{:?}",
        answer.notes
    );
    // It is the answer and no message: the orchestrator's turn is not asked for.
    let events = worker_events(&node, &boss).await;
    let messaged = events.iter().any(|e| {
        matches!(e, worker::domain::WorkerEvent::MessageAccepted(m) if m.text.from == "ctxloom")
    });
    assert!(!messaged, "{:?}", names(&events));
    runner.shutdown().await;
    node.shutdown().await;
}

fn unknown<T: std::fmt::Debug>(answer: Result<T, PersonFailure>) -> bool {
    matches!(
        answer,
        Err(PersonFailure::Refused(
            worker_ports::Refusal::NoSuchWorker { .. }
        ))
    )
}

#[allow(
    clippy::too_many_lines,
    reason = "one test for each way to name a worker: every one of them is refused"
)]
#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_request_is_an_unknown_worker_to_every_command_and_agent_but_its_record_is_read_by_its_run(
) {
    let world = World::new("one-off-hidden");
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let started = node
        .on({
            let keeper = keeper.clone();
            async move {
                keeper
                    .open_worker(
                        CallId::from("req"),
                        OpenWorker {
                            one_off: Some("check the tests".to_owned()),
                            degraded: false,
                            title: None,
                            ..open("planner")
                        },
                    )
                    .await
            }
        })
        .await
        .expect("opened");
    let hidden = started.worker.clone();
    let run = started.run.to_string();
    let mine = world.asks(&boss).await;
    let sent = mine
        .send_message(
            "m1".to_owned(),
            SendMessage {
                to: hidden.to_string(),
                text: "hello".to_owned(),
                way: 1,
            },
        )
        .await;
    assert!(
        matches!(sent, Err(AskError::Refused(Refusal::NoSuchWorker { .. }))),
        "{sent:?}"
    );
    for stop in [true, false] {
        let answer = mine
            .stop_child(
                "s".to_owned(),
                StopChild {
                    worker: hidden.to_string(),
                },
            )
            .await;
        let closed = mine
            .close_child(
                "c".to_owned(),
                CloseChild {
                    worker: hidden.to_string(),
                    with_children: false,
                },
            )
            .await;
        assert!(
            matches!(answer, Err(AskError::Refused(Refusal::NoSuchWorker { .. }))),
            "{stop} {answer:?}"
        );
        assert!(
            matches!(closed, Err(AskError::Refused(Refusal::NoSuchWorker { .. }))),
            "{closed:?}"
        );
    }
    let listed = mine.list_workers().await.expect("listed");
    assert!(
        listed
            .workers
            .iter()
            .all(|worker| worker.name != hidden.as_str()),
        "{listed:?}"
    );
    let (k, h) = (keeper.clone(), hidden.clone());
    let person = node
        .on(async move {
            (
                k.send(
                    CallId::from("p1"),
                    SendTo {
                        worker: h.clone(),
                        way: Way::Wake,
                        text: "hello".into(),
                    },
                )
                .await
                .map(|_| ()),
                k.stop_worker(CallId::from("p2"), h.clone())
                    .await
                    .map(|_| ()),
                k.close_worker(CallId::from("p3"), h.clone())
                    .await
                    .map(|_| ()),
                k.resume_worker(
                    CallId::from("p4"),
                    ResumeWorker {
                        worker: h.clone(),
                        directory: PathBuf::from("/work"),
                    },
                )
                .await
                .map(|_| ()),
                k.show_worker(h.clone()).await.map(|_| ()),
                k.transcript(h.clone()).await.map(|_| ()),
                k.wait_stopped(h).await.map(|_| ()),
            )
        })
        .await;
    assert!(unknown(person.0), "send");
    assert!(unknown(person.1), "stop");
    assert!(unknown(person.2), "close");
    assert!(unknown(person.3), "resume");
    assert!(unknown(person.4), "show");
    assert!(unknown(person.5), "transcript by the hidden name");
    assert!(unknown(person.6), "wait");
    // The record is read by the run's name.
    let by_run = node
        .on({
            let keeper = keeper.clone();
            async move {
                keeper
                    .transcript(worker_ports::WorkerName::from(run.as_str()))
                    .await
            }
        })
        .await;
    assert!(by_run.is_ok(), "{by_run:?}");
    node.shutdown().await;
}

/// RUN-PLACE-002, the order forced: a runner that lives has kept a finished turn and is running another, and the daemon reads the
/// transcript before the runner tells it, and again after. The finished turn is shown once each time, and the turn that runs is never
/// shown as a cut one.
#[tokio::test(flavor = "multi_thread")]
async fn a_living_runners_finished_turn_is_shown_once_also_after_it_told_it_and_its_running_turn_is_not_cut(
) {
    use run::domain::{TextWritten, TurnEnded, TurnStarted};
    let world = World::new("transcript-live");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let task_id = daemon_app::core::agent_call(&boss, "c1");
    let task_id = task_id.as_str();
    let told = runner
        .worker()
        .record_handed_over(daemon_app::shop::root(&child))
        .run(&run)
        .message(task_id)
        .send("h", LIMIT)
        .await;
    assert!(told.is_ok());
    // What the runner kept while the daemon was away: turn 1 ended, turn 2 runs.
    world.records.hold(vec![
        TurnStarted {
            messages: vec![task_id.to_owned()],
        }
        .into(),
        TextWritten {
            turn: 1,
            offset: 0,
            text: "all green".to_owned(),
        }
        .into(),
        TurnEnded {
            messages: vec![task_id.to_owned()],
            how: words::domain::TurnEnd::Answered,
            text: "all green".to_owned(),
            turn: 1,
            pieces: 0,
            goes_on: false,
        }
        .into(),
        TurnStarted {
            messages: Vec::new(),
        }
        .into(),
        TextWritten {
            turn: 2,
            offset: 0,
            text: "half of it".to_owned(),
        }
        .into(),
    ]);
    let keeper = node.daemon().keeper();
    let before = keeper
        .transcript(child.as_str().into())
        .await
        .expect("a transcript");
    assert_eq!(
        before
            .turns
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>(),
        ["all green"],
        "the kept turn, and no cut turn for the one that runs"
    );
    // The runner tells it again.
    let told = runner
        .worker()
        .record_turn_done(daemon_app::shop::root(&child))
        .run(&run)
        .messages(vec![task_id.to_owned()])
        .how(words::domain::TurnEnd::Answered)
        .text("all green")
        .turn(1)
        .pieces(0)
        .send("t", LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
    quiet(&node).await;
    let after = keeper
        .transcript(child.as_str().into())
        .await
        .expect("a transcript");
    assert_eq!(
        after
            .turns
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>(),
        ["all green"],
        "shown once, not twice, and the running turn is no cut one"
    );
    assert!(after.turns.iter().all(|t| !t.cut));
    behind_is_told(&world, &keeper, &child, &after.turns).await;
    runner.shutdown().await;
    node.shutdown().await;
}

/// The runner that lives keeps its record in an older form than this daemon reads without bringing it forward: the daemon does not
/// open it, shows what it has, and says that the newest turns are told later. Said only then.
async fn behind_is_told(
    world: &World,
    keeper: &std::sync::Arc<impl worker_ports::PersonKeeper + ?Sized>,
    worker: &str,
    shown: &[worker_ports::Turn],
) {
    world.records.behind(true);
    let behind = keeper
        .transcript(worker.into())
        .await
        .expect("a transcript");
    assert!(behind.behind, "the person is told");
    assert_eq!(behind.turns, shown, "what the daemon has is shown");
    world.records.behind(false);
    let again = keeper
        .transcript(worker.into())
        .await
        .expect("a transcript");
    assert!(!again.behind);
    // A record that cannot be read is told the same way: it is not a record of nothing (review of 28 December, second round, finding 9).
    world.records.unreadable(true);
    let unread = keeper
        .transcript(worker.into())
        .await
        .expect("a transcript");
    assert!(
        unread.behind,
        "the person is told that turns may be missing"
    );
    assert_eq!(unread.turns, shown, "what the daemon has is shown");
    world.records.unreadable(false);
    let again = keeper
        .transcript(worker.into())
        .await
        .expect("a transcript");
    assert!(!again.behind);
}

/// A worker of the role "bold" (its prompts are off) that was opened while the setting allowed that, and whose run has ended: what a
/// resume is asked of. The role and the setting may then change, which the stored loadout does not follow.
async fn an_ended_bold_worker(world: &World, node: &Node) -> (String, Runner, impl Sized) {
    world
        .config
        .allow_prompts_off
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (worker, run) = open_terminal(node, "own", "bold").await;
    let runner = Runner::start(world, "runner.db").await;
    let lock = world.take(&worker);
    runner.connected(&worker, &run, pid()).await;
    quiet(node).await;
    runner
        .ends(&worker, &run, words::domain::Ending::Killed, 1_000_000)
        .await;
    quiet(node).await;
    (worker, runner, lock)
}

async fn resumed(node: &Node, worker: &str) -> worker_ports::Reply<worker_ports::Started> {
    let keeper = node.daemon().keeper();
    let worker = worker.to_owned();
    node.on(async move {
        keeper
            .resume_worker(
                CallId::from("resume"),
                ResumeWorker {
                    worker: worker.as_str().into(),
                    directory: PathBuf::from("/work"),
                },
            )
            .await
    })
    .await
}

/// A worker that was opened with its prompts off runs its stored settings when it is resumed, so a setting that has been turned off since
/// refuses the resume as it refuses an opening, whatever the role says now.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_stored_with_its_prompts_off_is_not_resumed_when_the_setting_is_off_now() {
    let world = World::new("resume-off-setting");
    let node = world.start().await;
    let (worker, runner, _lock) = an_ended_bold_worker(&world, &node).await;
    world
        .config
        .allow_prompts_off
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let refused = resumed(&node, &worker).await;
    assert!(
        matches!(refused, Err(PersonFailure::Refused(worker_ports::Refusal::PromptsOff { ref role })) if role == "bold"),
        "{refused:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// The role was edited to ask after the worker was opened: what runs on a resume is the stored loadout, so the answer says that its prompts
/// are off, as the order does.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_speaks_of_the_stored_settings_that_will_run_and_not_of_the_edited_role() {
    let world = World::new("resume-edited-role");
    let node = world.start().await;
    let (worker, runner, _lock) = an_ended_bold_worker(&world, &node).await;
    world
        .config
        .claim_prompts_on
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let started = resumed(&node, &worker).await.expect("resumed");
    assert!(
        started.prompts_off,
        "the stored settings leave the prompts off"
    );
    runner.shutdown().await;
    node.shutdown().await;
}
