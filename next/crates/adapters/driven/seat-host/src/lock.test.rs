use std::sync::mpsc;

use test_dir::TestDir;

use super::*;
use crate::tests::{real_fs, Second};

struct Rig {
    _tmp: TestDir,
    places: Places,
    locks: FileLocks,
    seat: SeatName,
}

fn rig() -> Rig {
    let tmp = TestDir::new("seat-host-lock");
    let places = Places::at(tmp.path().join("data")).unwrap();
    let locks = FileLocks::new(places.clone(), real_fs());
    Rig {
        _tmp: tmp,
        places,
        locks,
        seat: SeatName::from("brave-otter"),
    }
}

impl Rig {
    /// A second real process that tries to take this seat's lock.
    fn second(&self) -> Second {
        Second::start(
            "holder",
            &[
                ("SEAT_HOST_TEST_DATA", self.places.root().as_os_str()),
                ("SEAT_HOST_TEST_SEAT", self.seat.as_str().as_ref()),
            ],
        )
    }
}

/// A lock that was taken is held while the guard lives and free when it drops; looking never makes one.
#[test]
fn a_taken_lock_is_held_until_it_is_dropped() {
    let rig = rig();
    assert!(!rig.locks.is_held(&rig.seat).unwrap());
    let held = rig.locks.take(&rig.seat).unwrap();
    assert!(rig.locks.is_held(&rig.seat).unwrap());
    assert_eq!(
        rig.locks.take(&rig.seat).unwrap_err(),
        Taken::ByAnother {
            seat: rig.seat.clone()
        }
    );
    drop(held);
    assert!(!rig.locks.is_held(&rig.seat).unwrap());
    rig.locks.take(&rig.seat).unwrap();
}

/// SEAT-BUSY, RUN-LIFE-005: a look says "free", and before the take another process holds it: the taker is
/// refused, and once that one lets go it takes it. The interleaving is forced, not hoped for.
#[test]
fn a_lock_taken_between_the_look_and_the_take_is_not_ours() {
    let rig = rig();
    assert!(!rig.locks.is_held(&rig.seat).unwrap());
    let mut other = rig.second();
    assert_eq!(other.hear(), "won");
    assert!(matches!(
        rig.locks.take(&rig.seat),
        Err(Taken::ByAnother { .. })
    ));
    assert!(rig.locks.is_held(&rig.seat).unwrap());
    other.release();
    assert!(other.finish().success());
    rig.locks.take(&rig.seat).unwrap();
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
    assert!(rig.locks.is_held(&rig.seat).unwrap());
    holder.kill();
    assert!(!rig.locks.is_held(&rig.seat).unwrap());
    rig.locks.take(&rig.seat).unwrap();
}

/// A wait for a lock that nobody holds, or that was never made, ends at once.
#[test]
fn waiting_for_a_free_lock_does_not_wait() {
    let rig = rig();
    rig.locks.wait_until_free(&rig.seat).unwrap();
    drop(rig.locks.take(&rig.seat).unwrap());
    rig.locks.wait_until_free(&rig.seat).unwrap();
}

/// The wait blocks in the system, not in a loop of looks: it returns when the holder lets go, whichever way.
#[test]
fn a_wait_ends_when_its_holder_is_gone() {
    let rig = rig();
    let mut holder = rig.second();
    assert_eq!(holder.hear(), "won");
    let (done, ended) = mpsc::channel();
    let locks = rig.locks.clone();
    let seat = rig.seat.clone();
    let waiter = std::thread::spawn(move || {
        locks.wait_until_free(&seat).unwrap();
        done.send(()).unwrap();
    });
    // It cannot have ended while the holder holds.
    assert!(ended.try_recv().is_err());
    holder.kill();
    ended.recv().unwrap();
    waiter.join().unwrap();
}

/// A seat name that is no folder name is no lock, and says so.
#[test]
fn a_name_that_leaves_the_folder_is_unreadable() {
    let rig = rig();
    let bad = SeatName::from("../x");
    assert!(matches!(
        rig.locks.take(&bad),
        Err(Taken::Unreadable { .. })
    ));
    assert!(rig.locks.is_held(&bad).is_err());
}
