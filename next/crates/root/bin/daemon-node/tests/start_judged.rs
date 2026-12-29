//! One function judges a start, whatever began it: a refusal of any kind stops the start and the inbox says why; a library that cannot be
//! read for a moment is asked again a few times before it is a refusal.

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use common::*;
use daemon_app::judge::PAUSE;
use runner_wire::wire::WhatToStart;
use runner_wire::{RunnerAsks as _, ToStart};
use runner_wire_nats::NatsAsks;
use worker_ports::{CallId, Clock as _, OpenWorker, PersonKeeper as _};

async fn what_to_start(world: &World, worker: &str) -> ToStart {
    NatsAsks::new(world.nats().client().await, worker)
        .what_to_start(WhatToStart {
            run: format!("{worker}.1"),
        })
        .await
        .expect("an answer")
}

async fn opened(node: &Node, role: &str) -> String {
    let keeper = node.daemon().keeper();
    let role = role.to_owned();
    let started = node
        .on(async move {
            keeper
                .open_worker(
                    CallId::from("own"),
                    OpenWorker {
                        role,
                        title: None,
                        directory: "/work/project".into(),
                        one_off: None,
                        degraded: false,
                    },
                )
                .await
        })
        .await
        .expect("opened");
    started.worker.to_string()
}

async fn inbox(node: &Node) -> Vec<worker_ports::Entry> {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    let keeper = node.daemon().keeper();
    node.on(async move { keeper.list_inbox(false).await.expect("the inbox") })
        .await
}

/// The ask, with the clock moved by the test at each pause that the daemon makes: nothing is waited for.
async fn asked_while_the_clock_moves(world: &World, worker: &str) -> ToStart {
    let asks = NatsAsks::new(world.nats().client().await, worker);
    let run = format!("{worker}.1");
    let asked = tokio::spawn(async move {
        asks.what_to_start(WhatToStart { run })
            .await
            .expect("an answer")
    });
    for _ in 0..8 {
        // The daemon's pause is a sleeper of the test clock that is due one pause from now: the clock is moved when it is asleep, and
        // not before. The wait for that is bounded, so that a daemon that never pauses is a failed test.
        let due = world.clock.now().checked_add(PAUSE).expect("a moment");
        let mut looked = 0;
        while !asked.is_finished() && !world.clock.dues().contains(&due) && looked < 600 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            looked += 1;
        }
        if asked.is_finished() {
            break;
        }
        world.advance(PAUSE);
    }
    asked.await.expect("the ask ended")
}

/// A worker opened while the setting allowed prompts off, for a start that finds the setting taken back.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_stored_with_its_prompts_off_does_not_go_on_when_the_setting_is_off_now_and_the_inbox_says_why(
) {
    let world = World::new("judged-setting");
    world.config.allow_prompts_off.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let worker = opened(&node, "bold").await;
    world
        .config
        .allow_prompts_off
        .store(false, Ordering::SeqCst);
    let ToStart::Nothing(_) = what_to_start(&world, &worker).await else {
        panic!("a worker whose prompts are off was given an order, the setting being off");
    };
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    let said = &entries[0].what;
    assert!(
        said.contains("did not go on") && said.contains("prompts") && said.contains("allow"),
        "{said}"
    );
    assert!(!said.contains("guard"), "not told as a lost guard: {said}");
    node.shutdown().await;
}

/// The library refuses the role at a later start for a reason that is no guard: the start does not go on, and the person is told.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_whose_role_is_refused_for_another_reason_than_a_guard_does_not_go_on() {
    let world = World::new("judged-refused");
    world.config.allow_prompts_off.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let worker = opened(&node, "bold").await;
    world
        .config
        .allow_prompts_off
        .store(false, Ordering::SeqCst);
    world
        .config
        .refuse_prompts_off
        .store(true, Ordering::SeqCst);
    assert!(matches!(
        what_to_start(&world, &worker).await,
        ToStart::Nothing(_)
    ));
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(
        entries[0].what.contains("did not go on"),
        "{:?}",
        entries[0]
    );
    // Asked again by the same run, it is the same entry.
    let _ = what_to_start(&world, &worker).await;
    assert_eq!(inbox(&node).await.len(), 1);
    node.shutdown().await;
}

