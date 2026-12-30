//! An owner lives while its claim is held, and is gone when it is dropped or was never made.

use std::sync::Arc;

use container_ports::Owners;
use file_system::Rooted;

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
