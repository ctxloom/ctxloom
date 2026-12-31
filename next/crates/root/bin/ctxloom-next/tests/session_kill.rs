//! The daemon of a real home is killed (SIGKILL, at a named moment of its own code) on the way of a one-off session, and starts again by
//! its supervisor: the session is there once, its start is made once, and the same call is the same answer. The ways: after the session
//! is opened and before its start is made, and after the start is made and before its run is begun.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test reads the daemon's record from the disk of its own home"
)]

use door_proto::sessiondoor::v1::{open_session_answer::Answer, OpenSessionRequest};
use local_record::Record;
use next_acceptance::world::World;
use worker_cli::{GrpcDesk, Patience, SessionDesk as _};
use worker_host::Places;

fn world() -> World {
    let mut world = World::new();
    // angzarr stamps its events with the real time: the home's clock (it starts in 2027) is set to the machine's moment, or every alarm is due.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a time");
    world
        .d
        .clock
        .set(worker_ports::At::from_unix(now))
        .expect("the clock is set");
    world.d.library.fragment("house", "naming", "NAMING");
    world.d.library.role("default", &["house"]);
    world.d.ensure_project();
    world.role("default");
    world.d.library_roles.push("default".to_owned());
    world.d.library.write(&world.d.project);
    world.cmd("ctxloom worker list").expect("a daemon");
    world
}

/// The person's calls on the daemon that serves now: the record is read again for each try after the first, since a daemon that was killed
/// and started again is another server.
fn desk(world: &World) -> GrpcDesk {
    let places = Places::at(&world.d.data).expect("places");
    let read = move || {
        let bytes = std::fs::read(places.daemon_record()).ok()?;
        Record::<()>::decode(&bytes)
    };
    GrpcDesk::new(read().expect("the daemon's record"), Patience::commands()).renewing(read)
}

fn request(world: &World) -> OpenSessionRequest {
    OpenSessionRequest {
        call_id: "call-1".to_owned(),
        role: "default".to_owned(),
        directory: world.d.project.display().to_string(),
        text: "check the tests".to_owned(),
        degraded: false,
    }
}

/// The number of the daemon's process that serves now, from its record.
fn daemon_pid(world: &World) -> u32 {
    let places = Places::at(&world.d.data).expect("places");
    let bytes = std::fs::read(places.daemon_record()).expect("the daemon's record");
    Record::<()>::decode(&bytes).expect("a record").pid
}

/// Kills the daemon at `moment`, opens the session, and follows it on the daemon that comes back: it is "starting", once.
fn killed_at(moment: &str) {
    let world = world();
    let before = daemon_pid(&world);
    world.d.moments.kill(moment).expect("a kill is set");
    let desk = desk(&world);
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let first = runtime
        .block_on(desk.open_session(request(&world)))
        .expect("answered");
    let Some(Answer::Opened(first)) = first.answer else {
        panic!("opened: {first:?}");
    };
    // The kill itself is waited for: a follow that began before the daemon came to the moment would see "starting" of the daemon that is
    // about to die, and prove nothing of the one that comes back.
    assert!(
        world
            .d
            .wait_gone(before, next_acceptance::agent_handle::deadline()),
        "the daemon is killed at {moment}"
    );
    let row = runtime
        .block_on(desk.follow_session_until("call-1", |r| r.state == "starting"))
        .expect("followed")
        .expect("a row");
    assert_eq!(row.state, "starting", "{row:?}");
    assert_ne!(
        daemon_pid(&world),
        before,
        "the daemon was killed and another serves now"
    );
    // The same call, made again after the daemon was back, is the same session, and it is not started a second time.
    let again = runtime
        .block_on(desk.open_session(request(&world)))
        .expect("answered");
    let Some(Answer::Opened(again)) = again.answer else {
        panic!("opened again");
    };
    assert_eq!((again.session, again.run), (first.session, first.run));
    let still = runtime
        .block_on(desk.follow_session_until("call-1", |r| r.state == "starting"))
        .expect("followed")
        .expect("a row");
    assert_eq!(still.state, "starting");
}

#[test]
fn a_daemon_killed_after_the_session_is_opened_and_before_its_start_is_made_makes_it_when_it_is_back(
) {
    killed_at("new-core-making");
}

#[test]
fn a_daemon_killed_after_the_start_is_made_and_before_the_run_is_begun_goes_on_when_it_is_back() {
    killed_at("new-core-beginning");
}