/// A refusal that has nothing to do with the setting: the role of a worker whose prompts are on cannot be read for good.
#[tokio::test(flavor = "multi_thread")]
async fn a_library_that_stays_unreadable_stops_the_start_after_a_few_tries_and_the_inbox_says_so() {
    let world = World::new("judged-unreadable");
    let node = world.start().await;
    let worker = opened(&node, "planner").await;
    let before = world.config.admits.load(Ordering::SeqCst);
    world.config.unreadable.store(100, Ordering::SeqCst);
    let told = asked_while_the_clock_moves(&world, &worker).await;
    assert!(matches!(told, ToStart::Nothing(_)), "told {told:?}");
    let tries = world.config.admits.load(Ordering::SeqCst) - before;
    assert!((2..=6).contains(&tries), "tried {tries} times");
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(
        entries[0].what.contains("did not go on"),
        "{:?}",
        entries[0]
    );
    node.shutdown().await;
}

/// A file that was half written for a moment is read whole at the next try: the start goes on and says nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_library_that_cannot_be_read_for_a_moment_is_asked_again_and_the_start_goes_on() {
    let world = World::new("judged-moment");
    let node = world.start().await;
    let worker = opened(&node, "planner").await;
    world.config.unreadable.store(1, Ordering::SeqCst);
    let told = asked_while_the_clock_moves(&world, &worker).await;
    assert!(matches!(told, ToStart::Order(_)), "told {told:?}");
    assert!(inbox(&node).await.is_empty());
    node.shutdown().await;
}

/// The runner found the files other than the daemon judged them, each time it asked again: the person is told, in the inbox, what to do.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_did_not_happen_because_the_files_changed_under_the_judgement_is_told_in_the_inbox(
) {
    let world = World::new("judged-changed");
    let node = world.start().await;
    let worker = opened(&node, "planner").await;
    NatsAsks::new(world.nats().client().await, &worker)
        .record_damaged(
            "changed-1".to_owned(),
            runner_wire::wire::RecordDamaged {
                run: format!("{worker}.1"),
                file: String::new(),
                problem: "hook no-push is gone".to_owned(),
                ending: 64,
            },
        )
        .await
        .expect("told");
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    let said = &entries[0].what;
    assert!(
        said.contains("changed after ctxloom judged it")
            && said.contains("no-push")
            && said.contains("resume"),
        "{said}"
    );
    node.shutdown().await;
}

/// What a trusted project said of permissions, and was stored with the worker, counts at a later start only while the project is trusted.
#[tokio::test(flavor = "multi_thread")]
async fn a_projects_permissions_stored_with_a_worker_count_at_a_later_start_only_while_the_project_is_trusted(
) {
    let world = World::new("judged-lapsed");
    world.config.allow_prompts_off.store(true, Ordering::SeqCst);
    world
        .config
        .project_permissions
        .store(true, Ordering::SeqCst);
    world.config.trusted.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let worker = opened(&node, "dev").await;
    // Still trusted: what the project said goes on.
    let ToStart::Order(order) = what_to_start(&world, &worker).await else {
        panic!("not started");
    };
    let loadout = order.loadout.expect("a loadout");
    assert!(loadout.settings.contains("bypassPermissions") && !loadout.prompts_on);
    // The yes is gone: the permissions of the project do not count, and the prompts are on.
    world.config.trusted.store(false, Ordering::SeqCst);
    let ToStart::Order(order) = what_to_start(&world, &worker).await else {
        panic!("not started");
    };
    let loadout = order.loadout.expect("a loadout");
    assert!(
        loadout.settings.is_empty() && loadout.prompts_on && !loadout.trusted,
        "{loadout:?}"
    );
    node.shutdown().await;
}

