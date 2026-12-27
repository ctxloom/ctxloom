//! Both doors to the daemon: the person's (`PersonKeeper`) and the runner's (the requests over the bus). Who sends is set by the
//! daemon from the door, a request that changes something is done once under its id, and a refusal is typed.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use common::*;
use run::domain::RunRoot;
use runner_wire::wire::{CloseChild, OpenChild, SendMessage, StopChild, WhatToStart};
use runner_wire::{AskError, Refusal, RunnerAsks as _, ToStart};
use runner_wire_nats::NatsAsks;
use seat_ports::{
    CallId, OpenSeat, PersonFailure, PersonKeeper as _, ResumeSeat, SendTo, StateKind, Way,
};
use seat_rules::run_root;

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

fn open(role: &str) -> OpenSeat {
    OpenSeat {
        role: role.to_owned(),
        title: Some("lid".to_owned()),
        directory: PathBuf::from("/work/project"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seat_that_was_opened_is_in_the_list_at_once_and_a_repeat_of_the_call_opens_no_second() {
    let world = World::new("open-list");
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let first = node
        .on({
            let keeper = keeper.clone();
            async move { keeper.open_seat(CallId::from("one"), open("planner")).await }
        })
        .await
        .expect("opened");
    let again = node
        .on({
            let keeper = keeper.clone();
            async move { keeper.open_seat(CallId::from("one"), open("planner")).await }
        })
        .await
        .expect("opened");
    assert_eq!(first.seat, again.seat, "the same call is the same seat");
    assert_eq!(first.run.to_string(), format!("{}.1", first.seat));
    let rows = node
        .on(async move { keeper.list_seats().await })
        .await
        .expect("listed");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title.as_deref(), Some("lid"));
    assert_eq!(rows[0].state.kind, StateKind::Starting);
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_names_a_test_home_gives_are_the_seats_names_in_order_and_none_is_used_twice() {
    let mut world = World::new("open-names");
    world.names = std::sync::Arc::new(ScriptedNames(vec!["brisk-copper-moth", "calm-amber-wren"]));
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let mut names = Vec::new();
    for call in ["one", "two", "three"] {
        let keeper = keeper.clone();
        let started = node
            .on(async move { keeper.open_seat(CallId::from(call), open("planner")).await })
            .await
            .expect("opened");
        names.push(started.seat.to_string());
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
            async move { keeper.open_seat(CallId::from("a"), open("nobody")).await }
        })
        .await;
    assert!(matches!(
        missing,
        Err(PersonFailure::Refused(seat_ports::Refusal::NoSuchRole { ref role, .. })) if role == "nobody"
    ));
    let bold = node
        .on(async move { keeper.open_seat(CallId::from("b"), open("bold")).await })
        .await;
    assert!(
        matches!(bold, Err(PersonFailure::Refused(seat_ports::Refusal::PromptsOff { ref role })) if role == "bold"),
        "{bold:?}"
    );
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seat_in_use_cannot_be_resumed_and_says_since_when_and_whose_it_is() {
    let world = World::new("resume-busy");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let keeper = node.daemon().keeper();
    let refused = node
        .on({
            let seat = child.clone();
            async move {
                keeper
                    .resume_seat(
                        CallId::from("r"),
                        ResumeSeat {
                            seat: seat.as_str().into(),
                            directory: PathBuf::from("/work"),
                        },
                    )
                    .await
            }
        })
        .await;
    match refused {
        Err(PersonFailure::Refused(seat_ports::Refusal::SeatInUse {
            seat, orchestrator, ..
        })) => {
            assert_eq!(seat.as_str(), child);
            assert_eq!(orchestrator.map(|o| o.to_string()), Some(planner));
        }
        other => panic!("{other:?}"),
    }
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_waits_is_over_when_the_run_ends_and_a_stopped_seat_is_resumed_by_a_message() {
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
        let (keeper, seat) = (keeper.clone(), child.clone());
        async move {
            keeper
                .stop_seat(CallId::from("stop"), seat.as_str().into())
                .await
        }
    })
    .await
    .expect("asked");
    let waiting = tokio::spawn({
        let (keeper, seat) = (keeper.clone(), child.clone());
        async move { keeper.wait_stopped(seat.as_str().into()).await }
    });
    runner
        .ends(&child, &run, seat::words::Ending::Stopped, 1_000_000)
        .await;
    assert!(
        waiting.await.expect("a task").expect("answered"),
        "the stop is over, not out of time"
    );
    drop(lock);
    quiet(&node).await;
    let rows = keeper.list_seats().await.expect("listed");
    let row = rows
        .iter()
        .find(|r| r.name.as_str() == child)
        .expect("the seat");
    assert_eq!(row.state.kind, StateKind::Stopped);
    // The person writes to it: it is resumed. Anybody else's message would wait.
    let sent = node
        .on({
            let (keeper, seat) = (keeper.clone(), child.clone());
            async move {
                keeper
                    .send(
                        CallId::from("wake"),
                        SendTo {
                            seat: seat.as_str().into(),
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
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    node.on({
        let (keeper, seat) = (keeper.clone(), child.clone());
        async move {
            keeper
                .stop_seat(CallId::from("stop"), seat.as_str().into())
                .await
        }
    })
    .await
    .expect("asked");
    let waiting = tokio::spawn({
        let (keeper, seat) = (keeper.clone(), child.clone());
        async move { keeper.wait_stopped(seat.as_str().into()).await }
    });
    world.advance(STOP_WAIT + Duration::from_secs(1));
    // The time passed: the daemon ends the runner and its agent by force, and the run's end, a stop, is on its way. A wait whose
    // time is over gives that end a moment, so a stop that is done is not said to be "not over" for the clock's jump.
    assert!(waiting.await.expect("a task").expect("answered"));
    runner.shutdown().await;
    node.shutdown().await;
}

/// The seat says whether there was a run to stop, from what it holds and not from the list: a stop of a seat with a run that lives
/// is asked for and says so, and a second stop of the same seat finds none.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_says_whether_the_seat_had_a_run_by_what_the_seat_holds() {
    let world = World::new("stop-had-run");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let mut said = Vec::new();
    for call in ["first", "second"] {
        said.push(
            node.on({
                let (keeper, seat) = (keeper.clone(), child.clone());
                async move {
                    keeper
                        .stop_seat(CallId::from(call), seat.as_str().into())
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
/// next start otherwise. A seat that is closed meanwhile does not end the loop, and a child opened after the list was read is stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_with_agents_stops_a_child_whose_restart_is_due_and_goes_on_past_a_closed_seat() {
    let world = World::new("stop-due");
    world
        .runners
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let due = open_child(&world, &planner, "c1", "dev").await;
    let closed = open_child(&world, &planner, "c2", "dev").await;
    quiet(&node).await;
    assert!(
        names(&seat_events(&node, &due).await).contains(&"RestartDue".to_owned()),
        "the child's restart is due"
    );
    let keeper = node.daemon().keeper();
    // One seat is closed before the stop of the daemon looks at it.
    node.on({
        let (keeper, seat) = (keeper.clone(), closed.clone());
        async move {
            keeper
                .close_seat(CallId::from("close"), seat.as_str().into())
                .await
        }
    })
    .await
    .expect("closed");
    // The seat of the orchestrator has a run that nobody will end: its stop is overdue when the clock has passed the time for it.
    let stopping = tokio::spawn({
        let keeper = keeper.clone();
        async move { keeper.stop_daemon(CallId::from("daemon"), true).await }
    });
    quiet(&node).await;
    world.advance(STOP_WAIT + Duration::from_secs(1));
    let _stopped = stopping
        .await
        .expect("a task")
        .expect("answered, though a seat is closed");
    quiet(&node).await;
    let events = names(&seat_events(&node, &due).await);
    assert!(events.contains(&"SeatStopped".to_owned()), "{events:?}");
    // Its restart is void: when the time comes nothing is wished again.
    world.advance(Duration::from_secs(3600));
    quiet(&node).await;
    let wished = names(&seat_events(&node, &due).await)
        .iter()
        .filter(|n| *n == "RunWished")
        .count();
    assert_eq!(wished, 1, "no second run is wished for a stopped child");
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_transcript_the_inbox_and_the_resend_of_what_may_have_been_lost() {
    let world = World::new("inbox");
    let node = world.start().await;
    let (person_seat, run) = open_terminal(&node, "own", "planner").await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let boss_door = NatsAsks::new(world.nats().client().await, &boss);
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&person_seat);
    runner.connected(&person_seat, &run, pid()).await;
    quiet(&node).await;
    // An orchestrator writes to the person's seat; the agent was given it, and the run is killed before any turn answered.
    boss_door
        .send_message(
            "m1".to_owned(),
            SendMessage {
                to: person_seat.clone(),
                text: "check the tests".to_owned(),
                way: 1,
            },
        )
        .await
        .expect("sent");
    let told = runner
        .seat()
        .record_handed_over(daemon_app::shop::root(&person_seat))
        .run(&run)
        .message(daemon_app::core::agent_call(&boss, "m1"))
        .send("handed", LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
    runner
        .ends(&person_seat, &run, seat::words::Ending::Killed, 1_000_000)
        .await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let (list, entry) = node
        .on({
            let keeper = keeper.clone();
            async move {
                let _ = keeper.transcript("own".into()).await;
                let list = keeper.list_inbox(false).await.expect("the inbox");
                (list.clone(), list)
            }
        })
        .await;
    let _ = entry;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].kind, seat_ports::EntryKind::MayBeLost);
    // The entry is for the seat whose run lost the message (the scenarios: "for amber-quiet-heron"); who wrote it is kept for the resend.
    assert_eq!(list[0].from.as_str(), person_seat);
    let _ = &boss;
    assert_eq!(list[0].what, "check the tests");
    let name = list[0].name.clone();
    // Resent once under the call's id; then it is done, and a second is refused.
    let done = keeper
        .resend_entry(CallId::from("resend"), name.clone())
        .await
        .expect("resent");
    assert_eq!(done.name, name);
    assert!(keeper
        .list_inbox(false)
        .await
        .expect("the inbox")
        .is_empty());
    let again = keeper.resend_entry(CallId::from("resend-2"), name).await;
    assert!(matches!(
        again,
        Err(PersonFailure::Refused(
            seat_ports::Refusal::EntryEnded { .. }
        ))
    ));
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
        .seat()
        .record_handed_over(daemon_app::shop::root(&child))
        .run(&run)
        .message(task_id)
        .send("h", LIMIT)
        .await;
    assert!(told.is_ok());
    let told = runner
        .seat()
        .record_turn_done(daemon_app::shop::root(&child))
        .run(&run)
        .messages(vec![task_id.to_owned()])
        .how(seat::words::TurnEnd::Answered)
        .text("all green")
        .send("t", LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let turns = keeper
        .transcript(child.as_str().into())
        .await
        .expect("a transcript");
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
async fn the_runner_is_given_the_loadout_the_conversation_and_the_texts_and_which_are_a_retry() {
    let world = World::new("what-to-start");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    let asks = NatsAsks::new(world.nats().client().await, &child);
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
    // The run was handed the task and was cut off in its turn: the next run is given it again, as a retry.
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    let told = runner
        .seat()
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
    assert!(next.texts[0].retry, "given again after a crash");
    // The first run is not the seat's any more.
    let old = asks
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
    let mine = NatsAsks::new(world.nats().client().await, &boss);
    let theirs = NatsAsks::new(world.nats().client().await, &other);
    let refused = theirs
        .stop_child(
            "s1".to_owned(),
            StopChild {
                seat: child.clone(),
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
                seat: child.clone(),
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
            seat: child.clone(),
        },
    )
    .await
    .expect("its own child");
    let seats = mine.list_seats().await.expect("a list");
    assert_eq!(seats.seats.len(), 3);
    node.shutdown().await;
}

/// A child whose seat is refused after its worktree was made leaves no worktree behind, and the repeat of the request makes no
/// second.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_is_refused_after_its_worktree_was_made_leaves_none_and_a_repeat_makes_no_second(
) {
    let world = World::new("tree-cleanup");
    // The role says that its prompts are on, though they are off: the seat refuses it, and only after the tree was made.
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    world
        .config
        .claim_prompts_on
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let asks = NatsAsks::new(world.nats().client().await, &boss);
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
    assert_eq!(
        world.trees.closed().len(),
        1,
        "the tree that was made goes again: {:?}",
        world.trees.closed()
    );
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_left_out_of_a_childs_tree_is_told_to_its_orchestrator() {
    let world = World::new("left-out");
    world
        .trees
        .left_out
        .lock()
        .unwrap()
        .push("src/new.rs".to_owned());
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let _ = open_child(&world, &boss, "c1", "dev").await;
    quiet(&node).await;
    let events = seat_events(&node, &boss).await;
    let told = events.iter().any(|e| match e {
        seat::domain::SeatEvent::MessageAccepted(m) => m.text.text.contains("src/new.rs"),
        _ => false,
    });
    assert!(told, "{:?}", names(&events));
    node.shutdown().await;
}

// --- RUN-ASK: the daemon's entry for an ask --------------------------------------------------------------------------------------

/// An ask of the agent of a run: raised in the run (the runner's own store) and told to the seat as a fact, keyed by the call.
async fn raised(runner: &Runner, seat: &str, run: &str, call: &str) {
    let options = vec!["allow-once".to_owned(), "deny".to_owned()];
    let asked = runner
        .run()
        .ask_permission(RunRoot::of(Uuid::from_bytes(run_root(run))))
        .call(call)
        .tool("Bash")
        .input(br#"{"command":"rm -rf build/"}"#.to_vec())
        .options(options.clone())
        .at(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .until(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_300))
        .send(Uuid::from_bytes(run_root(&format!("ask-{call}"))), LIMIT)
        .await;
    assert!(asked.is_ok(), "{asked:?}");
    let told = runner
        .seat()
        .record_asked(daemon_app::shop::root(seat))
        .run(run)
        .call(call)
        .tool("Bash")
        .input(br#"{"command":"rm -rf build/"}"#.to_vec())
        .options(options)
        .at(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .until(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_300))
        .send(&fact_id(&format!("asked-{call}")), LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
}

/// The one entry of the inbox, and what `show` says of it.
async fn the_entry(node: &Node) -> (Vec<seat_ports::Entry>, seat_ports::EntryDetail) {
    let keeper = node.daemon().keeper();
    node.on(async move {
        let list = keeper.list_inbox(false).await.expect("the inbox");
        let shown = keeper
            .show_entry(list[0].name.clone())
            .await
            .expect("shown");
        (list, shown)
    })
    .await
}

/// RUN-ASK-001: the ask is an entry of the inbox with its options and its time; the answer is recorded in the seat and then passed to
/// the run, which ends the ask with it; the same answer again is no second answer, and what ended the ask ends the entry once.
#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_an_entry_that_the_person_answers_once() {
    let world = World::new("ask-entry");
    let node = world.start().await;
    let boss = open_terminal(&node, "boss", "planner").await.0;
    let (seat, run) = open_terminal(&node, "own", "planner").await;
    let _ = boss;
    let mut runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&seat);
    runner.connected(&seat, &run, pid()).await;
    runner.begin(&seat, &run).await;
    runner.listen(&run).await;
    raised(&runner, &seat, &run, "ask-1").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let (list, detail) = the_entry(&node).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].kind, seat_ports::EntryKind::Permission);
    assert_eq!(list[0].from.as_str(), seat);
    assert_eq!(list[0].what, "Bash: rm -rf build/");
    assert!(
        list[0].until.is_some(),
        "an ask says until when it can be answered"
    );
    assert_eq!(detail.options, ["allow-once", "deny"]);
    let name = list[0].name.clone();
    // An answer that no option fits is refused and the ask stays open.
    let wrong = keeper
        .answer_entry(CallId::from("a0"), name.clone(), "maybe".into())
        .await;
    assert!(
        matches!(
            wrong,
            Err(PersonFailure::Refused(
                seat_ports::Refusal::NotAnOption { .. }
            ))
        ),
        "{wrong:?}"
    );
    let done = keeper
        .answer_entry(CallId::from("a1"), name.clone(), "allow-once".into())
        .await
        .expect("answered");
    assert_eq!((done.waits, done.late), (false, false));
    // Recorded in the seat first, and passed on: the run has ended the ask with the option.
    assert!(
        runner
            .run_events(&run)
            .await
            .contains(&"PermissionEnded".to_owned()),
        "{:?}",
        runner.run_events(&run).await
    );
    let again = keeper
        .answer_entry(CallId::from("a2"), name.clone(), "allow-once".into())
        .await
        .expect("the same answer again is no second answer");
    assert_eq!((again.waits, again.late), (false, false));
    let all = seat_events(&node, &seat).await;
    assert_eq!(
        names(&all).iter().filter(|n| *n == "AskAnswered").count(),
        1,
        "{:?}",
        names(&all)
    );
    // The run tells the seat how the ask ended; then the entry has ended, once, and a later answer says how and when.
    let ended = runner
        .seat()
        .record_ask_ended(daemon_app::shop::root(&seat))
        .run(&run)
        .call("ask-1")
        .how(seat::domain::AskHow::Answered)
        .option("allow-once")
        .at(angzarr_embedded::Timestamp::UNIX_EPOCH + Duration::from_secs(1_000_100))
        .send(&fact_id("ended-ask-1"), LIMIT)
        .await;
    assert!(ended.is_ok(), "{ended:?}");
    quiet(&node).await;
    let late = keeper
        .answer_entry(CallId::from("a3"), name.clone(), "deny".into())
        .await;
    match late {
        Err(PersonFailure::Refused(seat_ports::Refusal::EntryEnded { how, .. })) => {
            assert_eq!(how, "answered");
        }
        other => panic!("{other:?}"),
    }
    assert!(keeper
        .list_inbox(false)
        .await
        .expect("the inbox")
        .is_empty());
    let every = keeper.list_inbox(true).await.expect("the inbox");
    assert_eq!(every.len(), 1);
    assert_eq!(every[0].how.as_deref(), Some("answered"));
    // The person cannot put an ask away: it ends by its answer, its time or its turn.
    let dismissed = keeper.dismiss_entry(CallId::from("d"), name).await;
    assert!(dismissed.is_err());
    runner.shutdown().await;
}

/// RUN-ASK-002: a yes that comes after the run declined the ask is recorded and refused by the run, and the person is told that it
/// came too late.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_after_the_run_declined_is_told_it_came_too_late() {
    let world = World::new("ask-late");
    let node = world.start().await;
    let (seat, run) = open_terminal(&node, "own", "planner").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&seat);
    runner.connected(&seat, &run, pid()).await;
    runner.begin(&seat, &run).await;
    runner.listen(&run).await;
    raised(&runner, &seat, &run, "ask-1").await;
    let declined = runner
        .run()
        .decline_permission(RunRoot::of(Uuid::from_bytes(run_root(&run))))
        .call("ask-1")
        .send(Uuid::from_bytes(run_root("decline-1")), LIMIT)
        .await;
    assert!(declined.is_ok(), "{declined:?}");
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let name = keeper.list_inbox(false).await.expect("the inbox")[0]
        .name
        .clone();
    let done = keeper
        .answer_entry(CallId::from("a1"), name, "allow-once".into())
        .await
        .expect("recorded");
    assert!(done.late, "the run declined first, and says so");
    runner.shutdown().await;
}

/// An answer is recorded before it is passed on: when the runner cannot be reached (nobody listens for the run's commands), the
/// person is told that it waits, and the same answer given again is passed on once the runner is there.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_the_runner_cannot_take_is_recorded_and_waits() {
    let world = World::new("ask-waits");
    let node = world.start().await;
    let (seat, run) = open_terminal(&node, "own", "planner").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&seat);
    runner.connected(&seat, &run, pid()).await;
    runner.begin(&seat, &run).await;
    raised(&runner, &seat, &run, "ask-1").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let name = keeper.list_inbox(false).await.expect("the inbox")[0]
        .name
        .clone();
    let done = keeper
        .answer_entry(CallId::from("a1"), name.clone(), "allow-once".into())
        .await
        .expect("recorded");
    assert!(done.waits && !done.late, "{done:?}");
    assert!(!runner
        .run_events(&run)
        .await
        .contains(&"PermissionEnded".to_owned()));
    let events = seat_events(&node, &seat).await;
    assert!(names(&events).contains(&"AskAnswered".to_owned()));
    // The runner is there now: the same answer, given again, is passed on and ends the ask.
    runner.listen(&run).await;
    let again = keeper
        .answer_entry(CallId::from("a2"), name, "allow-once".into())
        .await
        .expect("passed on");
    assert!(!again.waits && !again.late, "{again:?}");
    assert!(runner
        .run_events(&run)
        .await
        .contains(&"PermissionEnded".to_owned()));
    runner.shutdown().await;
}
