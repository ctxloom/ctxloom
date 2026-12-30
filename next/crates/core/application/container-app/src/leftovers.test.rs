//! What a killed command left is removed, by label and by owner, containers before networks, and nothing else.

use container_ports::fakes::{leftover_container, leftover_network, FakeOwners, FakeRuntime};
use container_ports::{ContainerRuntime, Runtime};

use super::clear;

#[test]
fn what_has_no_living_owner_goes_containers_before_networks_and_what_has_one_stays() {
    let runtime = FakeRuntime::new(Runtime::Podman);
    runtime.state().leftovers = vec![
        leftover_network("dead"),
        leftover_container("alive"),
        leftover_container("dead"),
    ];
    let owners = FakeOwners::default();
    owners.gone.lock().unwrap().insert("dead".into());

    let removed = clear(&runtime, &owners, &mut |_| Ok(())).unwrap();

    assert_eq!(removed.removed, 2);
    let names: Vec<(bool, String)> = runtime
        .state()
        .removed
        .iter()
        .map(|t| {
            (
                matches!(t.kind, container_ports::Kind::Network),
                t.owner.clone(),
            )
        })
        .collect();
    assert_eq!(names, vec![(false, "dead".into()), (true, "dead".into())]);
    assert_eq!(runtime.state().leftovers, vec![leftover_container("alive")]);
}

#[test]
fn nothing_is_removed_when_every_owner_lives() {
    let runtime = FakeRuntime::new(Runtime::Docker);
    runtime.state().leftovers = vec![leftover_container("alive")];
    assert_eq!(
        clear(&runtime, &FakeOwners::default(), &mut |_| Ok(()))
            .unwrap()
            .removed,
        0
    );
    assert!(runtime.state().removed.is_empty());
    let _ = runtime.runtime();
}

#[test]
fn what_another_data_directory_made_is_left_alone_and_named_even_when_no_lock_file_here_knows_its_owner(
) {
    let runtime = FakeRuntime::new(Runtime::Podman);
    runtime.state().leftovers = vec![
        leftover_container("theirs"),
        leftover_network("theirs"),
        leftover_container("dead"),
    ];
    let owners = FakeOwners::default();
    owners
        .gone
        .lock()
        .unwrap()
        .extend(["dead".to_owned(), "theirs".to_owned()]);
    owners.foreign.lock().unwrap().insert("theirs".into());

    let done = clear(&runtime, &owners, &mut |_| Ok(())).unwrap();

    assert_eq!(done.removed, 1);
    assert_eq!(
        done.left_alone,
        vec![
            "ctxloom-next-theirs".to_owned(),
            "ctxloom-next-theirs".to_owned()
        ]
    );
    assert_eq!(runtime.state().removed.len(), 1);
    assert_eq!(runtime.state().removed[0].owner, "dead");
}

#[test]
fn a_container_whose_record_cannot_be_kept_stays_with_the_networks_of_its_owner_and_is_named() {
    let runtime = FakeRuntime::new(Runtime::Podman);
    runtime.state().leftovers = vec![
        leftover_container("held"),
        leftover_network("held"),
        leftover_container("free"),
        leftover_network("free"),
    ];
    let owners = FakeOwners::default();
    owners
        .gone
        .lock()
        .unwrap()
        .extend(["held".to_owned(), "free".to_owned()]);
    let mut asked = Vec::new();
    let done = clear(&runtime, &owners, &mut |thing| {
        asked.push(thing.owner.clone());
        if thing.owner == "held" {
            Err("disk full".into())
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert_eq!(done.removed, 2, "the other owner's container and network");
    assert_eq!(
        asked,
        vec!["held".to_owned(), "free".to_owned()],
        "asked before each container, never before a network"
    );
    assert_eq!(done.kept_back.len(), 2);
    assert!(
        done.kept_back[0].contains("disk full"),
        "{:?}",
        done.kept_back
    );
    assert!(runtime.state().removed.iter().all(|t| t.owner == "free"));
}
