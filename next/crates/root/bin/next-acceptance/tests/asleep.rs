//! A step that moves the clock for what the program sleeps on moves it only when the program has set the alarm that the move is for
//! (a sleeper at a moment the move reaches, or one second short of it). A step that follows another that returned on an agent's event
//! may come before the program has the thing: the ask, the limit. Another sleeper that happens to be on the clock is no proof.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it writes a program of its own"
)]

mod common;

use std::time::Duration;

use common::{sleeper, world_with, Running};
use worker_ports::Clock;

#[test]
fn the_clock_is_not_moved_while_the_only_sleeper_is_not_the_one_the_move_is_for() {
    let mut world = world_with("brisk-copper-moth", &[]);
    let _running = Running::in_home(&world.d.test);
    let clock = world.d.clock.clone();
    let first = clock.now();
    let _other = sleeper(
        &clock,
        first.checked_add(Duration::from_secs(5000)).unwrap(),
    );
    world.list_wait = Duration::from_millis(200);
    let moved = world.pass_asleep(Duration::from_secs(300));
    assert!(
        moved.is_err(),
        "the clock moved for an alarm that was not there"
    );
    assert_eq!(clock.now(), first);
}

#[test]
fn the_clock_is_moved_once_the_alarm_of_the_move_is_on_it() {
    let mut world = world_with("brisk-copper-moth", &[]);
    let _running = Running::in_home(&world.d.test);
    let clock = world.d.clock.clone();
    let first = clock.now();
    let alarm = sleeper(&clock, first.checked_add(Duration::from_secs(300)).unwrap());
    world.pass_asleep(Duration::from_secs(299)).expect("passes");
    assert_eq!(
        clock.now(),
        first.checked_add(Duration::from_secs(299)).unwrap()
    );
    world.pass_asleep(Duration::from_secs(1)).expect("passes");
    assert_eq!(
        alarm.join().expect("woke"),
        first.checked_add(Duration::from_secs(300)).unwrap()
    );
}

#[test]
fn every_wait_of_the_driver_is_the_one_deadline() {
    let world = next_acceptance::world::World::new();
    assert_eq!(
        next_acceptance::agent_handle::deadline(),
        next_acceptance::driver::deadline()
    );
    assert_eq!(world.exit_wait, next_acceptance::driver::deadline());
    assert_eq!(world.list_wait, next_acceptance::driver::deadline());
}
