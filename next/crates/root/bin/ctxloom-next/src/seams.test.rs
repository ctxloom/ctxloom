use process_env::EnvSnapshot;
use seat_test_support::{NATS_SERVER_VARIABLE, TEST_HOME_VARIABLE};

use super::*;

#[test]
fn a_test_home_names_the_bus_program_it_runs_and_the_real_program_names_none() {
    let dir = test_dir::TestDir::new("seams-nats");
    let home = dir.path().display().to_string();
    let env = EnvSnapshot::of([
        (TEST_HOME_VARIABLE, home.as_str()),
        (NATS_SERVER_VARIABLE, "/somewhere/nats-server"),
    ]);
    let seams = Seams::of(&env).expect("seams");
    assert_eq!(
        seams.nats_server.as_deref(),
        Some(std::path::Path::new("/somewhere/nats-server"))
    );
    assert!(Seams::real().nats_server.is_none());
    // Without a test home the variable is not looked at.
    let env = EnvSnapshot::of([(NATS_SERVER_VARIABLE, "/somewhere/nats-server")]);
    assert!(Seams::of(&env).expect("seams").nats_server.is_none());
}

/// A test home that names a protocol makes the processes that start in it speak that one, and one that names none speaks its own.
#[test]
fn a_test_home_can_tell_a_process_another_protocol_and_the_default_is_the_programs_own() {
    let dir = test_dir::TestDir::new("seams-protocol");
    assert_eq!(seat_test_support::protocol_of(dir.path()), None);
    assert_eq!(runner_wire::spoken(), runner_wire::PROTOCOL);
    std::fs::write(dir.path().join(seat_test_support::PROTOCOL_FILE), "7\n").unwrap();
    assert_eq!(seat_test_support::protocol_of(dir.path()), Some(7));
    runner_wire::speak(7);
    assert_eq!(runner_wire::spoken(), 7);
    assert!(!runner_wire::compatible(runner_wire::PROTOCOL, 7));
    runner_wire::speak(runner_wire::PROTOCOL);
}
