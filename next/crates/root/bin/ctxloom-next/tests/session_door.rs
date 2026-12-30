//! The person's door for the sessions of the new core, on a real daemon: a one-off request opens a session whose run has a door record,
//! the same call twice is the same session, and a role that is not there is refused with the roles that are. Only the daemon's half: the
//! command `run --one-shot` still takes the old way.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test reads the daemon's record and the run's record from the disk of its own home"
)]

use door_proto::sessiondoor::v1::{open_session_answer::Answer, OpenSessionRequest};
use local_record::Record;
use next_acceptance::world::World;
use worker_cli::{GrpcDesk, Patience, SessionDesk as _};
use worker_host::Places;

fn desk(world: &World) -> GrpcDesk {
    let places = Places::at(&world.d.data).expect("places");
    let bytes = std::fs::read(places.daemon_record()).expect("the daemon's record");
    let record = Record::<()>::decode(&bytes).expect("a record");
    GrpcDesk::new(record, Patience::commands())
}

fn request(world: &World, call: &str, role: &str) -> OpenSessionRequest {
    OpenSessionRequest {
        call_id: call.to_owned(),
        role: role.to_owned(),
        directory: world.d.project.display().to_string(),
        text: "check the tests".to_owned(),
        degraded: false,
    }
}

fn world() -> World {
    let mut world = World::new();
    world.d.library.fragment("house", "naming", "NAMING");
    world.d.library.role("default", &["house"]);
    world.d.ensure_project();
    world.role("default");
    world.d.library_roles.push("default".to_owned());
    world.d.library.write(&world.d.project);
    world.cmd("ctxloom worker list").expect("a daemon");
    world
}

#[test]
fn a_one_off_request_opens_a_session_with_a_run_and_the_record_of_its_door() {
    let world = world();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let desk = desk(&world);
    let asked = request(&world, "call-1", "default");
    let first = runtime.block_on(desk.open_session(asked.clone()));
    let first = first.unwrap_or_else(|e| {
        let log =
            std::fs::read_to_string(Places::at(&world.d.data).expect("places").supervisor_log())
                .unwrap_or_default();
        panic!("{e:?}\n{log}")
    });
    let Some(Answer::Opened(opened)) = first.answer else {
        panic!("opened: {first:?}");
    };
    assert_eq!(
        (opened.session.as_str(), opened.run.as_str()),
        ("call-1", "call-1.1")
    );
    assert!(
        std::path::Path::new(&opened.record).is_file(),
        "{}",
        opened.record
    );
    // The same call again is the same session.
    let again = runtime
        .block_on(desk.open_session(asked))
        .expect("answered");
    let Some(Answer::Opened(second)) = again.answer else {
        panic!("opened again");
    };
    assert_eq!(second.run, opened.run);
}

#[test]
fn a_role_that_is_not_there_is_refused_with_the_roles_that_are() {
    let world = world();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let answer = runtime
        .block_on(desk(&world).open_session(request(&world, "call-2", "nobody")))
        .expect("answered");
    let Some(Answer::Refused(refused)) = answer.answer else {
        panic!("refused: {answer:?}");
    };
    assert_eq!(refused.code, "no-such-role");
    assert!(
        refused.roles.contains(&"default".to_owned()),
        "{:?}",
        refused.roles
    );
}
