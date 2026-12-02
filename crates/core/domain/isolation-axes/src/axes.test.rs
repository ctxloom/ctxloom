//! The vocabulary: the words, their ranking and the containment order.

use super::{no_less_contained, Ownership, Runtime, Workspace};
use crate::Unknown;

const RUNTIMES: [Runtime; 3] = [
    Runtime::Host,
    Runtime::Container(Ownership::Rootful),
    Runtime::Container(Ownership::Rootless),
];

#[test]
fn runtime_of_roundtrips_every_word() {
    for runtime in RUNTIMES {
        assert_eq!(Runtime::of(runtime.word()), Ok(runtime));
    }
    assert_eq!(Runtime::Host.word(), "host");
    assert_eq!(
        Runtime::Container(Ownership::Rootless).word(),
        "container-rootless"
    );
    assert_eq!(
        Runtime::Container(Ownership::Rootful).word(),
        "container-rootful"
    );
}

#[test]
fn workspace_of_roundtrips_every_word() {
    for workspace in [Workspace::None, Workspace::Worktree] {
        assert_eq!(Workspace::of(workspace.word()), Ok(workspace));
    }
    assert_eq!(Workspace::None.word(), "none");
    assert_eq!(Workspace::Worktree.word(), "worktree");
}

#[test]
fn runtime_of_refuses_an_unknown_word() {
    for word in ["", "Host", "container", "docker", "container-rootless "] {
        assert_eq!(
            Runtime::of(word),
            Err(Unknown::Runtime {
                value: word.to_string()
            }),
            "{word:?}"
        );
    }
}

#[test]
fn workspace_of_refuses_an_unknown_word() {
    for word in ["", "None", "checkout", "host"] {
        assert_eq!(
            Workspace::of(word),
            Err(Unknown::Workspace {
                value: word.to_string()
            }),
            "{word:?}"
        );
    }
}

#[test]
fn no_less_contained_ranks_host_rootful_rootless() {
    let [host, rootful, rootless] = RUNTIMES;
    assert!(host.rank() < rootful.rank());
    assert!(rootful.rank() < rootless.rank());
    // A child is no less contained than its owner when its rank is no lower.
    for (child, owner, allowed) in [
        (host, host, true),
        (rootful, host, true),
        (rootless, host, true),
        (host, rootful, false),
        (rootful, rootful, true),
        (rootless, rootful, true),
        (host, rootless, false),
        (rootful, rootless, false),
        (rootless, rootless, true),
    ] {
        assert_eq!(
            no_less_contained(child, owner),
            allowed,
            "{child:?} under {owner:?}"
        );
    }
}

// The workspace axis is not ranked: a worktree is not "more contained" than
// the live directory, so the type offers no ordering for a caller to use.
#[test]
fn workspace_does_not_rank() {
    use std::marker::PhantomData;

    trait Unordered {
        fn ordered(&self) -> bool {
            false
        }
    }
    impl<T> Unordered for &PhantomData<T> {}
    trait Ordered {
        fn ordered(&self) -> bool;
    }
    impl<T: PartialOrd> Ordered for PhantomData<T> {
        fn ordered(&self) -> bool {
            true
        }
    }
    // Method resolution picks the `Ordered` impl only when `T: PartialOrd`.
    let ordered_type = &PhantomData::<u8>;
    let workspace = &PhantomData::<Workspace>;
    assert!(ordered_type.ordered(), "the probe sees an ordered type");
    assert!(!workspace.ordered(), "Workspace must stay unordered");
}
