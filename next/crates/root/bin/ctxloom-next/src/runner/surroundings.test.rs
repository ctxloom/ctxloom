//! The files of a worker's home that can hold a secret are cleared: at the end of a run, and at the next start for a run that was killed.

use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;

use super::{clear_secret_files, engine_for, secret_files, surfaces_of_read};
use engine_ports::AgentProgram as _;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

#[test]
fn the_files_that_can_hold_a_secret_go_and_the_others_and_a_missing_one_are_no_matter() {
    let dir = TestDir::new("surroundings-secret-files");
    let fs = fs();
    for file in secret_files().iter().copied().chain(["settings.json"]) {
        fs.write_atomic(&dir.path().join(file), b"{}", Perms::Exact(os::Mode::FILE))
            .unwrap();
    }
    clear_secret_files(fs.as_ref(), dir.path());
    for file in secret_files() {
        assert!(!fs.exists(&dir.path().join(file)).unwrap(), "{file}");
    }
    assert!(fs.exists(&dir.path().join("settings.json")).unwrap());
    // Again, with nothing there.
    clear_secret_files(fs.as_ref(), dir.path());
}

#[test]
fn an_agent_in_a_container_has_the_home_of_the_engine_that_names_none_of_ctxlooms_own_program() {
    let own = engine_ports::FakeProgram::named("one")
        .adapter(
            None,
            &process_env::EnvSnapshot::from_process(),
            fs().as_ref(),
        )
        .engine;
    let in_box = engine_ports::FakeProgram::named("two")
        .adapter(
            None,
            &process_env::EnvSnapshot::from_process(),
            fs().as_ref(),
        )
        .engine;
    let host = engine_for(worker_ports::Place::Host, &own, &in_box);
    let boxed = engine_for(worker_ports::Place::Container, &own, &in_box);
    assert_eq!(host.name(), "one");
    assert_eq!(boxed.name(), "two");
}

#[test]
fn a_reading_that_this_host_cannot_use_refuses_the_start_and_no_reading_brings_nothing() {
    // No library in the order: nothing is brought.
    assert!(surfaces_of_read(None).is_ok());
    // A reading of a type that is not the host's: the agent would start without its hooks, denials and servers, so it does not start.
    let foreign = worker_ports::Read(Arc::new(7_u8));
    assert!(surfaces_of_read(Some(&foreign)).is_err());
}
