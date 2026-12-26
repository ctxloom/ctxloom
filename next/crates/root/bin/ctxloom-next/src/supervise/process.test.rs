use std::path::Path;
use std::sync::Arc;

use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// The name of a process may hold spaces and brackets; the start time is still the 22nd field.
#[test]
fn the_start_time_is_found_after_a_name_with_brackets() {
    let stat = "4242 (a) b (c d) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 100 18446744073709551615";
    assert_eq!(started_in(stat).as_deref(), Some("987654"));
    assert_eq!(started_in("no brackets"), None);
}

/// Our own process is told by number and a start time; a number with another start time is another process.
#[test]
fn a_number_with_another_start_time_is_not_the_process() {
    let me = identity_of(fs().as_ref(), std::process::id()).unwrap();
    assert!(lives(fs().as_ref(), &me));
    let other = Process {
        started: format!("{}1", me.started),
        ..me.clone()
    };
    assert!(!lives(fs().as_ref(), &other));
    // Signal 0 sends nothing; to the one that is not ours it is not even tried.
    assert!(signal(fs().as_ref(), &me, 0).unwrap());
    assert!(!signal(fs().as_ref(), &other, 0).unwrap());
}

/// A number that is not in use is no process.
#[test]
fn a_number_not_in_use_is_no_process() {
    assert_eq!(identity_of(fs().as_ref(), u32::MAX - 1), None);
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
