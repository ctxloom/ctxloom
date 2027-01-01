//! The files of a worker's home that can hold a secret are cleared: at the end of a run, and at the next start for a run that was killed.

use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;

use super::{clear_secret_files, secret_files, surfaces_of_read};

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
fn a_reading_that_this_host_cannot_use_refuses_the_start_and_no_reading_brings_nothing() {
    // No library in the order: nothing is brought.
    assert!(surfaces_of_read(None).is_ok());
    // A reading of a type that is not the host's: the agent would start without its hooks, denials and servers, so it does not start.
    let foreign = worker_ports::Read(Arc::new(7_u8));
    assert!(surfaces_of_read(Some(&foreign)).is_err());
}
