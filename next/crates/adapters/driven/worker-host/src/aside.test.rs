//! Records set aside, in a temporary directory.
#![allow(
    clippy::disallowed_methods,
    reason = "a test makes files in a directory of its own"
)]

use std::sync::Arc;

use test_dir::TestDir;

use super::*;

struct World {
    dir: TestDir,
    fs: Arc<dyn Fs>,
    places: Places,
}

fn world() -> World {
    let dir = TestDir::new("host-aside");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("a file system"));
    let places = Places::at(&dir.path().join("data")).expect("places");
    World { dir, fs, places }
}

impl World {
    fn put(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn worker(&self) -> WorkerName {
        WorkerName::from("brisk-copper-moth")
    }

    fn set(&self, file: &Path) -> Result<Aside, NotAside> {
        set_file_aside(&self.fs, &self.places, &self.worker(), file)
    }
}

#[test]
fn the_named_file_goes_aside_with_its_companions_and_a_healthy_one_beside_it_is_not_touched() {
    let w = world();
    let damaged = w.put("runs/a.2.db", "damaged");
    w.put("runs/a.2.db-wal", "wal");
    let healthy = w.put("runs/a.10.db", "SQLite format 3\0");
    let Ok(Aside::Moved(moved)) = w.set(&damaged) else {
        panic!("moved");
    };
    assert_eq!(std::fs::read_to_string(&moved.to).unwrap(), "damaged");
    assert_eq!(
        std::fs::read_to_string(with(&moved.to, "-wal")).unwrap(),
        "wal"
    );
    assert!(!damaged.exists());
    assert_eq!(std::fs::read(&healthy).unwrap(), b"SQLite format 3\0");
}

#[test]
fn asked_again_after_the_move_it_says_where_the_file_lies_and_moves_nothing_else() {
    let w = world();
    let damaged = w.put("runs/a.2.db", "damaged");
    let healthy = w.put("runs/a.3.db", "healthy");
    let Ok(Aside::Moved(first)) = w.set(&damaged) else {
        panic!("moved");
    };
    // What a kill between the move and its record leaves: the same file is named again, and it is gone.
    assert_eq!(w.set(&damaged), Ok(Aside::Already { to: first.to }));
    assert_eq!(std::fs::read_to_string(&healthy).unwrap(), "healthy");
}

#[test]
fn a_file_that_is_not_there_and_lies_nowhere_is_not_found_and_an_earlier_name_is_never_replaced() {
    let w = world();
    assert_eq!(
        w.set(&w.dir.path().join("runs/none.db")),
        Err(NotAside::NotThere)
    );
    let damaged = w.put("runs/a.2.db", "one");
    let Ok(Aside::Moved(first)) = w.set(&damaged) else {
        panic!("moved");
    };
    let again = w.put("runs/a.2.db", "two");
    let Ok(Aside::Moved(second)) = w.set(&again) else {
        panic!("moved");
    };
    assert_ne!(first.to, second.to);
    assert_eq!(std::fs::read_to_string(&first.to).unwrap(), "one");
    assert_eq!(std::fs::read_to_string(&second.to).unwrap(), "two");
}

#[test]
fn nothing_is_moved_while_a_runner_holds_the_lock_of_the_worker() {
    let w = world();
    let damaged = w.put("runs/a.2.db", "damaged");
    let locks = FileLocks::new(w.places.clone(), Arc::clone(&w.fs));
    let _runner = locks.take(&w.worker()).expect("the runner's lock");
    assert_eq!(w.set(&damaged), Err(NotAside::InUse));
    assert!(damaged.exists());
}
