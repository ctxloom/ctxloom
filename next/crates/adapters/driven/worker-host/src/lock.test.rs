use std::sync::mpsc;

use test_dir::TestDir;

use super::*;
use crate::tests::{real_fs, Second};

struct Rig {
    _tmp: TestDir,
    places: Places,
    locks: FileLocks,
    worker: WorkerName,
}

fn rig() -> Rig {
    let tmp = TestDir::new("worker-host-lock");
    let places = Places::at(tmp.path().join("data")).unwrap();
    let locks = FileLocks::new(places.clone(), real_fs());
    Rig {
        _tmp: tmp,
        places,
        locks,
        worker: WorkerName::from("brave-otter"),
    }
}

impl Rig {
    fn fs(&self) -> Arc<dyn file_system::Fs> {
        real_fs()
    }

    /// A second real process that tries to take this worker's lock.
    fn second(&self) -> Second {
        Second::start(
            "holder",
            &[
                ("WORKER_HOST_TEST_DATA", self.places.root().as_os_str()),
                ("WORKER_HOST_TEST_WORKER", self.worker.as_str().as_ref()),
            ],
        )
    }
}

/// A lock that was taken is held while the guard lives and free when it drops; looking never makes one.
#[test]
fn a_taken_lock_is_held_until_it_is_dropped() {
    let rig = rig();
    assert!(!rig.locks.is_held(&rig.worker).unwrap());
    let held = rig.locks.take(&rig.worker).unwrap();
    assert!(rig.locks.is_held(&rig.worker).unwrap());
    assert_eq!(
        rig.locks.take(&rig.worker).unwrap_err(),
        Taken::ByAnother {
            worker: rig.worker.clone()
        }
    );
    drop(held);
    assert!(!rig.locks.is_held(&rig.worker).unwrap());
    rig.locks.take(&rig.worker).unwrap();
}

/// WORKER-BUSY, RUN-LIFE-005: a look says "free", and before the take another process holds it: the taker is
/// refused, and once that one lets go it takes it. The interleaving is forced, not hoped for.
#[test]
fn a_lock_taken_between_the_look_and_the_take_is_not_ours() {
    let rig = rig();
    assert!(!rig.locks.is_held(&rig.worker).unwrap());
    let mut other = rig.second();
    assert_eq!(other.hear(), "won");
    assert!(matches!(
        rig.locks.take(&rig.worker),
        Err(Taken::ByAnother { .. })
    ));
    assert!(rig.locks.is_held(&rig.worker).unwrap());
    other.release();
    assert!(other.finish().success());
    rig.locks.take(&rig.worker).unwrap();
}

/// Two real processes that take at once: one holds, the other is refused, never both, never neither.
#[test]
fn of_two_processes_that_take_at_once_exactly_one_wins() {
    let rig = rig();
    let mut a = rig.second();
    let mut b = rig.second();
    let mut said = [a.hear(), b.hear()];
    said.sort();
    assert_eq!(said, ["lost", "won"]);
}

/// RUN-LIFE-005: the lock is free the moment its holder is gone, though it did not let go: killed outright.
#[test]
fn a_lock_is_free_the_moment_its_holder_is_killed() {
    let rig = rig();
    let mut holder = rig.second();
    assert_eq!(holder.hear(), "won");
    assert!(rig.locks.is_held(&rig.worker).unwrap());
    holder.kill();
    assert!(!rig.locks.is_held(&rig.worker).unwrap());
    rig.locks.take(&rig.worker).unwrap();
}

/// A wait for a lock that nobody holds, or that was never made, ends at once.
#[test]
fn waiting_for_a_free_lock_does_not_wait() {
    let rig = rig();
    rig.locks.wait_until_free(&rig.worker).unwrap();
    drop(rig.locks.take(&rig.worker).unwrap());
    rig.locks.wait_until_free(&rig.worker).unwrap();
}

/// The wait blocks in the system, not in a loop of looks: it returns when the holder lets go, whichever way.
#[test]
fn a_wait_ends_when_its_holder_is_gone() {
    let rig = rig();
    let mut holder = rig.second();
    assert_eq!(holder.hear(), "won");
    let (done, ended) = mpsc::channel();
    let locks = rig.locks.clone();
    let worker = rig.worker.clone();
    let waiter = std::thread::spawn(move || {
        locks.wait_until_free(&worker).unwrap();
        done.send(()).unwrap();
    });
    // It cannot have ended while the holder holds.
    assert!(ended.try_recv().is_err());
    holder.kill();
    ended.recv().unwrap();
    waiter.join().unwrap();
}

/// A worker name that is no folder name is no lock, and says so.
#[test]
fn a_name_that_leaves_the_folder_is_unreadable() {
    let rig = rig();
    let bad = WorkerName::from("../x");
    assert!(matches!(
        rig.locks.take(&bad),
        Err(Taken::Unreadable { .. })
    ));
    assert!(rig.locks.is_held(&bad).is_err());
}

/// Lets go of what it holds the first time the taker goes round again: the test's decision, not a time.
struct LetGo(std::sync::Mutex<Option<std::fs::File>>);

impl worker_ports::Moments for LetGo {
    fn reached(&self, moment: worker_ports::Moment) {
        assert_eq!(moment, RETRY);
        self.0.lock().unwrap().take();
    }
}

/// A runner is never refused because somebody was only looking: a looker holds the shared lock while `take`
/// runs, and `take` waits (without sleeping) for it to let go and then holds the lock.
#[test]
fn a_looker_never_makes_a_taker_refused() {
    let rig = rig();
    drop(rig.locks.take(&rig.worker).unwrap());
    let path = rig.places.runner_lock(&rig.worker).unwrap();
    let looker = rig.fs().open(&path, file_system::Open::Read).unwrap();
    assert!(rig
        .fs()
        .os()
        .try_lock(&looker, os::LockKind::Shared)
        .unwrap());
    let locks = rig
        .locks
        .clone()
        .with_moments(Arc::new(LetGo(std::sync::Mutex::new(Some(looker)))));
    let held = locks.take(&rig.worker).unwrap();
    assert!(rig.locks.is_held(&rig.worker).unwrap());
    drop(held);
}

/// Two takers and a looker at once: exactly one taker wins, the other is told another holds it.
#[test]
fn with_a_looker_about_exactly_one_of_two_takers_wins() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for _ in 0..200 {
        let rig = rig();
        let done = Arc::new(AtomicBool::new(false));
        let looker = {
            let (locks, worker, done) = (rig.locks.clone(), rig.worker.clone(), done.clone());
            std::thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    locks.is_held(&worker).unwrap();
                }
            })
        };
        let takers: Vec<_> = (0..2)
            .map(|_| {
                let (locks, worker) = (rig.locks.clone(), rig.worker.clone());
                std::thread::spawn(move || locks.take(&worker))
            })
            .collect();
        let results: Vec<_> = takers.into_iter().map(|t| t.join().unwrap()).collect();
        done.store(true, Ordering::Relaxed);
        looker.join().unwrap();
        let won = results.iter().filter(|r| r.is_ok()).count();
        assert_eq!(won, 1, "{results:?}");
        let lost = results.iter().find_map(|r| r.as_ref().err()).unwrap();
        assert_eq!(
            lost,
            &Taken::ByAnother {
                worker: rig.worker.clone()
            }
        );
    }
}
