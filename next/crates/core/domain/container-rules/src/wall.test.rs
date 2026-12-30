//! ISO-WALL-003: the attempts, and the verdict on their answers.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use super::*;

fn ip(text: &str) -> Ipv4Addr {
    text.parse().unwrap()
}

fn set(of: &[usize]) -> BTreeSet<usize> {
    of.iter().copied().collect()
}

#[test]
fn private_addresses_are_told_from_public_ones() {
    for private in [
        "10.1.2.3",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.0.7",
        "169.254.1.1",
        "100.64.0.1",
        "100.127.255.1",
    ] {
        assert!(is_private(ip(private)), "{private}");
    }
    for public in [
        "8.8.8.8",
        "172.32.0.1",
        "100.128.0.1",
        "100.63.255.255",
        "81.2.69.142",
    ] {
        assert!(!is_private(ip(public)), "{public}");
    }
}

#[test]
fn every_address_of_the_machine_is_an_attempt_and_the_runtimes_name_comes_last() {
    let made = attempts(
        &[ip("192.168.0.7"), ip("81.2.69.142")],
        &[],
        "host.docker.internal",
    );
    let said: Vec<String> = made.iter().map(Attempt::said).collect();
    assert_eq!(
        said,
        vec![
            "an address of the machine (81.2.69.142)",
            "an address in a private network (192.168.0.7)",
            "the runtime's name for the machine (host.docker.internal)",
        ]
    );
}

#[test]
fn the_runtimes_own_address_is_tried_once_even_when_it_is_the_machines() {
    let made = attempts(
        &[ip("172.17.0.1"), ip("192.168.0.7")],
        &[ip("172.17.0.1"), ip("10.9.0.1")],
        "h",
    );
    let kinds: Vec<(AttemptKind, String)> =
        made.iter().map(|a| (a.kind, a.target.said())).collect();
    assert_eq!(
        kinds,
        vec![
            (AttemptKind::PrivateNetwork, "192.168.0.7".to_owned()),
            (AttemptKind::RuntimeAddress, "10.9.0.1".to_owned()),
            (AttemptKind::RuntimeAddress, "172.17.0.1".to_owned()),
            (AttemptKind::RuntimeName, "h".to_owned()),
        ]
    );
}

#[test]
fn the_command_tries_each_attempt_with_its_own_word_and_ends_well_whatever_came_of_them() {
    let made = attempts(&[ip("192.168.0.7")], &[], "host.containers.internal");
    let command = command("w", &made, 4242, 2);
    assert_eq!(command[..2], ["sh".to_owned(), "-c".to_owned()]);
    let script = &command[2];
    assert!(
        script.contains("echo w0 > /dev/tcp/192.168.0.7/4242"),
        "{script}"
    );
    assert!(
        script.contains("echo w1 > /dev/tcp/host.containers.internal/4242"),
        "{script}"
    );
    assert!(script.contains("timeout 2 bash -c"), "{script}");
    assert!(script.ends_with("true"), "{script}");
}

#[test]
fn a_wall_that_refuses_what_the_open_network_gave_holds() {
    let made = attempts(&[ip("192.168.0.7"), ip("81.2.69.142")], &[], "h");
    let verdict = judge(&made, &set(&[]), &set(&[0, 1, 2]));
    assert_eq!(
        verdict,
        Verdict::Holds {
            refused: 3,
            unjudged: vec![]
        }
    );
}

#[test]
fn something_reached_through_the_wall_is_named() {
    let made = attempts(&[ip("192.168.0.7"), ip("81.2.69.142")], &[], "h");
    let verdict = judge(&made, &set(&[1]), &set(&[0, 1, 2]));
    assert_eq!(
        verdict,
        Verdict::DoesNotHold {
            reached: vec![made[1].clone()]
        }
    );
}

#[test]
fn an_attempt_that_does_not_succeed_without_the_wall_is_told_apart_from_a_refusal() {
    let made = attempts(&[ip("192.168.0.7"), ip("81.2.69.142")], &[], "h");
    let verdict = judge(&made, &set(&[]), &set(&[0, 1]));
    assert_eq!(
        verdict,
        Verdict::Holds {
            refused: 2,
            unjudged: vec![made[2].clone()]
        }
    );
}

#[test]
fn nothing_reached_without_the_wall_proves_nothing() {
    let made = attempts(&[ip("192.168.0.7")], &[], "h");
    assert_eq!(
        judge(&made, &set(&[]), &set(&[])),
        Verdict::ProvesNothing { unjudged: made }
    );
}

#[test]
fn a_hole_is_a_hole_even_where_the_open_run_reached_nothing() {
    let made = attempts(&[ip("192.168.0.7")], &[], "h");
    assert!(matches!(
        judge(&made, &set(&[0]), &set(&[])),
        Verdict::DoesNotHold { .. }
    ));
}
