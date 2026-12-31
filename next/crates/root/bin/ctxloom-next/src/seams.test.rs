#![allow(
    clippy::disallowed_methods,
    reason = "a test makes the files of its own test home"
)]

use process_env::EnvSnapshot;
use worker_test_support::{NATS_SERVER_VARIABLE, TEST_HOME_VARIABLE};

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
    assert_eq!(worker_test_support::protocol_of(dir.path()), None);
    assert_eq!(runner_wire::spoken(), runner_wire::PROTOCOL);
    std::fs::write(dir.path().join(worker_test_support::PROTOCOL_FILE), "7\n").unwrap();
    assert_eq!(worker_test_support::protocol_of(dir.path()), Some(7));
    runner_wire::speak(7);
    assert_eq!(runner_wire::spoken(), 7);
    assert!(!runner_wire::compatible(runner_wire::PROTOCOL, 7));
    runner_wire::speak(runner_wire::PROTOCOL);
}

/// An ending in a test home cannot end the process that the home names, and ends every other as the real one does.
#[test]
fn an_ending_in_a_test_home_cannot_end_what_the_home_names_and_ends_the_rest() {
    struct Real;
    impl worker_ports::Ending for Real {
        fn identify(
            &self,
            pid: u32,
        ) -> Result<worker_ports::Process, worker_ports::CannotIdentify> {
            Ok(process(pid))
        }
        fn end(
            &self,
            _: &worker_ports::Process,
            _: std::time::Duration,
        ) -> Result<worker_ports::Ended, worker_ports::CannotEnd> {
            Ok(worker_ports::Ended::Gone)
        }
    }
    fn process(pid: u32) -> worker_ports::Process {
        worker_ports::Process {
            pid,
            started: "1".into(),
            place: String::new(),
        }
    }
    let dir = test_dir::TestDir::new("seams-cannot-end");
    let home = dir.path().display().to_string();
    let seams = Seams::of(&EnvSnapshot::of([(TEST_HOME_VARIABLE, home.as_str())])).expect("seams");
    std::fs::create_dir_all(dir.path().join("cannot-end")).unwrap();
    std::fs::write(dir.path().join("cannot-end").join("4242"), "").unwrap();
    let ending = seams.ending(Arc::new(Real));
    let grace = std::time::Duration::from_secs(1);
    let refused = ending.end(&process(4242), grace).unwrap_err();
    assert_eq!(refused.pid, 4242);
    assert!(ending.end(&process(4243), grace).is_ok());
}

/// The daemon that begins again gives a start that it finds a grace, and the command repeats its call after pauses that grow: the grace
/// must outlast the longest of them, or a start that its command is about to come back for is judged lost first.
#[test]
fn the_grace_of_a_found_start_is_longer_than_the_longest_gap_between_two_tries_of_a_command() {
    let gap = worker_cli::Patience::commands().longest_gap();
    assert!(
        daemon_node::START_GRACE > gap,
        "the grace {:?} is not longer than the gap {gap:?}",
        daemon_node::START_GRACE
    );
}

/// A start that waits for a run whose runner is gone says "in use" only after the wait, and a start lost with its daemon is recorded as
/// lost after the grace: the refusal must come clearly after the record, or she is told that nobody uses a worker that nobody uses.
#[test]
fn the_wait_before_in_use_is_clearly_longer_than_the_grace_of_a_found_start() {
    let margin = std::time::Duration::from_secs(5);
    assert!(
        daemon_node::IN_USE_WITHIN >= daemon_node::START_GRACE + margin,
        "the wait {:?} is not clearly longer than the grace {:?}",
        daemon_node::IN_USE_WITHIN,
        daemon_node::START_GRACE
    );
}
