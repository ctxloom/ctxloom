//! A closed network is one that was made and found to lead nowhere with the wall's options: a network with the hole in it, or one that
//! was only asked for, is not one.

use super::{ClosedNetwork, HoleNetwork, NetworkFacts, NetworkKind, OutwardNetwork};

fn made(kind: Option<NetworkKind>) -> NetworkFacts {
    NetworkFacts {
        name: "n".into(),
        kind,
        gateway: None,
        subnet: "10.99.0.0/28".into(),
    }
}

#[test]
fn a_network_with_the_hole_is_no_closed_network() {
    let closed = Some(NetworkKind::Closed);
    let hole = Some(NetworkKind::ClosedWithHole);
    let out = Some(NetworkKind::Outward);
    assert!(ClosedNetwork::of(&made(closed)).is_some());
    assert!(ClosedNetwork::of(&made(hole)).is_none());
    assert!(ClosedNetwork::of(&made(out)).is_none());
    assert!(HoleNetwork::of(&made(hole)).is_some());
    assert!(HoleNetwork::of(&made(closed)).is_none());
    assert!(OutwardNetwork::of(&made(out)).is_some());
    assert!(OutwardNetwork::of(&made(closed)).is_none());
}

#[test]
fn a_network_that_was_not_made_and_looked_at_is_none_of_them() {
    assert!(ClosedNetwork::of(&made(None)).is_none());
    assert!(HoleNetwork::of(&made(None)).is_none());
    assert!(OutwardNetwork::of(&made(None)).is_none());
}
