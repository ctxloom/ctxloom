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
