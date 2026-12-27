use std::path::Path;
use std::sync::Arc;

use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// Our own process is told by number and a start time; a number with another start time is another process, and is not held.
#[test]
fn a_number_with_another_start_time_is_not_the_process() {
    let me = identity_of(&fs(), std::process::id()).unwrap();
    assert!(lives(&fs(), &me));
    let other = Process {
        started: format!("{}1", me.started),
        ..me.clone()
    };
    assert!(!lives(&fs(), &other));
    assert!(hold(&fs(), &other).is_none());
}

/// A number that is not in use is no process.
#[test]
fn a_number_not_in_use_is_no_process() {
    assert_eq!(identity_of(&fs(), u32::MAX - 1), None);
}

/// A record is read back whole, and a file that is not one reads as none.
#[test]
fn a_record_is_read_back_and_a_stray_file_is_none() {
    let dir = TestDir::new("process-record");
    let path = dir.path().join("sub").join("bus.proc");
    let who = Process {
        pid: 7,
        started: "12345".into(),
        place: String::new(),
    };
    write_record(fs().as_ref(), &path, &who).unwrap();
    assert_eq!(read_record(fs().as_ref(), &path), Some(who));
    fs().write_atomic(&path, b"seven", file_system::Perms::Exact(os::Mode::FILE))
        .unwrap();
    assert_eq!(read_record(fs().as_ref(), &path), None);
}