/// The person trusted the project, the project says bypassPermissions, and she took the setting back: the library refuses the role, and
/// the settings that would run are the stored ones, with the prompts off. The runner's ask (a clear, a restart after a crash, a message
/// to a worker that has ended, all come by it) and the person's resume are both refused, and the inbox says why.
#[tokio::test(flavor = "multi_thread")]
async fn a_trusted_projects_stored_bypass_does_not_start_when_the_setting_is_taken_back_and_the_inbox_says_why(
) {
    let world = World::new("judged-trusted-off");
    world.config.allow_prompts_off.store(true, Ordering::SeqCst);
    world
        .config
        .project_permissions
        .store(true, Ordering::SeqCst);
    world.config.trusted.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let worker = opened(&node, "dev").await;
    world
        .config
        .allow_prompts_off
        .store(false, Ordering::SeqCst);
    world
        .config
        .refuse_prompts_off
        .store(true, Ordering::SeqCst);
    let told = what_to_start(&world, &worker).await;
    assert!(
        matches!(told, ToStart::Nothing(_)),
        "bypassPermissions went on with the setting off: {told:?}"
    );
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(entries[0].what.contains("prompts"), "{:?}", entries[0]);
    let keeper = node.daemon().keeper();
    let name = worker.clone();
    let resumed = node
        .on(async move {
            keeper
                .resume_worker(
                    CallId::from("again"),
                    worker_ports::ResumeWorker {
                        worker: name.as_str().into(),
                        directory: "/work/project".into(),
                    },
                )
                .await
        })
        .await;
    assert!(
        matches!(
            resumed,
            Err(worker_ports::PersonFailure::Refused(
                worker_ports::Refusal::PromptsOff { .. }
            ))
        ),
        "{resumed:?}"
    );
    node.shutdown().await;
}

/// The yes to the project lapsed as well as the setting: what the library says of the role now is the person's own, and the stored
/// bypass is not what it says; the settings that would run are still judged, and are refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_lapsed_projects_stored_bypass_does_not_start_when_the_setting_is_off_either() {
    let world = World::new("judged-lapsed-off");
    world.config.allow_prompts_off.store(true, Ordering::SeqCst);
    world
        .config
        .project_permissions
        .store(true, Ordering::SeqCst);
    world.config.trusted.store(true, Ordering::SeqCst);
    let node = world.start().await;
    let worker = opened(&node, "dev").await;
    world.config.trusted.store(false, Ordering::SeqCst);
    world
        .config
        .allow_prompts_off
        .store(false, Ordering::SeqCst);
    world
        .config
        .refuse_prompts_off
        .store(true, Ordering::SeqCst);
    let told = what_to_start(&world, &worker).await;
    assert!(
        matches!(told, ToStart::Nothing(_)),
        "the stored bypass went on with the setting off: {told:?}"
    );
    assert_eq!(inbox(&node).await.len(), 1);
    node.shutdown().await;
}

/// A project that is not trusted, a role that asks, and a library that refuses it now (the role was edited to leave its prompts off): the
/// worker runs what it was stored with, which asks, and goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_whose_stored_settings_ask_goes_on_though_the_role_now_leaves_its_prompts_off() {
    let world = World::new("judged-asks");
    let node = world.start().await;
    let worker = opened(&node, "planner").await;
    world
        .config
        .refuse_prompts_off
        .store(true, Ordering::SeqCst);
    let ToStart::Order(order) = what_to_start(&world, &worker).await else {
        panic!("not started");
    };
    let loadout = order.loadout.expect("a loadout");
    assert!(
        loadout.prompts_on && loadout.settings.is_empty(),
        "{loadout:?}"
    );
    node.shutdown().await;
}

/// A guard of a companion that the program cannot carry: the runner says so, and the inbox has it as for any lost guard.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_guard_of_a_companion_told_by_the_runner_is_a_lost_guard_in_the_inbox() {
    let world = World::new("judged-companion-guard");
    let node = world.start().await;
    let worker = opened(&node, "planner").await;
    NatsAsks::new(world.nats().client().await, &worker)
        .record_damaged(
            "guard-1".to_owned(),
            runner_wire::wire::RecordDamaged {
                run: format!("{worker}.1"),
                file: String::new(),
                problem: "the hook acme/no-push cannot be carried by claude-code".to_owned(),
                ending: 63,
            },
        )
        .await
        .expect("told");
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    let said = &entries[0].what;
    assert!(
        said.contains("companion")
            && said.contains("acme/no-push")
            && said.contains("guards.allow-lost-for"),
        "{said}"
    );
    node.shutdown().await;
}
