//! An owner lives while its claim is held, and is gone when it is dropped or was never made.

use std::sync::Arc;

use container_ports::Owners;
use file_system::{Fs, Rooted};

use super::FileOwners;

fn owners() -> (FileOwners, Arc<Rooted>) {
    let fs = Arc::new(Rooted::temp().unwrap());
    (FileOwners::new(fs.clone(), os::fixture("/owners")), fs)
}

#[test]
fn an_owner_lives_while_its_claim_is_held_and_is_gone_when_it_is_dropped() {
    let (owners, _fs) = owners();
    let claim = owners.claim().unwrap();
    assert!(!owners.is_gone(&claim.id), "held");
    let id = claim.id.clone();
    drop(claim);
    assert!(owners.is_gone(&id), "dropped");
}

#[test]
fn a_second_look_at_an_owner_that_is_gone_finds_it_still_gone() {
    let (owners, _fs) = owners();
    let claim = owners.claim().unwrap();
    let id = claim.id.clone();
    drop(claim);
    assert!(owners.is_gone(&id));
    assert!(owners.is_gone(&id));
}

#[test]
fn an_owner_that_was_never_made_or_that_names_a_path_is_gone() {
    let (owners, _fs) = owners();
    for id in ["ctxloom-nobody", "", "../etc/passwd", "a/b"] {
        assert!(owners.is_gone(id), "{id}");
    }
}

#[test]
fn two_claims_are_two_owners() {
    let (owners, _fs) = owners();
    let (a, b) = (owners.claim().unwrap(), owners.claim().unwrap());
    assert_ne!(a.id, b.id);
}

#[test]
fn an_owner_carries_the_identity_of_its_data_directory_which_stays_the_same_and_is_nobody_elses() {
    let (a, fs) = owners();
    let first = a.claim().unwrap();
    // Another command of the same data directory: the same identity.
    let again = FileOwners::new(fs.clone(), os::fixture("/owners"));
    let second = again.claim().unwrap();
    let prefix = |id: &str| id.rsplit_once('-').unwrap().0.to_owned();
    assert_eq!(prefix(&first.id), prefix(&second.id));
    assert!(a.mine(&second.id) && again.mine(&first.id));
    // Another data directory: another identity, and what it made is not mine.
    let (b, _other) = owners();
    let theirs = b.claim().unwrap();
    assert_ne!(prefix(&first.id), prefix(&theirs.id));
    assert!(!a.mine(&theirs.id) && !b.mine(&first.id));
}

#[test]
fn what_an_older_command_made_without_an_identity_is_not_mine_and_neither_is_a_guess() {
    let (a, _fs) = owners();
    let _held = a.claim().unwrap();
    for id in [
        "ctxloom-01a2c50d9b0a72b0960f3d0dcf45b59c",
        "",
        "other",
        "ctxloom--x",
    ] {
        assert!(!a.mine(id), "{id}");
    }
}

#[test]
fn a_copy_of_the_data_directory_is_not_the_owner_of_what_the_first_made() {
    let (a, fs) = owners();
    let claim = a.claim().unwrap();
    // `cp -a` or a restored backup: every file is there, the identity too, and nothing is locked.
    let copy = FileOwners::new(fs.clone(), os::fixture("/copy"));
    let (from, to) = (os::fixture("/owners"), os::fixture("/copy"));
    fs.create_dir_all(&to, os::Mode::DIR).unwrap();
    for name in ["data-id", &format!("{}.lock", claim.id)] {
        let bytes = fs.read(&from.join(name)).unwrap();
        fs.write_atomic(
            &to.join(name),
            &bytes,
            file_system::Perms::Exact(os::Mode::FILE),
        )
        .unwrap();
    }
    assert!(
        !copy.mine(&claim.id),
        "what lives in the first directory is not the copy's to remove"
    );
    // The first directory still knows its own, and the copy makes owners of its own.
    assert!(a.mine(&claim.id));
    let theirs = copy.claim().unwrap();
    assert!(copy.mine(&theirs.id) && !a.mine(&theirs.id));
}

#[test]
fn an_identity_file_that_is_empty_or_names_no_directory_is_made_anew() {
    let (a, fs) = owners();
    let dir = os::fixture("/owners");
    fs.create_dir_all(&dir, os::Mode::DIR).unwrap();
    for text in ["", "ctxloom", "abc"] {
        fs.write_atomic(
            &dir.join("data-id"),
            text.as_bytes(),
            file_system::Perms::Exact(os::Mode::FILE),
        )
        .unwrap();
        let claim = a.claim().unwrap();
        assert!(!claim.id.starts_with("ctxloom--"), "{}", claim.id);
        assert!(a.mine(&claim.id), "{text:?}");
    }
}

#[test]
fn an_owner_that_is_settled_leaves_no_lock_file() {
    let (owners, fs) = owners();
    let claim = owners.claim().unwrap();
    let id = claim.id.clone();
    let lock = owners.lock_path(&id);
    assert!(fs.exists(&lock).unwrap());
    owners.forget(&id);
    assert!(!fs.exists(&lock).unwrap(), "the lock file stays");
    drop(claim);
}
